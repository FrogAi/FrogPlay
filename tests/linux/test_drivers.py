import os
import re
import unittest

from collections import Counter
from pathlib import Path

from tests.linux import emulator
from tools.recovery import memory


@unittest.skipUnless("DONGLE_SWAP_LINUX" in os.environ, "DONGLE_SWAP_LINUX has to name a linux.bin with swap.options")
class DriversTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        file = Path(os.environ["DONGLE_SWAP_LINUX"])

        start = emulator.start(file.read_bytes(), emulator.programs(file, "drivers.rs"))
        cls.log = memory.in_order(start.kept).decode()
        cls.registers = start.registers

    def test_clock_speeds(self):
        speeds = dict(re.findall(r"^ +([\w-]+) +\d+ +\d+ +\d+ +(\d+) ", self.log, re.MULTILINE))

        # What tools/recovery's clock program leaves, twice the flash's 50 MHz, and half of 24 MHz for the slow USB host
        # and for Wi-Fi's slot, which nothing has set
        self.assertLessEqual({
            "ahb3": "200000000",
            "apb1": "100000000",
            "apb2": "24000000",
            "cpux": "816000000",
            "mmc1": "12000000",
            "psi-ahb1-ahb2": "200000000",
            "spi0": "100000000",
            "usb-ohci0": "12000000",
        }.items(), speeds.items())

    def test_pin_interrupts(self):
        # The pins that drivers.rs asks, by their port's number
        for port, pin in {3: 21, 4: 17, 5: 6, 6: 7, 7: 14, 8: 4}.items():
            with self.subTest(port=port):
                self.assertEqual(self.registers[0x0300B210 + port * 0x20], 1 << pin)
                # A pin is an interrupt at function 6
                self.assertEqual(self.registers[0x0300B000 + port * 0x24 + pin // 8 * 4] >> pin % 8 * 4 & 0xF, 6)

    def test_pins_of_each_port(self):
        # Up to the V831's highest, where the bigger V833 has more
        self.assertEqual(
            Counter(re.findall(r"^pin \d+ \(P([A-Z])", self.log, re.MULTILINE)),
            {"C": 5, "D": 22, "E": 18, "F": 7, "G": 8, "H": 15, "I": 5})


if __name__ == "__main__":
    unittest.main()
