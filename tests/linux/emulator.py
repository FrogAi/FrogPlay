# Starts our Linux in QEMU, which has no V831. Its Orange Pi PC, with an Allwinner H3, has the same processor, watchdog,
# interrupt controller and serial ports, so the start only needs its registers moved
import re
import struct
import subprocess
import tempfile
import time

from pathlib import Path, PurePosixPath
from types import SimpleNamespace

from tools import build
from tools.recovery import flash, memory, records

# The V831's clocks, pins, USB port and clock chip, whose registers the tests read after a start
BLOCKS = [0x03001000, 0x0300B000, 0x05100000, 0x07000000]
# The V831's watchdog and interrupt controller, and where the H3 has them (H3 datasheet 1.2, chapter 4.1)
MOVED = {
    0x030090A0: 0x01C20CA0,
    0x03021000: 0x01C81000,
    0x03022000: 0x01C82000,
}
# How much higher every other block goes, to become plain memory in the 1 GB that the Orange Pi PC has from RAM on
PLAIN = 0x60000000
RAM = 0x40000000
# A pretend flash, in memory that our Linux doesn't know of
FLASH = 0x50000000
# Its second USB port for full speed, as Linux knows such ports in general (H3 datasheet 1.2, chapters 4.1 and 4.12).
# Its network is a USB device there, with this PC behind it
USB_PORT = '''
	usb@1c1b400 {
		compatible = "generic-ohci";
		interrupts = <0x00 0x4b 0x04>;
		reg = <0x1c1b400 0x100>;
	};
'''
NETWORK = ["-netdev", "user,id=home", "-device", "usb-net,bus=usb-bus.5,netdev=home"]
# The emulator lays a block of its own over the first 4 KiB of RAM (allwinner-h3-dramc.row-mirror in its `info mtree`)
START = 0x40001000
# Seconds a start gets. The longest is a memory test of 30, and the watchdog's 16 behind it
LIMIT = 60


def compile_program(source, program):
    # Stripped it's 0.4 MB and not 5, and it stays in the memory that the memory test needs
    subprocess.run([
        "rustc", "-C", "linker=rust-lld", "-C", "strip=symbols", "-O", "--edition=2024", f"--target={build.DONGLE}",
        "-o", program, Path(__file__).parent / source], check=True)


def emulated(address):
    # Its place in the emulator's memory
    if address < RAM:
        address += PLAIN

    return address - RAM


def firmware(radio):
    # As programs() takes it. radio/build.sh puts it beside hostapd
    folder = radio / "firmware"
    return {f"/lib/firmware/{file.relative_to(folder)}": file for file in folder.rglob("*") if file.is_file()}


def log(start):
    return re.sub(r"^\[ *\d+\.\d+\] ", "", log_with_times(start), flags=re.MULTILINE)


def log_with_times(start):
    # With the seconds that Linux puts in front of each line. The dongle's can hold wrong digits
    return memory.in_order(start.kept).decode(errors="replace")


def modules(linux):
    # As programs() takes them. linux/build.sh puts them beside its Linux
    return {f"/modules/{file.name}": file for file in (linux.parent / "modules").iterdir()}


def moved(linux, arguments, nodes):
    # `nodes` are more devices, for the description
    zimage, description = memory.split(linux)

    text = re.sub(r"(0x\w+) (0x\w+)", moved_block, memory.description_text(description))
    text = re.sub(r'bootargs = "', rf"\g<0>{arguments} ", text)
    # Without it Linux reads how fast the emulator's timer runs
    text = re.sub(r"(\ttimer \{[^}]*)clock-frequency = <\w+>;", r"\1", text)
    text = re.sub(r"(?=\n\};\s*$)", lambda _: nodes, text)
    description = subprocess.run(
        ["dtc", "-O", "dtb", "-q"], check=True, input=text.encode(), stdout=subprocess.PIPE).stdout

    return zimage + description


def moved_block(pair):
    address = int(pair[1], 16)
    if 0x03000000 <= address < 0x08000000:
        address = MOVED.get(address, address + PLAIN)

    return f"{address:#x} {pair[2]}"


def pretend_flash(name, start, size):
    # What Linux has to hear at its start. Only one with tests/linux/swap.options knows what to do with it
    return f"phram.phram={name},{start:#x},{size:#x},{records.BLOCK:#x}"


def programs(linux, source, files={}):
    # As the first program of a Linux, in the archive that Linux unpacks, with the files that go beside it, by their
    # paths there. Linux's own tool for that is built beside it
    with tempfile.TemporaryDirectory() as folder:
        program = Path(folder) / "init"
        compile_program(source, program)

        folders = {str(folder) for path in files for folder in PurePosixPath(path).parents} - {"/"}
        entries = "\n".join([
            # In order, so that each comes before what's in it
            *(f"dir {folder} 755 0 0" for folder in sorted({"/dev", "/proc", "/sys"} | folders)),
            *(f"file {path} {file} 755 0 0" for path, file in sorted({"/init": program, **files}.items())),
            # Rust opens it at a program's start in place of the console, which this Linux doesn't have
            "nod /dev/null 666 0 0 c 1 3"])
        tool = next(linux.parent.glob("linux-*/usr/gen_init_cpio"))

        return subprocess.run([tool, "-"], check=True, input=entries.encode(), stdout=subprocess.PIPE).stdout


def replaced(code, numbers):
    for old, new in numbers.items():
        code = code.replace(struct.pack("<I", old), struct.pack("<I", new))

    return code


def start(linux, first_programs=b"", arguments="", there={}, with_network=False):
    # `there` is what an earlier start has left, in memory and in the clock chip, by its address. All of it is read back
    if first_programs:
        linux = memory.prepared(linux, first_programs, arguments)
    if FLASH in there:
        parts = ",".join(f"{size:#x}@{start:#x}({name})" for name, (start, size) in flash.LAYOUT.items())
        flash_arguments = f"{pretend_flash('flash', FLASH, flash.SIZE)} mtdparts=flash:{parts}"
    else:
        flash_arguments = ""
    if with_network:
        network = NETWORK
        nodes = USB_PORT
    else:
        network = []
        nodes = ""

    with tempfile.TemporaryDirectory() as folder:
        # The start code waits until both PLLs say they're steady, with bit 28, and plain memory never does
        first = replaced(memory.build_start(), {
            0x03001000: 0x63001000,
            0x030090B0: 0x01C20CB0,
            0x0300B000: 0x6300B000,
            0x07000108: 0x67000108,
            0x88003100: 0x88003100 | 1 << 28,
            0x8A002100: 0x8A002100 | 1 << 28,
        })

        ram = Path(folder) / "ram"
        with ram.open("wb") as file:
            file.truncate(1 << 30)
            for address, data in [
                (START, first), (memory.LINUX, moved(linux, flash_arguments, nodes)), (memory.PROGRAMS, first_programs),
                *there.items()]:
                file.seek(emulated(address))
                file.write(data)

        begin = time.monotonic()
        emulator = subprocess.run([
            "timeout", str(LIMIT), "qemu-system-arm", "-M", "orangepi-pc,memory-backend=ram", "-device",
            f"loader,addr={START:#x},cpu-num=0", "-display", "none", "-no-reboot", "-object",
            f"memory-backend-file,id=ram,mem-path={ram},share=on,size=1G", "-serial", "null", "-trace",
            "allwinner_wdt_update_timer", *network], stderr=subprocess.PIPE, text=True)
        seconds = time.monotonic() - begin

        registers = {}
        with ram.open("rb") as file:
            for block in BLOCKS:
                file.seek(emulated(block))
                registers |= {block + 4 * place: value for place, (value,) in enumerate(
                    struct.iter_unpack("<I", file.read(0x1000)))}

            file.seek(emulated(memory.LOG))
            kept = file.read(memory.LOG_SIZE)

            left = {}
            for address, data in there.items():
                file.seek(emulated(address))
                left[address] = file.read(len(data))

        return SimpleNamespace(
            end=emulator.returncode, kept=kept, registers=registers, seconds=seconds, there=left,
            watchdog=emulator.stderr)
