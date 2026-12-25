# Reads and writes the flash of a dongle in USB recovery. By itself it writes the saved copy of one of Ottocast's slots.
# In WSL as root, from the project's folder, with the folder of xfel 1.4.0 on the PATH:
#   python3 -B -m tools.recovery.flash <backup> <slot> <copy>
import subprocess
import sys
import tempfile

from pathlib import Path

AGAIN = "Leave the dongle plugged in, and try again"

# Seconds one run of xfel gets. Reading all 16 MB took 92, timed. Writing them would take about 146, worked out from the
# flash chip's typical times, 0.15 s for each 64 KB erase and 0.4 ms for each 256-byte page, and the USB link's 202.6
# KB/s. This is about four times that
LIMIT = 600

# Where each part of our software goes, from docs/design.md, by the names that Linux gives them. `uboot`, `env` and
# `private` stay Ottocast's
LAYOUT = {
    "uboot": (0x000000, 0x060000),
    "env": (0x060000, 0x040000),
    "loader": (0x0A0000, 0x010000),
    "linux-a": (0x0B0000, 0x260000),
    "linux-b": (0x310000, 0x260000),
    "files-a": (0x570000, 0x400000),
    "files-b": (0x970000, 0x400000),
    "records": (0xD70000, 0x020000),
    "private": (0xE60000, 0x010000),
    "log": (0xE70000, 0x080000),
    "settings": (0xEF0000, 0x020000),
}
# Never written, since nothing is known to bring a dongle back from damage to these with its case closed
PROTECTED = ["env", "uboot"]
# Where each slot of Ottocast's starts and its size, from the dongle's /sys/class/mtd
SLOTS = {
    "uboot": (0x000000, 0x060000),
    "env": (0x060000, 0x040000),
    "boot": (0x0A0000, 0x1E0000),
    "recovery": (0x280000, 0x1E0000),
    "rootfs": (0x460000, 0x280000),
    "customer": (0x6E0000, 0x600000),
    "backup": (0xCE0000, 0x180000),
    "private": (0xE60000, 0x010000),
    "UDISK": (0xE70000, 0x190000),
}


def chip():
    # By xfel's own list
    said = subprocess.run(
        ["xfel", "spinor"], check=True, start_new_session=True, stdout=subprocess.PIPE, text=True).stdout

    return said.split("'")[1]


def load_backup(folder):
    first, second = [(folder / f"{copy}.bin").read_bytes() for copy in ["first", "second"]]
    if first != second:
        raise ValueError("The backup's two copies differ")
    start, size = SLOTS["UDISK"]
    if len(first) != start + size:
        raise ValueError(f"The backup has {len(first)} bytes, and the whole flash {start + size}")

    return first


def put_back(backup, name, copy):
    # A saved copy of a whole slot, as the undo writes it. A copy cut short would still be written and read back as
    # written, padded, so it's refused here
    size = SLOTS[name][1]
    if len(copy) != size:
        raise ValueError(f"{name} holds {size} bytes, and this copy has {len(copy)}: it has to be the whole slot")

    write_slot(backup, name, copy)


def read(start, size):
    return xfel_read(start, size, "spinor")


def write(start, data):
    if start < SLOTS["env"][0]:
        raise ValueError("The startup stages are never written")

    advice = (f"The write to {start:#x} didn't finish or couldn't be checked. Leave the dongle plugged in, and write "
              "it again")

    xfel_write(start, data, "spinor", advice=advice)

    # xfel doesn't look at what the flash really holds
    if xfel_read(start, len(data), "spinor", advice=advice) != data:
        raise ValueError(f"{start:#x} doesn't hold what was written. Leave the dongle plugged in, and write it again")


def write_slot(backup, name, data):
    size = SLOTS[name][1]
    if name in PROTECTED:
        raise ValueError(f"{name} is never written")
    if len(data) > size:
        raise ValueError(f"{name} holds {size} bytes, and this is {len(data)}")

    # Holds each dongle's own identity
    start, length = SLOTS["private"]
    if read(start, length) != backup[start:start + length]:
        raise ValueError("The backup is from another dongle")

    write(SLOTS[name][0], data.ljust(size, b"\xff"))


def xfel(*arguments, advice=AGAIN):
    # What it prints goes to the error stream, so a program can print what it read. In a session of its own, Ctrl+C and
    # `timeout` don't reach it: cut off in the middle of a read, it leaves USB recovery stuck until someone unplugs the
    # dongle
    process = subprocess.Popen(["xfel", *arguments], start_new_session=True, stdout=sys.stderr)
    try:
        process.wait(LIMIT)
    except KeyboardInterrupt:
        # Another one beside it would do the same
        print("Waiting for xfel to finish, which takes up to two minutes", file=sys.stderr)
        process.wait()
        raise
    except subprocess.TimeoutExpired as error:
        # Killing it would hang on the same stuck USB call
        raise ValueError(
            f"xfel is still running after {LIMIT} s. Leave the dongle plugged in, and don't start another") from error

    if process.returncode != 0:
        raise ValueError(f"xfel failed, and its message above says why. {advice}")


def xfel_read(start, size, *kind, advice=AGAIN):
    with tempfile.NamedTemporaryFile() as file:
        xfel(*kind, "read", hex(start), hex(size), file.name, advice=advice)
        data = file.read()

    # xfel ends without an error when it couldn't read the flash or save all of it
    if len(data) != size:
        raise ValueError(f"Only {len(data)} of {size} bytes were saved. xfel's message above says why, and if there's "
                         f"none, the PC's disk is full. {advice}")

    return data


def xfel_write(start, data, *kind, **options):
    with tempfile.NamedTemporaryFile() as file:
        Path(file.name).write_bytes(data)
        xfel(*kind, "write", hex(start), file.name, **options)


if __name__ == "__main__":
    folder, name, file = sys.argv[1:]
    put_back(load_backup(Path(folder)), name, Path(file).read_bytes())
