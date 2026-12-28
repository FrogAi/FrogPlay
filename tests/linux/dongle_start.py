# What our Linux finds on the dongle itself. It needs what dongle.py says
import os
import re
import unittest
import zlib

from pathlib import Path

from tests.linux import dongle
from tools.recovery import flash

# Which driver takes each block, as Linux names both
BOUND = {
    "3001000.clock": "sun8i-v831-ccu",
    "3002000.dma-controller": "sun6i-dma",
    "3006000.efuse": "eeprom-sunxi-sid",
    "300b000.pinctrl": "sun8i-v831-pinctrl",
    "30090a0.watchdog": "sunxi-wdt",
    "4021000.mmc": "sunxi-mmc",
    "41998000.ramoops": "ramoops",
    "5000c00.serial": "dw-apb-uart",
    "5002800.i2c": "mv64xxx_i2c",
    "5010000.spi": "sun6i-spi",
    "5070400.thermal-sensor": "sun8i-thermal",
    "5100000.usb": "musb-sunxi",
    "5100400.phy": "sun4i-usb-phy",
    "5101000.usb": "ehci-platform",
    "5101400.usb": "ohci-platform",
    "7000000.rtc": "sun6i-rtc",
    "leds": "leds-gpio",
    "pwrseq": "pwrseq_simple",
    "spi0.0": "spi-nor",
}


class DongleStartTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.uboot = zlib.crc32(flash.read(*flash.SLOTS["uboot"]))
        cls.log = dongle.log(Path(os.environ["DONGLE_LINUX"]), "first_program.rs", "hang")
        print(cls.log)

    def test_every_block_has_its_driver(self):
        found = re.findall(r"^bound (\S+) (\S+)$", self.log, re.MULTILINE)

        self.assertLessEqual(BOUND.items(), dict(found).items())

    def test_flash_reads_as_in_recovery(self):
        self.assertIn(f"mtd0's checksum is {self.uboot:08x}", self.log)

    def test_heat(self):
        heat = int(re.search(r"^heat: (\d+)$", self.log, re.MULTILINE)[1]) / 1000

        # Warmer than the room, and no more than after ten minutes at full load (measured)
        self.assertTrue(25 < heat < 64, heat)

    def test_radio_answers(self):
        self.assertRegex(self.log, r"(?m)^mmc0: new .*SDIO card")
