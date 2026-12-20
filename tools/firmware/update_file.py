import hashlib

from pathlib import Path

# The cpio "crc" format, from the Linux kernel's Documentation/driver-api/early-userspace/buffer-format.rst
ENTRY_MAGIC = b"070702"
FIELD_COUNT = 13
HEADER_SIZE = len(ENTRY_MAGIC) + 8 * FIELD_COUNT
LAST_ENTRY = "TRAILER!!!"
REGULAR_FILE = 0o100644


def aligned(size):
    return size + -size % 4


def checksum(data):
    return sum(data) & 0xFFFFFFFF


def entry(inode, name, data):
    fields = [
        inode, REGULAR_FILE, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(name) + 1, checksum(data)]
    header = ENTRY_MAGIC + b"".join(b"%08X" % field for field in fields) + name.encode() + b"\0"

    return header.ljust(aligned(len(header)), b"\0") + data.ljust(aligned(len(data)), b"\0")


def read(path):
    header, body = Path(path).read_bytes().split(b"\n", 1)
    if hashlib.md5(body).hexdigest() != header.decode().split()[0]:
        raise ValueError(f"{path} doesn't match its own checksum")

    files = {}
    position = 0
    while True:
        name_start = position + HEADER_SIZE
        fields = [
            int(body[start:start + 8], 16) for start in range(position + len(ENTRY_MAGIC), name_start, 8)]
        data_size, name_size, data_checksum = fields[6], fields[11], fields[12]

        name = body[name_start:name_start + name_size - 1].decode()
        if name == LAST_ENTRY:
            return files

        data_start = aligned(name_start + name_size)
        data = body[data_start:data_start + data_size]
        if checksum(data) != data_checksum:
            raise ValueError(f"{name} in {path} doesn't match its own checksum")

        files[name] = data
        position = aligned(data_start + data_size)


def write(path, files):
    entries = [entry(inode, name, data) for inode, (name, data) in enumerate(files.items(), 1)]
    body = b"".join(entries) + entry(0, LAST_ENTRY, b"")

    Path(path).write_bytes(f"{hashlib.md5(body).hexdigest()}  update.swu\n".encode() + body)
