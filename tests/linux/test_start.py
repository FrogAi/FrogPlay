import os
import re
import struct
import subprocess
import tempfile
import unittest

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from tests.linux import emulator
from tools.recovery import memory

# Which driver takes each block that the emulator can show, as Linux names both
BOUND = {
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
# QEMU ends with 0 when the watchdog restarts the chip, and timeout with 124 when it still runs. Behind that is the mark
# that Ottocast's first startup stage looks for
IN_RECOVERY = (0, 0x5AA5A55A)
RUNNING = (124, 0)


class FirstProgramTest(unittest.TestCase):
    def test_counts_wrong_memory(self):
        with tempfile.TemporaryDirectory() as folder:
            tests = Path(folder) / "tests"
            subprocess.run(["rustc", "--edition=2024", "--test", "-o", tests,
                            Path(__file__).parent / "first_program.rs"], check=True)

            subprocess.run([tests, "--quiet"], check=True)


@unittest.skipUnless("DONGLE_LINUX" in os.environ, "DONGLE_LINUX has to name our linux.bin")
class StartTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        file = Path(os.environ["DONGLE_LINUX"])

        first_programs = emulator.programs(file, "first_program.rs")
        linux = file.read_bytes()
        start_code, zimage, description = memory.split(linux)

        # Without a driver for the watchdog the first program ends, and the first instruction of the stuck one jumps to
        # itself
        starts = {
            "alone": [linux],
            "crash": [linux.replace(b"sun6i-a31-wdt", b"no-driver-wdt"), first_programs],
            "hang": [linux, first_programs, "hang"],
            "healthy": [linux, first_programs],
            "memory test": [linux, first_programs, "memory-test 30"],
            "stuck": [start_code + struct.pack("<I", 0xEAFFFFFE) + zimage[4:] + description],
        }
        with ThreadPoolExecutor() as pool:
            running = {name: pool.submit(emulator.start, *given) for name, given in starts.items()}
        cls.starts = {name: start.result() for name, start in running.items()}

    def test_clocks_before_linux(self):
        # The stuck one's, since Linux turns some of them on itself. test_drivers.py has the speeds
        registers = self.starts["stuck"].registers

        # The processor's bus gets a third of its 816 MHz, 272
        self.assertEqual(registers[0x03001500] & 3, 2)
        # Both PLLs say when they're steady, the second has no spread spectrum, and the first has Ottocast's range
        self.assertEqual((registers[0x03001000] >> 29 & 1, registers[0x03001020] >> 29 & 1), (1, 1))
        self.assertEqual((registers[0x03001020] >> 24 & 1, registers[0x03001400] >> 28 & 7), (0, 1))

    def test_crashed_program(self):
        start = self.starts["crash"]

        self.assertIn("panicked", log(start))
        self.assertEqual(ending(start), IN_RECOVERY)

    def test_every_block_has_its_driver(self):
        found = re.findall(r"^bound (\S+) (\S+)$", log(self.starts["hang"]), re.MULTILINE)

        self.assertLessEqual(BOUND.items(), dict(found).items())

    def test_every_clock_exists(self):
        self.assertNotIn("invalid index", log(self.starts["hang"]))

    def test_healthy_start(self):
        start = self.starts["healthy"]

        self.assertEqual(ending(start), RUNNING)

    def test_late_hang(self):
        start = self.starts["hang"]

        self.assertNotIn("panic", log(start))
        self.assertEqual(ending(start), IN_RECOVERY)

    def test_linux_that_never_runs(self):
        start = self.starts["stuck"]

        self.assertEqual(start.console, "")
        # 16 seconds
        self.assertIn("count 11", start.watchdog)
        self.assertEqual(ending(start), IN_RECOVERY)

    def test_memory_size(self):
        self.assertRegex(log(self.starts["hang"]), r"(?m)^MemTotal: +\d+ kB$")

    def test_memory_test(self):
        start = self.starts["memory test"]

        self.assertRegex(log(start), r"(?m)^memory test: [1-9]\d* rounds over 48 MB, 0 errors$")
        self.assertEqual(ending(start), IN_RECOVERY)

    def test_no_first_program(self):
        start = self.starts["alone"]

        self.assertIn("Kernel panic", start.console)
        self.assertRegex(log(start), r"(?s)\ABooting Linux.*Kernel panic")
        self.assertEqual(ending(start), IN_RECOVERY)

    def test_radio_clock(self):
        # Linux switches off a clock that nothing uses, and this one is off at bit 31
        self.assertEqual(self.starts["hang"].registers[0x07000160], 1 << 31)

    def test_usb_port_starts_as_a_device(self):
        start = self.starts["hang"]

        # The PHY tells the port which it is: 3 for a device, and 2 for a host
        self.assertEqual(start.registers[0x05100400] >> 14 & 3, 3)
        # And it can become one
        self.assertIn("MUSB HDRC host driver", log(start))


def ending(start):
    return start.end, start.registers[0x07000108]


def log(start):
    return memory.in_order(start.kept).decode()


if __name__ == "__main__":
    unittest.main()
