# Starts our Linux on the dongle itself, from its memory, and reads the log it kept. Writes nothing to the flash.
# The dongle has to be in USB recovery and attached to WSL by usbipd-win with --auto-attach, and PATH needs the folder
# of xfel 1.4.0
import os
import re
import shutil
import time
import unittest
import zlib

from pathlib import Path
from types import SimpleNamespace

from tests.linux import emulator
from tools.recovery import flash, memory

# Which driver takes each block, as Linux names both
BOUND = {
    "3001000.clock": "sun8i-v831-ccu",
    "3002000.dma-controller": "sun6i-dma",
    "300b000.pinctrl": "sun8i-v831-pinctrl",
    "30090a0.watchdog": "sunxi-wdt",
    "4021000.mmc": "sunxi-mmc",
    "41998000.ramoops": "ramoops",
    "5000c00.serial": "dw-apb-uart",
    "5002800.i2c": "mv64xxx_i2c",
    "5010000.spi": "sun6i-spi",
    "5100000.usb": "musb-sunxi",
    "5100400.phy": "sun4i-usb-phy",
    "5101000.usb": "ehci-platform",
    "5101400.usb": "ohci-platform",
    "7000000.rtc": "sun6i-rtc",
    "leds": "leds-gpio",
    "pwrseq": "pwrseq_simple",
    "spi0.0": "spi-nor",
}
# Seconds the dongle gets to leave recovery, and to come back. It was back after 18, seen in ten starts
LIMIT = 90
# Allwinner's, in USB recovery
VENDOR = "1f3a"


class DongleStartTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        linux = Path(os.environ["DONGLE_LINUX"])
        source = Path(shutil.which("xfel")).parent / "chips/v831.c"

        memory.set_up(source)
        cls.uboot = zlib.crc32(flash.read(*flash.SLOTS["uboot"]))

        memory.start(linux.read_bytes(), emulator.programs(linux, "first_program.rs"), "hang")
        wait_until_recovery(False)
        wait_until_recovery(True)

        memory.set_up(source)
        cls.log = emulator.log(SimpleNamespace(kept=memory.read(memory.LOG, memory.LOG_SIZE)))
        print(cls.log)

    def test_every_block_has_its_driver(self):
        found = re.findall(r"^bound (\S+) (\S+)$", self.log, re.MULTILINE)

        self.assertLessEqual(BOUND.items(), dict(found).items())

    def test_flash_reads_as_in_recovery(self):
        self.assertIn(f"mtd0's checksum is {self.uboot:08x}", self.log)

    def test_radio_answers(self):
        self.assertRegex(self.log, r"(?m)^mmc0: new .*SDIO card")


def wait_until_recovery(wanted):
    end = time.monotonic() + LIMIT
    # Asking xfel instead could hang it, when the dongle leaves in the middle of its answer
    while any(file.read_text().strip() == VENDOR for file in Path("/sys/bus/usb/devices").glob("*/idVendor")) != wanted:
        if time.monotonic() > end:
            raise TimeoutError(f"The dongle didn't {'come back to' if wanted else 'leave'} USB recovery in {LIMIT} s")
        time.sleep(0.5)


if __name__ == "__main__":
    unittest.main()
