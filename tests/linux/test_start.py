import os
import re
import struct
import unittest

from pathlib import Path

from tests.linux import emulator
from tools.recovery import memory

# An ARM instruction that jumps to itself
HANG = 0xEAFFFFFE

# What each of the dongle's blocks has to be taken by, under its address in the emulator. Plain memory answers nothing,
# so this can't show the flash, the radio or the USB host ports, or that a clock, an interrupt or a pin is the right one
DRIVERS = {
    "1c20ca0.watchdog": "sunxi-wdt",
    "1c28000.serial": "dw-apb-uart",
    "41998000.ramoops": "ramoops",
    "63001000.clock": "sun8i-v831-ccu",
    "63002000.dma-controller": "sun6i-dma",
    "6300b000.pinctrl": "sun8i-v831-pinctrl",
    "65000c00.serial": "dw-apb-uart",
    "65002800.i2c": "mv64xxx_i2c",
    "65010000.spi": "sun6i-spi",
    "65100000.usb": "musb-sunxi",
    "65100400.phy": "sun4i-usb-phy",
    "67000000.rtc": "sun6i-rtc",
    "leds": "leds-gpio",
    "pwrseq": "pwrseq_simple",
}
PROGRAM = Path(__file__).parent / "init.rs"


def hang_at_once(linux):
    start_code, zimage, description = memory.split(linux)

    return start_code + struct.pack("<I", HANG) + zimage[4:] + description


@unittest.skipUnless("DONGLE_LINUX" in os.environ, "DONGLE_LINUX has to name the linux.bin that linux/build.sh made")
class StartTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        linux = Path(os.environ["DONGLE_LINUX"]).read_bytes()

        # Without a first program, Linux panics. The memory test outlasts the 24 s the watchdog gives a program that has
        # just opened it, so it has to feed it, and without its seconds the first program fails. That's 16, and 8 more
        # from the one ping Linux sends by itself after the opening (watchdog_start in Linux 6.18's watchdog_dev.c)
        cls.crashed, cls.early, cls.healthy, cls.late, cls.middle, cls.tested = emulator.start_all(
            (linux, PROGRAM, "memory-test"), (hang_at_once(linux), PROGRAM), (linux, PROGRAM), (linux, PROGRAM, "hang"),
            (linux,), (linux, PROGRAM, "memory-test 30"))

    def test_clocks_are_sped_up_before_linux(self):
        def value(register):
            return struct.unpack_from("<I", self.early.clocks, register)[0]

        # The formulas are from the V831 datasheet 1.0, chapter 3.3.5. A source of 3 is the sped-up clock
        buses = [value(register) for register in [0x510, 0x51C, 0x520]]
        fast = 24 * ((value(0x020) >> 8 & 0xFF) + 1) / 2
        processor = 24 * ((value(0x000) >> 8 & 0xFF) + 1)

        self.assertEqual([bus >> 24 for bus in [value(0x500), *buses]], [3, 3, 3, 3])
        self.assertEqual([fast / (bus % 4 + 1) / 2 ** (bus >> 8 & 3) for bus in buses], [200, 200, 100])
        self.assertEqual([processor, processor / (value(0x500) % 4 + 1)], [816, 272])
        # Spread spectrum, which would shift the second clock
        self.assertFalse(value(0x020) & 1 << 24)
        # Without these bits a clock never says it's steady. That the code waits for it, and does its steps in the right
        # order, shows only on the chip
        self.assertTrue(value(0x000) & value(0x020) & 1 << 29)
        # The range Ottocast's first startup stage picks
        self.assertEqual(value(0x400) >> 28 & 7, 1)

    def test_crash_of_the_first_program_is_kept(self):
        self.assertIn(b"panicked", memory.in_order(self.crashed.kept_log))

    def test_early_hang_ends_in_recovery(self):
        self.assertEqual(self.early.console, "")
        self.assertTrue(self.early.restarted)
        self.assertTrue(self.early.recovery)

    def test_every_block_gets_its_driver(self):
        # In the kept log, which on the dongle is the only one that can be read
        bound = dict(re.findall(r"bound (\S+) (\S+)", memory.in_order(self.healthy.kept_log).decode()))

        self.assertEqual(bound | DRIVERS, bound, self.healthy.console)

    def test_every_clock_asked_for_exists(self):
        # A driver that asks for a clock its provider lacks is told there's none, and only this line says so
        self.assertNotIn(b"invalid index", memory.in_order(self.healthy.kept_log))

    def test_healthy_start_keeps_running(self):
        self.assertFalse(self.healthy.restarted, self.healthy.console)
        self.assertFalse(self.healthy.recovery)

    def test_late_hang_ends_in_recovery(self):
        self.assertIn(b"bound leds", memory.in_order(self.late.kept_log))
        self.assertNotIn(b"Kernel panic", memory.in_order(self.late.kept_log))
        self.assertTrue(self.late.restarted)
        self.assertTrue(self.late.recovery)

    def test_log_of_a_hang_is_kept(self):
        self.assertRegex(memory.in_order(self.middle.kept_log), rb"(?s)^Booting Linux.*Kernel panic")

    def test_memory_test_finds_nothing_and_ends_in_recovery(self):
        self.assertRegex(memory.in_order(self.tested.kept_log), rb"memory test: [1-9]\d* rounds over 48 MB, 0 errors")
        self.assertTrue(self.tested.restarted)
        self.assertTrue(self.tested.recovery)

    def test_memory_size_is_kept(self):
        self.assertRegex(memory.in_order(self.healthy.kept_log), rb"MemTotal: +[1-9]\d* kB")

    def test_middle_hang_ends_in_recovery(self):
        self.assertIn("Kernel panic", self.middle.console)
        self.assertTrue(self.middle.restarted)
        self.assertTrue(self.middle.recovery)

    def test_start_has_the_whole_16_seconds(self):
        # What stands for 16 seconds, from Linux's drivers/watchdog/sunxi_wdt.c
        self.assertIn("count 11\n", self.early.watchdog)

    def test_usb_port_starts_as_a_device(self):
        self.assertIn("bound 65100400.phy", self.healthy.console)
        self.assertNotIn("Changing dr_mode", self.healthy.console)


if __name__ == "__main__":
    unittest.main()
