import re
import struct
import subprocess
import sys
import tempfile
import time

from pathlib import Path

from tools.recovery import flash

HERE = Path(__file__).parent
# Seconds the dongle gets to leave recovery, and to come back, which took 18 in ten starts of
# tests/linux/first_program.rs
LIMIT = 90
# Where Ottocast's U-Boot puts what it starts, behind the header it reads. A Linux from here goes there too (chosen)
LINUX = 0x4007F840
# Where the hardware description has Linux keep its log, and how that starts, from Linux's fs/pstore/ram_core.c. The
# memory fades until it's set up again, so a log read late can hold wrong digits
LOG = 0x41998000
LOG_HEADER = struct.Struct("<4sII")
LOG_MARK = b"DBGC"
LOG_SIZE = 0x10000
# Where the first programs wait: past what Linux unpacks itself into and the memory it keeps, inside the dongle's 64 MB
# (chosen)
PROGRAMS = 0x43000000
# Where the first startup stage keeps the settings of the dongle's own memory: 24 numbers, in the order xfel has them
SETTINGS = (0x38, 96)
# Where xfel 1.4.0's chips/v831.c puts the program that sets the memory up, and its settings. start.S takes its place
SETUP = 0x22000
SETUP_SETTINGS = 0x27400
# What that program leaves behind when the memory works, and where
SETUP_WORKED = (0x27200, b"DRAM")
# Allwinner's USB number, in recovery
VENDOR = "1f3a"
# From Linux's arch/arm/boot/compressed/head.S, and where it stands in zImage
ZIMAGE_MARK = 0x016F2818
ZIMAGE_MARK_PLACE = 0x24


def assemble(source, **numbers):
    given = [f"-D{name}={number:#x}" for name, number in numbers.items()]
    with tempfile.TemporaryDirectory() as folder:
        for command in [
            ["arm-linux-gnueabihf-gcc", "-c", *given, "-o", "program.o", source],
            ["arm-linux-gnueabihf-objcopy", "-O", "binary", "program.o", "program.bin"]]:
            subprocess.run(command, check=True, cwd=folder)

        return (Path(folder) / "program.bin").read_bytes()


def build_start(next_program=LINUX):
    return assemble(HERE / "start.S", LINUX=next_program)


def description_text(description):
    return subprocess.run(
        ["dtc", "-I", "dtb", "-O", "dts", "-q"], check=True, input=description, stdout=subprocess.PIPE).stdout.decode()


def in_order(kept):
    mark, start, size = LOG_HEADER.unpack_from(kept)
    if mark != LOG_MARK:
        raise ValueError(
            "No log is there. Either the dongle lost power since that start, or Linux stopped before it could keep one")

    log = kept[LOG_HEADER.size:][:size]

    # Once it's full, Linux goes on at its beginning
    return log[start:] + log[:start]


def in_recovery():
    return any(map(is_recovery, Path("/sys/bus/usb/devices").glob("*/idVendor")))


def is_recovery(maker):
    # The tests' own USB device has the same numbers, but it's a fast one (480), and recovery isn't
    return maker.read_text().strip() == VENDOR and maker.with_name("speed").read_text().strip() == "12"


def prepared(linux, programs, arguments, place=PROGRAMS):
    zimage, description = split(linux)

    text, given = re.subn(
        r'bootargs = "[^"]*', lambda match: f"{match[0]} {arguments}", description_text(description))

    end = place + len(programs)
    text, placed = re.subn(
        r"chosen \{", f"chosen {{ linux,initrd-start = <{place:#x}>; linux,initrd-end = <{end:#x}>;", text)

    if given == 0 or placed == 0:
        raise ValueError("This Linux's hardware description has no place for the first programs or their arguments")

    description = subprocess.run(
        ["dtc", "-O", "dtb", "-q"], check=True, input=text.encode(), stdout=subprocess.PIPE).stdout

    return zimage + description


def read(start, size):
    return flash.xfel_read(start, size)


def run(start, program):
    write(start, program)
    # Makes the processor let go of the program that ran there before, which exec doesn't
    flash.xfel("read32", hex(start))
    flash.xfel("exec", hex(start))


def set_up(source):
    program = re.search(r"dram_bin\[\] = \{(.*?)\};", source.read_text(), re.DOTALL)[1]

    write(SETUP_SETTINGS, flash.read(*SETTINGS))
    run(SETUP, bytes(int(value, 16) for value in re.findall(r"0x\w\w", program)))

    place, worked = SETUP_WORKED
    if read(place, len(worked)) != worked:
        raise ValueError("The dongle's memory didn't start up. This wrote nothing to its flash, so unless a write "
                         "before it failed, it's safe to unplug it and try again from recovery")


def split(linux):
    mark, first, last = struct.unpack_from("<3I", linux, ZIMAGE_MARK_PLACE)
    if mark != ZIMAGE_MARK:
        raise ValueError("This isn't our linux.bin, a zImage with its hardware description behind it")

    return linux[:last - first], linux[last - first:]


def start(linux, programs=None, arguments=""):
    # What can fail on the PC comes first, while the last one's log is still there
    if programs is not None:
        linux = prepared(linux, programs, arguments)
    first = build_start()

    # Takes the last one's log away, so it can't be taken for this one's
    write(LOG, bytes(LOG_HEADER.size))

    if programs is not None:
        write(PROGRAMS, programs)
    write(LINUX, linux)
    run(SETUP, first)


def wait_until_recovery(wanted, limit=LIMIT):
    end = time.monotonic() + limit
    # Asking xfel instead could hang it, when the dongle leaves in the middle of its answer
    while in_recovery() != wanted:
        if time.monotonic() > end:
            raise TimeoutError(f"Nothing changed for {limit} s. Look whether usbipd still hands the dongle to WSL")
        time.sleep(0.5)


def write(start, data):
    flash.xfel_write(start, data)


if __name__ == "__main__":
    # xfel's own chips/v831.c, then the linux.bin to start, its first programs and their arguments, or nothing to read
    # the last one's log
    source, *rest = sys.argv[1:]

    set_up(Path(source))
    if not rest:
        sys.stdout.buffer.write(in_order(read(LOG, LOG_SIZE)))
    elif len(rest) == 1:
        start(Path(rest[0]).read_bytes())
    else:
        start(Path(rest[0]).read_bytes(), Path(rest[1]).read_bytes(), " ".join(rest[2:]))
