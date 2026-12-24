# Puts our software into the dongle's flash, or Ottocast's back into it. The dongle has to be in USB recovery and stays
# there, and a run that was cut short is started again. In WSL as root, from the project's folder, with the folder of
# xfel 1.4.0 on the PATH:
#   python3 -B -m tools.recovery.install <backup> <software> <country>
#   python3 -B -m tools.recovery.install <backup>
# <backup> holds the dongle's whole flash as first.bin and second.bin, <software> is what tools/pack.py made, and
# <country> the two letters of where the dongle is used, such as US
import hashlib
import shutil
import struct
import sys
import zlib

from pathlib import Path

from loader.build import PLACE
from tools.recovery import flash, memory, records, second_stage

# The clock chip's first word, where the loader says which copy it starts, and that one how it went
START = 0x07000100
# The watchdog's words, V833/V831 datasheet 1.0, chapter 3.6.6
WATCHDOG = 0x030090A0
FINE = 3

BLOCK = 0x10000
SIZE = 0x1000000
# Ottocast's settings page changes what comes before this in `private`, and the rest is the dongle's own for good
IDENTITY = 240
# Of the slot with the two startup stages that all this was tried with
STARTUP_STAGES = ""
# Chosen
TIMES = 20


def change(now, wanted, parts):
    # In their order, block by block, so that a run that was cut short goes on where it was
    for start, end in parts:
        for place in range(start, end, BLOCK):
            block = wanted[place:place + BLOCK]
            if now[place:place + BLOCK] != block:
                flash.write(place, bytes(block))
                now[place:place + BLOCK] = block


def check(backup):
    # Everything that has to be right before the first write, and the flash as it is now
    now = bytearray(flash.read(0, SIZE))

    start, end = place("uboot")
    if hashlib.sha256(now[start:end]).hexdigest() != STARTUP_STAGES:
        raise ValueError("This dongle's startup stages aren't the ones that our software was tried with")

    start, end = place("private")
    own = start + IDENTITY
    if not backup[own:end].strip(b"\xff"):
        own = start
    if now[own:end] != backup[own:end]:
        raise ValueError(
            "The backup is from another dongle, or a setting was changed on Ottocast's page after it was made")

    second_stage.check_settings()

    return now


def compare(wanted):
    if flash.read(0, SIZE) != wanted:
        raise ValueError("The flash doesn't hold what was written. Leave the dongle plugged in, and run this again")


def install(backup, software, country):
    loader, linux, files = [(software / name).read_bytes() for name in ["loader.bin", "linux.bin", "files.bin"]]
    version = int((software / "version").read_text())
    now = check(backup)

    checksum = zlib.crc32(linux)
    first, other = [(place(name)[0], len(linux), checksum, version, 0, 0) for name in ["linux-a", "linux-b"]]
    parts = {
        "files-a": files, "files-b": files, "linux-a": linux, "linux-b": linux, "loader": loader,
        "records": records.write_copies(first, other)}
    # The dongle keeps the rest of its settings itself
    start, end = place("settings")
    if "country" not in records.settings(now[start:end]):
        parts |= {"log": b"", "settings": records.write_settings({"country": country.encode()})}
    wanted = replaced(now, parts)

    start, end = place("loader")
    if now[start:end] != wanted[start:end]:
        try_loader(now, loader, linux)

    # From the moment that the loader is in, a cut ends in USB recovery, since the record of the copies comes last. The
    # one that can't be saved is a cut in the half second before that
    change(now, replaced(wanted, {"records": b""}), [(start, end), place("records"), (end, SIZE)])
    change(now, wanted, [place("records")])
    compare(wanted)


def place(name):
    start, size = flash.LAYOUT[name]

    return start, start + size


def replaced(now, parts):
    wanted = bytearray(now)
    for name, data in parts.items():
        start, end = place(name)
        if len(data) > end - start:
            raise ValueError(f"{name} holds {end - start} bytes, and this is {len(data)}")
        wanted[start:end] = data.ljust(end - start, b"\xff")

    return wanted


def try_loader(now, loader, linux):
    # Has Ottocast's own U-Boot start exactly this loader from memory, with a copy as large as a Linux in the flash.
    # That one and its record go where only Ottocast's update mode looks, so its software still starts after a cut
    chip = Path(shutil.which("xfel")).parent / "chips/v831.c"
    start, size = flash.SLOTS["recovery"]
    program = memory.assemble(memory.HERE / "trial.S", CLOCK_CHIP=START, WATCHDOG=WATCHDOG)
    copy = (program + linux).ljust(size, b"\xff")[:size]

    record = records.write_copies((start, size, zlib.crc32(copy), 0, 0, 0), (0, 0, 0, 0, 0, 0))
    wanted = replaced(now, {"records": record})
    wanted[start:start + size] = copy
    change(now, wanted, [(start, start + size), place("records")])

    for number in range(1, TIMES + 1):
        memory.set_up(chip)
        flash.xfel("write32", hex(START), "0")
        second_stage.start(loader, PLACE)
        memory.wait_until_recovery(False)
        memory.wait_until_recovery(True)

        ended, = struct.unpack("<I", memory.read(START, 4))
        if ended != start | FINE:
            raise ValueError(f"The loader failed at start {number}, with {ended:#x} in START, so it wasn't written")
        print(f"The loader started {number} of {TIMES} times")


def undo(backup):
    now = check(backup)
    wanted = bytearray(now)
    start, end = place("loader")
    if now[start:end] == backup[start:end]:
        # Only the trial was here. Ottocast's software keeps what it has saved since the backup
        parts = [(first, first + size) for first, size in [flash.SLOTS["backup"], flash.SLOTS["recovery"]]]
    else:
        # Without a record our loader goes to USB recovery, so Ottocast's own start comes last
        private, behind = place("private")
        parts = [place("records"), (end, private), (behind, SIZE), (start, end)]

    for first, last in parts:
        wanted[first:last] = backup[first:last]
    change(now, wanted, parts)
    compare(wanted)


if __name__ == "__main__":
    folder, *rest = sys.argv[1:]
    backup = flash.load_backup(Path(folder))

    print("Don't unplug the dongle before this says that it's done")
    if rest:
        software, country = rest
        install(backup, Path(software), country)
    else:
        undo(backup)
    print("Done. The dongle can be unplugged")
