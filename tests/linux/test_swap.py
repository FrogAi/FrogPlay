import os
import re
import unittest

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from tests.linux import emulator, test_start
from tools.recovery import install

# Of the device and of its four configurations. The Lexus read these from the software that it works with
SIZES = [18, 39, 149, 62, 117]


@unittest.skipUnless("DONGLE_SWAP_LINUX" in os.environ, "DONGLE_SWAP_LINUX has to name a linux.bin with swap.options")
class SwapTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        file = Path(os.environ["DONGLE_SWAP_LINUX"])

        linux = file.read_bytes()
        programs = emulator.programs(file, "swap.rs")

        # How long the car takes
        with ThreadPoolExecutor() as pool:
            comes, cls.late = pool.map(
                lambda wait: emulator.start(linux, programs, f"dummy_hcd.num=2 {wait}"), [700, 5000])
        cls.car_comes = emulator.log(comes)
        cls.car_is_late = emulator.log(cls.late)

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
        swap = "the car swaps.*the iPhone left.*the car is there.*"
        self.assertRegex(
            self.car_comes,
            f"(?s){swap}the car is gone.*the iPhone is back.*{swap}the car's turn is over.*the iPhone is back")
        self.assertNotIn("no car came", self.car_comes)
        self.assertNotRegex(self.car_comes, r"(?im)^\S+ 1-1.*(error|fail)")

    def test_network_is_there_at_once(self):
        # Linux keeps a new address back for a second or more by itself
        waits = [int(wait) for wait in re.findall(r"the network was there after (\d+) ms", self.car_comes)]

        self.assertEqual(len(waits), 2)
        self.assertLess(max(waits), 1000)
        self.assertEqual(self.car_comes.count("4194304 bytes of a film came, and Linux dropped 0 packets"), 2)

    def test_every_byte_goes_through(self):
        for end in ["car", "dongle"]:
            for size, parts in [(512, [512]), (6, [6]), (1500, [512, 512, 476])]:
                line = f"the {end} sent {size} bytes, which came as {parts}\n"
                self.assertEqual(self.car_comes.count(line), 2, line)

    def test_car_is_late(self):
        self.assertRegex(self.car_is_late, r"(?s)the car swaps.*the iPhone left.*no car came.*the iPhone is back")
        self.assertNotIn("the car is there", self.car_is_late)

    def test_pc_sends_it_into_recovery(self):
        self.assertIn("the car asked 40.ee and got []", self.car_is_late)
        self.assertIn("the PC asks for USB recovery", self.car_is_late)
        self.assertEqual(test_start.ending(self.late), test_start.IN_RECOVERY)
        # A restart that was planned
        self.assertEqual(self.late.registers[install.START], 4)

    def test_only_a_cars_questions_are_answered(self):
        self.assertEqual(re.findall(r"(?m)^the car asked (\S+) and got (\S+)", self.car_comes), [
            ("c0.53", "[01,"), ("40.40", "[]"), *[("c0.45", "Broken")] * 2,
            *[("c0.53", "[01,"), ("40.51", "[]")] * 2])
        self.assertEqual(self.car_comes.count("the car asks for c0.45 0000, which isn't there"), 1)


if __name__ == "__main__":
    unittest.main()
