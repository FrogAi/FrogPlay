import os
import re
import struct
import subprocess
import tempfile
import time
import unittest

from pathlib import Path

# Where the blocks that aren't in SHARED become plain memory, above the dongle's 64 MB
MOVED = 0x60000000

# The clock registers as a startup stage would leave them: both PLLs on and steady, at 816 MHz and 1.2 GHz
CLOCKS = {
    0x03001000: 0xB9002100,
    0x03001020: 0xB9003100,
}
# What each of the dongle's blocks has to be taken by, under its address in the emulator. Plain memory answers nothing,
# so this can't show the flash, the radio or the USB host ports, or that a clock, an interrupt or a pin is the right one
DRIVERS = {
    "1c28000.serial": "dw-apb-uart",
    "63001000.clock": "sun8i-v831-ccu",
    "63002000.dma-controller": "sun6i-dma",
    "630090a0.watchdog": "sunxi-wdt",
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
    0x03021000: 0x01C81000,
    0x03022000: 0x01C82000,
    0x03024000: 0x01C84000,
    0x03026000: 0x01C86000,
    0x05000000: 0x01C28000,
}
# Passes the hardware description behind Linux on to it, as USB recovery does
START = ".arm\nmov r0, #0\nmvn r1, #0\nmov r2, #0\nldr r3, =0x40008000\nbx r3\n"


def moved(match):
    values = [int(value, 16) for value in match[1].split()]
    if 0x03000000 <= values[0] < 0x08000000:
        starts = [SHARED.get(start, start + MOVED) for start in values[::2]]
        values = [value for pair in zip(starts, values[1::2]) for value in pair]

    return f"reg = <{' '.join(map(hex, values))}>;"


def start(linux, folder):
    def run(*command, **options):
        return subprocess.run(command, check=True, cwd=folder, **options).stdout

    # Linux's own size, from its header in arch/arm/boot/compressed/head.S
    begin, end = struct.unpack_from("<II", linux, 0x28)
    description = run("dtc", "-q", "-I", "dtb", "-O", "dts", input=linux[end - begin:], stdout=subprocess.PIPE).decode()
    description = re.sub(r"reg = <([^>]*)>;", moved, description)

    # The console's interrupt is 49 on the V831 and 0 on the H3
    description = re.sub(r"(serial@5000000 \{.*?interrupts = <0x00 )0x31", r"\g<1>0x00", description, flags=re.DOTALL)
    programs = "linux,initrd-start = <0x43000000>; linux,initrd-end = <0x43400000>;"
    description = description.replace("chosen {", f"chosen {{ {programs}")

    (folder / "programs/dev").mkdir(parents=True)
    (folder / "programs/sys").mkdir()
    run("mknod", "programs/dev/console", "c", "5", "1")
    run("arm-linux-gnueabihf-gcc", "-O2", "-static", "-Wall", "-Wextra", "-o", "programs/init", FOLDER / "init.c")
    run("sh", "-c", "cd programs && find . | cpio --create --format=newc --quiet > ../programs.cpio")

    (folder / "start.S").write_text(START)
    run("arm-linux-gnueabihf-gcc", "-c", "start.S")
    run("arm-linux-gnueabihf-objcopy", "-O", "binary", "start.o", "start.bin")

    run("dtc", "-q", "-O", "dtb", "-o", "moved.dtb", input=description.encode())
    (folder / "linux.bin").write_bytes(linux[:end - begin] + (folder / "moved.dtb").read_bytes())

    emulator = ["qemu-system-arm", "-M", "orangepi-pc", "-display", "none", "-m", "1G", "-monitor", "none",
                "-serial", "file:console", "-device", "loader,addr=0x43f00000,cpu-num=0"]
    for file, address in {"linux.bin": 0x40008000, "programs.cpio": 0x43000000, "start.bin": 0x43F00000}.items():
        emulator += ["-device", f"loader,addr={address:#x},file={file},force-raw=on"]
    for register, value in CLOCKS.items():
        emulator += ["-device", f"loader,addr={register + MOVED:#x},data={value:#x},data-len=4"]

    console = folder / "console"
    with subprocess.Popen(emulator, cwd=folder) as machine:
        # It takes about 3 seconds
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            time.sleep(0.2)
            if console.exists() and b"every driver listed" in console.read_bytes():
                break
        machine.kill()

    return console.read_text(errors="replace")


@unittest.skipUnless("DONGLE_LINUX" in os.environ, "DONGLE_LINUX has to name the linux.bin that linux/build.sh made")
class StartTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with tempfile.TemporaryDirectory() as folder:
            cls.console = start(Path(os.environ["DONGLE_LINUX"]).read_bytes(), Path(folder))

    def test_every_block_gets_its_driver(self):
        bound = dict(re.findall(r"bound (\S+) (\S+)", self.console))

        self.assertEqual(bound | DRIVERS, bound, self.console)

    def test_usb_port_starts_as_a_device(self):
        self.assertIn("every driver listed", self.console)
        self.assertNotIn("Changing dr_mode", self.console)


if __name__ == "__main__":
    unittest.main()
