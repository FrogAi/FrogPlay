import re
import struct
import subprocess
import tempfile
import time

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import NamedTuple

from tools.recovery import memory

# The dongle's memory, in the emulator too
MEMORY = 0x40000000
# Where the blocks that aren't in SHARED become plain memory, above the dongle's 64 MB
MOVED = 0x60000000
# Every register the code in front of Linux uses, as its own literals name them
CLOCKS = 0x03001000
RECOVERY_MARK = 0x5AA5A55A
RECOVERY_REGISTER = 0x07000108
WATCHDOG = 0x030090B0
# Seconds. The watchdog waits 16, and Linux starts it again in its first few
RUN = 30
# What clocks.S starts the two main clocks with, and the bit that says they're steady. Plain memory never sets it
STARTED_CLOCKS = [0x88003100, 0x8A002100]
STEADY = 1 << 28
# From Linux's arch/arm/boot/compressed/head.S, and where it stands in zImage
ZIMAGE_MARK = 0x016F2818
ZIMAGE_MARK_PLACE = 0x24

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

    clocks: bytes
    console: str
    kept_log: bytes


def build_programs(program, folder):
    def run(*command):
        subprocess.run(command, check=True, cwd=folder)

    (folder / "programs/dev").mkdir(parents=True)
    (folder / "programs/sys").mkdir()
    run("mknod", "programs/dev/console", "c", "5", "1")
    run("rustc", "--edition=2024", "--target=armv7-unknown-linux-musleabihf", "-C", "linker=rust-lld", "-C",
        "strip=symbols", "-o", "programs/init", program)
    run("sh", "-c", "cd programs && find . | cpio --create --format=newc --quiet > ../programs.cpio")


def move_code(code):
    for value in STARTED_CLOCKS:
        code = code.replace(struct.pack("<I", value), struct.pack("<I", value | STEADY))
    for register in [CLOCKS, RECOVERY_REGISTER, WATCHDOG]:
        code = code.replace(struct.pack("<I", register), struct.pack("<I", moved(register)))

    return code


def move_registers(match):
    values = [int(value, 16) for value in match[1].split()]
    if 0x03000000 <= values[0] < 0x08000000:
        values[::2] = map(moved, values[::2])

    return f"reg = <{' '.join(map(hex, values))}>;"


def moved(register):
    for start, place in SHARED.items():
        if 0 <= register - start < 0x20:
            return place + register - start

    return register + MOVED


def split(linux):
    begin = linux.index(struct.pack("<I", ZIMAGE_MARK)) - ZIMAGE_MARK_PLACE
    first, last = struct.unpack_from("<II", linux, begin + ZIMAGE_MARK_PLACE + 4)
    end = begin + last - first

    return linux[:begin], linux[begin:end], linux[end:]


def start(linux, program=None, arguments=""):
    with tempfile.TemporaryDirectory() as folder:
        return start_in(Path(folder), linux, program, arguments)


def start_all(*cases):
    with ThreadPoolExecutor() as pool:
        return list(pool.map(lambda case: start(*case), cases))


def start_in(folder, linux, program, arguments):
    def run(*command, **options):
        return subprocess.run(command, check=True, cwd=folder, **options).stdout

    # With no-reboot, it ends when the watchdog restarts the chip
    emulator = ["qemu-system-arm", "-M", "orangepi-pc,memory-backend=memory", "-display", "none", "-m", "1G",
                "-monitor", "none", "-no-reboot", "-object",
                "memory-backend-file,id=memory,mem-path=memory,share=on,size=1G", "-serial", "file:console",
                "-device", f"loader,addr={MEMORY:#x},cpu-num=0,file=clocks.bin,force-raw=on",
                "-device", f"loader,addr={memory.LINUX:#x},file=linux.bin,force-raw=on"]

    start_code, zimage, description = split(linux)

    description = run("dtc", "-q", "-I", "dtb", "-O", "dts", input=description, stdout=subprocess.PIPE).decode()
    description = re.sub(r"reg = <([^>]*)>;", move_registers, description)
    # The console's interrupt is 49 on the V831 and 0 on the H3
    description = re.sub(r"(serial@5000000 \{.*?interrupts = <0x00 )0x31", r"\g<1>0x00", description, flags=re.DOTALL)
    description = re.sub(r'(bootargs = "[^"]*)', rf"\g<1> {arguments}", description)

    if program:
        build_programs(program, folder)
        description = description.replace(
            "chosen {", "chosen { linux,initrd-start = <0x43000000>; linux,initrd-end = <0x43400000>;")
        emulator += ["-device", "loader,addr=0x43000000,file=programs.cpio,force-raw=on"]

    run("dtc", "-q", "-O", "dtb", "-o", "moved.dtb", input=description.encode())
    (folder / "clocks.bin").write_bytes(move_code(memory.build_clocks(folder)))
    (folder / "linux.bin").write_bytes(move_code(start_code) + zimage + (folder / "moved.dtb").read_bytes())

    began = time.monotonic()
    try:
        run(*emulator, timeout=RUN)
        restarted = True
    except subprocess.TimeoutExpired:
        restarted = False
    seconds = time.monotonic() - began

    console = (folder / "console").read_text(errors="replace")
    with (folder / "memory").open("rb") as file:
        file.seek(moved(CLOCKS) - MEMORY)
        clocks = file.read(0x1000)
        file.seek(memory.LOG - MEMORY)
        kept_log = file.read(memory.LOG_SIZE)
        file.seek(moved(RECOVERY_REGISTER) - MEMORY)
        recovery = file.read(4) == struct.pack("<I", RECOVERY_MARK)

    return Start(recovery, restarted, seconds, clocks, console, kept_log)
