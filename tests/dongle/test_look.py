import gzip
import os
import random
import struct
import subprocess
import sys
import tempfile
import threading
import unittest
import zlib

from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

from tools.dongle import look

# Bytes that don't pack, so the packed log fills several blocks
LOG = random.Random(1).randbytes(5000)


class LookTest(unittest.TestCase):
    def test_a_damaged_log_is_an_error(self):
        log = scramble(LOG)
        damaged = log[:2000] + bytes([log[2000] ^ 1]) + log[2001:]

        for bad in [b"", damaged, log[:-1], log[:2000]]:
            with self.assertRaises(zlib.error):
                look.unscramble(bad)

    def test_a_scrambled_log_comes_back(self):
        self.assertEqual(look.unscramble(scramble(LOG)), LOG)

    def test_both_files_are_saved_as_they_are(self):
        details = b'{"sys": {"appver": "1"}}\r\n\xff'

        code, errors, files = run({"host": details, "logcat": scramble(LOG)})

        self.assertEqual((code, errors), (0, b""))
        self.assertEqual(files, {"details.json": details, "log.txt": LOG})

    def test_the_pages_error_is_an_error(self):
        code, errors, files = run({"host": b"{}"})

        self.assertEqual(code, 1)
        self.assertIn(b"HTTP Error 500", errors)
        self.assertNotIn("log.txt", files)


def run(answers):
    # The page's answer to each question, and an error to any other
    class Page(BaseHTTPRequestHandler):
        def do_GET(self):
            address, question = self.path.split("?id=")
            if address == "http://192.168.1.101/cgi-bin/index.cgi" and question in answers:
                self.send_response(200)
                self.end_headers()
                self.wfile.write(answers[question])
            else:
                self.send_error(500)

        def log_message(self, *_):
            pass

    with HTTPServer(("127.0.0.1", 0), Page) as page, tempfile.TemporaryDirectory() as folder:
        threading.Thread(target=page.serve_forever).start()
        # As a proxy, the page gets what's asked of the dongle's address
        environment = os.environ | {"http_proxy": f"http://127.0.0.1:{page.server_port}", "no_proxy": ""}
        result = subprocess.run([sys.executable, "-B", "-m", "tools.dongle.look", folder], env=environment,
                                stderr=subprocess.PIPE)
        page.shutdown()

        return result.returncode, result.stderr, {file.name: file.read_bytes() for file in Path(folder).iterdir()}


def scramble(log):
    # As Ottocast's index.cgi does, with the packed log's size put in
    packed = gzip.compress(log)
    packed = packed[:819] + struct.pack("<I", len(packed)) + packed[819:]
    blocks = [packed[start:start + 1024] for start in range(0, len(packed), 1024)]

    return b"".join(bytes(map(int.__xor__, block, b"liaoyuan.tech\0" * 74)) for block in blocks)


if __name__ == "__main__":
    unittest.main()
