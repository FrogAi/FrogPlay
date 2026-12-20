import os
import re
import struct
import subprocess
import tempfile
import time
import unittest

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import NamedTuple

# An ARM instruction that jumps to itself
HANG = 0xEAFFFFFE
# Where the hardware description has Linux keep its log
KEPT_LOG = 0x41998000
# The dongle's memory, in the emulator too
MEMORY = 0x40000000
# Where the blocks that aren't in SHARED become plain memory, above the dongle's 64 MB
MOVED = 0x60000000
RECOVERY_MARK = 0x5AA5A55A
RECOVERY_REGISTER = 0x07000108
# Seconds. The watchdog waits 16, and Linux starts it again in its first few
RUN = 30
WATCHDOG = 0x030090B0
# From Linux's arch/arm/boot/compressed/head.S, and where it stands in zImage
ZIMAGE_MARK = 0x016F2818
ZIMAGE_MARK_PLACE = 0x24

# The clock registers as a startup stage would leave them: both PLLs on and steady, at 816 MHz and 1.2 GHz
CLOCKS = {
    0x03001000: 0xB9002100,
    0x03001020: 0xB9003100,
}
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
}
FOLDER = Path(__file__).parent
# Where QEMU's Orange Pi PC has the blocks it shares with the V831, from the H3 datasheet 1.2, chapter 4.1
SHARED = {
    0x030090A0: 0x01C20CA0,
    0x03021000: 0x01C81000,
    0x03022000: 0x01C82000,
    0x03024000: 0x01C84000,
    0x03026000: 0x01C86000,
    0x05000000: 0x01C28000,
}


class Start(NamedTuple):
    recovery: bool
    restarted: bool

    seconds: float

    console: str
    kept_log: bytes


def moved(register):
    for start, place in SHARED.items():
        if 0 <= register - start < 0x20:
            return place + register - start

    return register + MOVED


def move_registers(match):
    values = [int(value, 16) for value in match[1].split()]
    if 0x03000000 <= values[0] < 0x08000000:
        values[::2] = map(moved, values[::2])

    return f"reg = <{' '.join(map(hex, values))}>;"


def build_programs(folder):
    def run(*command):
        subprocess.run(command, check=True, cwd=folder)

    (folder / "programs/dev").mkdir(parents=True)
    (folder / "programs/sys").mkdir()
    run("mknod", "programs/dev/console", "c", "5", "1")
    run("rustc", "--edition=2024", "--target=armv7-unknown-linux-musleabihf", "-C", "linker=rust-lld", "-C",
        "strip=symbols", "-o", "programs/init", FOLDER / "init.rs")
    run("sh", "-c", "cd programs && find . | cpio --create --format=newc --quiet > ../programs.cpio")

    return folder / "programs.cpio"


def split(linux):
    begin = linux.index(struct.pack("<I", ZIMAGE_MARK)) - ZIMAGE_MARK_PLACE
    first, last = struct.unpack_from("<II", linux, begin + ZIMAGE_MARK_PLACE + 4)
    end = begin + last - first

    return linux[:begin], linux[begin:end], linux[end:]


def start(linux, programs, folder, hang):
    def run(*command, **options):
        return subprocess.run(command, check=True, cwd=folder, **options).stdout

    start_code, zimage, description = split(linux)

    for register in [RECOVERY_REGISTER, WATCHDOG]:
        start_code = start_code.replace(struct.pack("<I", register), struct.pack("<I", moved(register)))
    if hang == "early":
        zimage = struct.pack("<I", HANG) + zimage[4:]

    description = run("dtc", "-q", "-I", "dtb", "-O", "dts", input=description, stdout=subprocess.PIPE).decode()
    description = re.sub(r"reg = <([^>]*)>;", move_registers, description)
    # The console's interrupt is 49 on the V831 and 0 on the H3
    description = re.sub(r"(serial@5000000 \{.*?interrupts = <0x00 )0x31", r"\g<1>0x00", description, flags=re.DOTALL)

    if hang != "middle":
        description = description.replace(
            "chosen {", "chosen { linux,initrd-start = <0x43000000>; linux,initrd-end = <0x43400000>;")
    if hang == "late":
        description = description.replace('bootargs = "', 'bootargs = "hang ')

    run("dtc", "-q", "-O", "dtb", "-o", "moved.dtb", input=description.encode())
    (folder / "linux.bin").write_bytes(start_code + zimage + (folder / "moved.dtb").read_bytes())

    # With no-reboot, it ends when the watchdog restarts the chip
    emulator = ["qemu-system-arm", "-M", "orangepi-pc,memory-backend=memory", "-display", "none", "-m", "1G",
                "-monitor", "none", "-no-reboot", "-object",
                "memory-backend-file,id=memory,mem-path=memory,share=on,size=1G", "-serial", "file:console",
                "-device", "loader,addr=0x4007f840,cpu-num=0,file=linux.bin,force-raw=on",
                "-device", f"loader,addr=0x43000000,file={programs},force-raw=on"]
    for register, value in CLOCKS.items():
        emulator += ["-device", f"loader,addr={moved(register):#x},data={value:#x},data-len=4"]

    began = time.monotonic()
    try:
        run(*emulator, timeout=RUN)
        restarted = True
    except subprocess.TimeoutExpired:
        restarted = False
    seconds = time.monotonic() - began

    with (folder / "memory").open("rb") as memory:
        memory.seek(KEPT_LOG - MEMORY)
        kept_log = memory.read(0x10000)
        memory.seek(moved(RECOVERY_REGISTER) - MEMORY)
        recovery = memory.read(4) == struct.pack("<I", RECOVERY_MARK)

    return Start(recovery, restarted, seconds, (folder / "console").read_text(errors="replace"), kept_log)


@unittest.skipUnless("DONGLE_LINUX" in os.environ, "DONGLE_LINUX has to name the linux.bin that linux/build.sh made")
class StartTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        linux = Path(os.environ["DONGLE_LINUX"]).read_bytes()

        with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor() as pool:
            programs = build_programs(Path(folder))

            runs = {}
            for hang in ["early", "late", "middle", "none"]:
                run_folder = Path(folder) / hang
                run_folder.mkdir()
                runs[hang] = pool.submit(start, linux, programs, run_folder, hang)

            cls.early, cls.late, cls.middle, cls.healthy = [run.result() for run in runs.values()]

    def test_early_hang_ends_in_recovery(self):
        self.assertEqual(self.early.console, "")
        self.assertTrue(self.early.restarted)
        self.assertTrue(self.early.recovery)

    def test_every_block_gets_its_driver(self):
        bound = dict(re.findall(r"bound (\S+) (\S+)", self.healthy.console))

        self.assertEqual(bound | DRIVERS, bound, self.healthy.console)

    def test_healthy_start_keeps_running(self):
        self.assertFalse(self.healthy.restarted, self.healthy.console)
        self.assertFalse(self.healthy.recovery)

    def test_late_hang_ends_in_recovery(self):
        self.assertIn("bound leds", self.late.console)
        self.assertTrue(self.late.restarted)
        self.assertTrue(self.late.recovery)

    def test_log_of_a_hang_is_kept(self):
        self.assertIn(b"Kernel panic", self.middle.kept_log)

    def test_middle_hang_ends_in_recovery(self):
        self.assertIn("Kernel panic", self.middle.console)
        self.assertTrue(self.middle.restarted)
        self.assertTrue(self.middle.recovery)

    def test_start_has_the_whole_16_seconds(self):
        self.assertGreater(self.early.seconds, 15)

    def test_usb_port_starts_as_a_device(self):
        self.assertIn("bound 65100400.phy", self.healthy.console)
        self.assertNotIn("Changing dr_mode", self.healthy.console)


if __name__ == "__main__":
    unittest.main()
