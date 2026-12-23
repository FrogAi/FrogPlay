# Has the iPhone recognize the dongle on ten starts in a row. It needs what tests/linux/dongle.py says, an iPhone beside
# the dongle, and in DONGLE_PAIRING the path of a file for the iPhone's key, outside the repository. Without that file
# the iPhone pairs first: "CarPlay Dongle" is then in its Bluetooth settings for three minutes
import os
import unittest

from pathlib import Path

from tests.carplay import carplay

# Chosen
STARTS = 10
# Behind it the iPhone isn't there, or something's wrong. Ottocast's software took 15.4 at most in the car by itself
SECONDS = 30


class IphoneSignInTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.key = Path(os.environ["DONGLE_PAIRING"])
        if not cls.key.exists():
            _, key = carplay.run(180)
            if not key:
                raise RuntimeError("No iPhone paired")
            cls.key.touch(0o600)
            cls.key.write_bytes(key)

    def test_every_start_is_recognized(self):
        for start in range(STARTS):
            log, _ = carplay.run(SECONDS, self.key)

            self.assertIn("the iPhone is signed in", log, f"start {start + 1}")


if __name__ == "__main__":
    unittest.main()
