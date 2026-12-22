import subprocess
import sys
import tempfile

from pathlib import Path

# Never written, since nothing is known to bring a dongle back from damage to these with its case closed
PROTECTED = ["env", "uboot"]
# Where each slot starts and its size, from the dongle's /sys/class/mtd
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


def load_backup(folder):
    first, second = [(folder / f"{copy}.bin").read_bytes() for copy in ["first", "second"]]
    if first != second:
        raise ValueError("The backup's two copies differ")

    return first


def put_back(backup, name, copy):
    # A saved copy of a whole slot, as the undo writes it. A copy cut short would still be written and read back as
    # written, padded, so it's refused here
    size = SLOTS[name][1]
    if len(copy) != size:
        raise ValueError(f"{name} holds {size} bytes, and this copy has {len(copy)}: it has to be the whole slot")

    write_slot(backup, name, copy)


def read(start, size):
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "flash.bin"
        # xfel shows its progress there, so a program can print what it read
        subprocess.run(["xfel", "spinor", "read", hex(start), hex(size), path], check=True, stdout=sys.stderr)

        return path.read_bytes()


def write(start, data):
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "flash.bin"
        path.write_bytes(data)
        try:
            subprocess.run(["xfel", "spinor", "write", hex(start), path], check=True)
        except subprocess.CalledProcessError as error:
            raise ValueError(
                f"The write to {start:#x} stopped partway. Leave the dongle plugged in, and write it again") from error

    # xfel doesn't look at what the flash really holds
    if read(start, len(data)) != data:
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


if __name__ == "__main__":
    folder, name, file = sys.argv[1:]
    put_back(load_backup(Path(folder)), name, Path(file).read_bytes())
