import os
import re
import unittest

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from tests.linux import emulator

# Of the device and of its four configurations. The Lexus read these from the software that it works with
SIZES = [18, 39, 149, 62, 117]


@unittest.skipUnless("DONGLE_SWAP_LINUX" in os.environ, "DONGLE_SWAP_LINUX has to name a linux.bin with swap.options")
class SwapTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        file = Path(os.environ["DONGLE_SWAP_LINUX"])

        linux = file.read_bytes()
        programs = emulator.programs(file, "swap.rs")

        # How long the car takes, and how long it stays
        with ThreadPoolExecutor() as pool:
            cls.car_comes, cls.car_is_late = [
                emulator.log(start) for start in pool.map(
                    lambda waits: emulator.start(linux, programs, f"dummy_hcd.num=2 {waits}"),
                    ["700 2000", "5000 100"])]

    def test_an_iphone_is_there(self):
        self.assertIn(
            "the car sees Apple Inc., iPhone, 0123456789abcdef0123456789abcdef01234567", self.car_comes)

        description = "".join(re.findall(r"(?m)^description (\w+)$", self.car_comes))
        self.assertEqual(len(description) // 2, sum(SIZES))

        for number, name in [
            (1, "PTP"), (2, "iPod USB Interface"), (3, "PTP + Apple Mobile Device"),
            (4, "PTP + Apple Mobile Device + Apple USB Ethernet")]:
            self.assertIn(f"configuration {number}, {name}\n", self.car_comes)

    def test_car_comes(self):
        self.assertRegex(
            self.car_comes,
            r"(?s)the car swaps.*the iPhone left.*the car is there.*the car is gone.*the iPhone is back")
        self.assertNotIn("no car came", self.car_comes)

    def test_car_is_late(self):
        self.assertRegex(self.car_is_late, r"(?s)the car swaps.*the iPhone left.*no car came.*the iPhone is back")
        self.assertNotIn("the car is there", self.car_is_late)

    def test_only_a_cars_questions_are_answered(self):
        self.assertEqual(re.findall(r"(?m)^the car asked (\S+) and got (\S+)", self.car_comes), [
            ("c0.53", "[01,"), ("40.40", "[]"), ("c0.45", "Broken"), ("c0.53", "[01,"), ("40.51", "[]")])


if __name__ == "__main__":
    unittest.main()
