import gzip
import random
import unittest

from tools.dongle import look

LOG = random.Random(0).randbytes(3000)


def scramble(log):
    packed = gzip.compress(log)
    packed = packed[:819] + len(packed).to_bytes(4, "little") + packed[819:]

    return b"".join(
        bytes(byte ^ key for byte, key in zip(packed[start:start + 1024], b"liaoyuan.tech\0" * 74))
        for start in range(0, len(packed), 1024))


class LookTest(unittest.TestCase):
    def test_damaged_log_is_refused(self):
        damaged = bytearray(scramble(LOG))
        damaged[1500] ^= 1

        with self.assertRaises(gzip.BadGzipFile):
            look.unscramble(bytes(damaged))

    def test_scrambled_log_comes_back(self):
        self.assertEqual(look.unscramble(scramble(LOG)), LOG)


if __name__ == "__main__":
    unittest.main()
