import datetime
import os
import random
import re
import socket
import ssl
import struct
import tempfile
import threading
import time
import unittest

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, ed25519

from tests.carplay import carplay
from tests.linux import emulator, test_init
from tools import update
from tools.launcher import build
from tools.recovery import flash, records

KEY = ed25519.Ed25519PrivateKey.from_private_bytes(bytes(32))


class Newest(BaseHTTPRequestHandler):
    # The newest version, at an address that leads to another one, as GitHub has it. `file` is None when the answer goes
    # nowhere, and `left` is how many of its bytes there are before the connection ends
    file = b""
    left = 0

    def do_GET(self):
        start = int(re.fullmatch(r"bytes=(\d+)-", self.headers["Range"])[1])
        self.asked.append((self.path, start))
        if self.path == "/latest/download/update.bin":
            self.send_response(302)
            self.send_header("Location", f"https://{pc()}:{self.server.server_port}/there?signed=1")
            self.end_headers()
            return

        self.send_response(206)
        self.end_headers()
        self.wfile.write(self.file[start:start + self.left])

    def log_message(self, *_):
        pass


@unittest.skipUnless("DONGLE_SWAP_LINUX" in os.environ, "DONGLE_SWAP_LINUX has to name a linux.bin with swap.options")
class UpdateTest(unittest.TestCase):
    def setUp(self):
        self.linux, self.files = [random.Random(size).randbytes(size) for size in [200_000, 150_000]]
        data = bytearray(b"\xff" * emulator.FLASH_SIZE)
        start, _ = flash.LAYOUT["records"]
        # A runs
        self.old = [(place, 1000, 1, 2, 0, 1) for place in [test_init.A, test_init.B]]
        record = records.write_copies(*self.old)
        data[start:start + len(record)] = record
        self.flash = bytes(data)

        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        folder = Path(folder.name)
        self.server = ThreadingHTTPServer((pc(), 0), Newest)
        self.server.socket = certified(folder / "certificate").wrap_socket(self.server.socket, server_side=True)
        threading.Thread(target=self.server.serve_forever).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

        publisher = folder / "publisher"
        public = KEY.public_key().public_bytes_raw().hex()
        publisher.write_text(f"https://{pc()}:{self.server.server_port}/latest/download/update.bin\n{public}\n")
        linux = Path(os.environ["DONGLE_SWAP_LINUX"])
        self.programs = emulator.programs(linux, "start_update.rs", {
            "/files/carplay": build.for_dongle(carplay.CRATE, "carplay"),
            "/files/publisher": publisher,
        })

    def in_part(self, part, size):
        start, _ = flash.LAYOUT[part]

        return self.flash[start:start + size]

    def look(self, version, left=1 << 30):
        # Gives the log, what START has at the end, and from where on the file was asked for
        Newest.asked = []
        Newest.file = update.update(self.linux, self.files, version, KEY)
        Newest.left = left

        start = emulator.start(Path(os.environ["DONGLE_SWAP_LINUX"]).read_bytes(), self.programs, there={
            emulator.FLASH: self.flash,
            test_init.WORDS: struct.pack("<I", test_init.A | test_init.GOOD),
        }, with_network=True)
        self.flash = start.there[emulator.FLASH]

        return emulator.log(start), start.registers[test_init.WORDS], [
            place for path, place in Newest.asked if path == "/there?signed=1"]

    def test_a_cut_one_goes_on_until_the_new_version_is_in(self):
        # The head, two blocks and a half
        log, word, asked = self.look(3, update.HEAD + 5 * records.BLOCK // 2)
        self.assertIn("version 3 comes", log)
        self.assertRegex(log, "no update: .*")
        self.assertIn("carplay update ended with exit status: 1", log)
        self.assertIn("nameserver 10.0.2.3", log)
        self.assertEqual((word, asked), (test_init.A | test_init.GOOD, [0]), log)
        [first, other] = records.copies(self.in_part("records", 2 * records.BLOCK))
        self.assertEqual((first, other[1]), (self.old[0], 0))

        log, word, asked = self.look(3)
        self.assertIn("version 3 is in", log)
        # With that, carplay restarts the dongle. Before, it keeps which version there was and when, for our page
        self.assertIn("carplay update ended with exit status: 0", log)
        looked = re.search(r"it looked: \[3, 0, 0, 0, (\d+), (\d+), (\d+), (\d+)\]", log)
        self.assertLess(abs(int.from_bytes(map(int, looked.groups()), "little") - time.time()), 60)
        self.assertEqual((word, asked), (test_init.A | test_init.GOOD, [0, update.HEAD + 2 * records.BLOCK]), log)
        self.assertEqual(self.in_part("linux-b", len(self.linux)), self.linux)
        self.assertEqual(self.in_part("files-b", len(self.files)), self.files)
        [first, other] = records.copies(self.in_part("records", 2 * records.BLOCK))
        self.assertEqual((first[0], first[1], first[3:], other), (test_init.B, len(self.linux), (3, 0, 0), self.old[0]))

        # Nothing changes for one that's there already
        before = self.flash
        log, _, _ = self.look(3)
        self.assertIn("no update: there's no newer version", log)
        self.assertEqual(self.flash, before)


def certified(file):
    # With one that nobody vouches for
    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "test")])
    now = datetime.datetime.now(datetime.timezone.utc)
    certificate = x509.CertificateBuilder(name, name, key.public_key(), 1, now, now + datetime.timedelta(1)).sign(
        key, hashes.SHA256())
    file.write_bytes(certificate.public_bytes(serialization.Encoding.PEM) + key.private_bytes(
        serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(file)

    return context


def pc():
    # This PC's own address, which the emulator only reaches through its network's router, as anything on the internet
    with socket.socket(type=socket.SOCK_DGRAM) as way:
        # Sends nothing, and that address is nobody's (RFC 5737)
        way.connect(("192.0.2.1", 1))

        return way.getsockname()[0]


if __name__ == "__main__":
    unittest.main()
