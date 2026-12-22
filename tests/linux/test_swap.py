import os
import unittest

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from tests.linux import emulator
from tools.recovery import memory


@unittest.skipUnless("DONGLE_SWAP_LINUX" in os.environ, "DONGLE_SWAP_LINUX has to name a linux.bin with swap.options")
class SwapTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        file = Path(os.environ["DONGLE_SWAP_LINUX"])

        linux = file.read_bytes()
        programs = emulator.programs(file, "swap.rs")

        # How long the car takes, and how long the dongle waits for it
        with ThreadPoolExecutor() as pool:
            cls.car_comes, cls.car_is_late = [
                memory.in_order(start.kept).decode() for start in pool.map(
                    lambda waits: emulator.start(linux, programs, f"dummy_hcd.num=2 {waits}"),
                    ["50 10000", "3000 1000"])]

    def test_car_comes(self):
        self.assertRegex(self.car_comes, r"(?s)the iPhone left port 1.*the car is on port 2")

    def test_car_is_late(self):
        self.assertIn("the iPhone is back on port 1", self.car_is_late)
        self.assertNotIn("the car is on port 2", self.car_is_late)


if __name__ == "__main__":
    unittest.main()
