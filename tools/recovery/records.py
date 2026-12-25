# What our software keeps in the flash: the record of both copies, the log of starts and the settings, in the forms that
# carplay/src/copies.rs, log.rs and storage.rs have
import struct
import zlib

BLOCK = 0x10000

CHECKSUM = struct.Struct("<I")
# What comes before the settings' data: a name, a number that goes up with each, and how many bytes follow
HEAD = struct.Struct("<8sII")
# What a block of the log begins with: its number, which goes up, and its first start's
LOG_HEAD = struct.Struct("<II")


def blocks(part):
    return [part[start:start + BLOCK] for start in range(0, len(part), BLOCK)]


def copies(part):
    # The newest record's two copies, the one that goes first in front, each with where its Linux lies, that one's size
    # and checksum, its version, how many starts in a row failed, and whether CarPlay ever ran on it
    good = [record[:-1] for record in struct.iter_unpack("<16I", part) if record == signed(record[:-1])]
    _, *record = max(good)

    return [(*record[place:place + 3], *record[place + 6:place + 9]) for place in [0, 3]]


def log(part):
    used = {}
    for block in blocks(part):
        head = block[:LOG_HEAD.size]
        if block.startswith(CHECKSUM.pack(zlib.crc32(head)), LOG_HEAD.size):
            number, _ = LOG_HEAD.unpack(head)
            used[number] = block[LOG_HEAD.size + CHECKSUM.size:].replace(b"\xff", b"")

    return b"".join(used[number] for number in sorted(used)).decode(errors="replace")


def settings(part):
    newest = {}
    for block in blocks(part):
        place = 0
        while place + HEAD.size <= BLOCK:
            name, number, size = HEAD.unpack_from(block, place)
            end = place + HEAD.size + size
            if block[end:end + CHECKSUM.size] != CHECKSUM.pack(zlib.crc32(block[place:end])):
                break

            if number > newest.get(name, (0,))[0]:
                newest[name] = number, block[place + HEAD.size:end]
            place = end + CHECKSUM.size

    # One without a value was forgotten
    return {name.rstrip(b"\0").decode(): value for name, (_, value) in newest.items() if value}


def signed(record):
    return (*record, zlib.crc32(struct.pack("<15I", *record)))


def write_copies(first, other):
    # The first record, in the form that copies() gives them back
    versions = first[3:] + other[3:]

    return struct.pack("<16I", *signed((1, *first[:3], *other[:3], *versions, max(first[3], other[3]), 0)))


def write_settings(values):
    data = b""
    for number, (name, value) in enumerate(sorted(values.items()), 1):
        record = HEAD.pack(name.encode(), number, len(value)) + value
        data += record + CHECKSUM.pack(zlib.crc32(record))

    return data
