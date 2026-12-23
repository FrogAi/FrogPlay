# Reads the dongle's Apple chip, and checks on the PC what it signed. It needs what dongle.py says, and OpenSSL
import os
import re
import subprocess
import tempfile
import unittest

from pathlib import Path

from tests.linux import dongle

# Chosen
TIMES = 10


class DongleAppleChipTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.log = dongle.log(Path(os.environ["DONGLE_LINUX"]), "apple_chip.rs", str(TIMES))
        # The certificate and what it signed name this one chip, so they stay out of what gets printed
        print(re.sub(r"(?m)^(certificate [0-9a-f]+|signed .*)\n", "", cls.log))

    def test_every_answer_is_the_same(self):
        self.assertEqual(len(re.findall(r"(?m)^certificate \d+ took", self.log)), TIMES)
        # assertIn would print the whole log
        self.assertTrue("the chip's test is done" in self.log)

    def test_signatures_hold(self):
        certificate = bytes.fromhex("".join(re.findall(r"(?m)^certificate ([0-9a-f]+)$", self.log)))
        signed = re.findall(r"(?m)^signed ([0-9a-f]+) ([0-9a-f]+)$", self.log)

        self.assertEqual(len(signed), TIMES)
        with tempfile.TemporaryDirectory() as folder:
            key = Path(folder) / "key"
            key.write_bytes(public_key(certificate))

            for challenge, signature in signed:
                self.assertTrue(holds(folder, key, bytes.fromhex(challenge), bytes.fromhex(signature)))
            # Another challenge's signature doesn't
            self.assertFalse(holds(folder, key, bytes.fromhex(signed[0][0]), bytes.fromhex(signed[1][1])))


def holds(folder, key, challenge, signature):
    # The chip signs a digest that it's given. Version 2 takes 20 bytes, SHA-1's, for an RSA key, and version 3 takes
    # 32, SHA-256's, for an ECDSA key, and answers with two bare numbers that OpenSSL wants as DER
    digest = {20: "sha1", 32: "sha256"}[len(challenge)]
    if digest == "sha256":
        halves = [number(signature[:32]), number(signature[32:])]
        signature = bytes([0x30, len(b"".join(halves))]) + b"".join(halves)

    given = Path(folder) / "challenge"
    given.write_bytes(challenge)
    answer = Path(folder) / "signature"
    answer.write_bytes(signature)

    return subprocess.run(
        ["openssl", "pkeyutl", "-verify", "-pubin", "-inkey", key, "-in", given, "-sigfile", answer, "-pkeyopt",
         f"digest:{digest}"], stdout=subprocess.DEVNULL).returncode == 0


def number(data):
    # As DER's INTEGER, without the zeros in front, and with one where it would read as negative
    data = data.lstrip(b"\0")
    if data[0] & 0x80:
        data = b"\0" + data

    return bytes([2, len(data)]) + data


def public_key(certificate):
    # It comes in a PKCS #7 wrapper
    text = subprocess.run(["openssl", "pkcs7", "-inform", "DER", "-print_certs"], check=True, input=certificate,
                          stdout=subprocess.PIPE).stdout

    return subprocess.run(["openssl", "x509", "-noout", "-pubkey"], check=True, input=text,
                          stdout=subprocess.PIPE).stdout


if __name__ == "__main__":
    unittest.main()
