import os
import unittest

from pathlib import Path

from tests.linux import emulator

PROGRAM = Path(__file__).parent / "swap.rs"


@unittest.skipUnless("DONGLE_SWAP_LINUX" in os.environ,
                     "DONGLE_SWAP_LINUX has to name the linux.bin that linux/build.sh made with swap.config")
class SwapTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        linux = Path(os.environ["DONGLE_SWAP_LINUX"]).read_bytes()

        # Milliseconds: how long the car takes, then how long the dongle waits for it
        cls.late, cls.on_time = emulator.start_all(
            (linux, PROGRAM, "dummy_hcd.num=2 3000 1000"), (linux, PROGRAM, "dummy_hcd.num=2 50 10000"))

    def test_dongle_finds_the_car_after_the_iphone_left(self):
        self.assertRegex(self.on_time.console, r"(?s)the iPhone left port 1.*the car is on port 2")

    def test_late_car_gets_the_iphone_back(self):
        self.assertIn("the iPhone is back on port 1", self.late.console)
        self.assertNotIn("the car is on port 2", self.late.console)


if __name__ == "__main__":
    unittest.main()
