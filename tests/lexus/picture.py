# The picture: from its packets to a film, and to a window when that's asked for

import asyncio
import contextlib
import hashlib
import struct
import subprocess

from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

from tests.lexus import clock

# How long the body is, the kind, flags, the time as seconds and their fraction, and the size. From catplay, which sends
# it to real cars
HEADER = struct.Struct("<IBxBxQff104x")
START = b"\0\0\0\1"

# What catplay calls the kinds of packets, and the flag of settings for a scrambled picture
ALIVE = 2
ALIVE_WITH_BODY = 5
ENCRYPTED = 4
FRAME = 0
SETTINGS = 1

WHOLE = 5  # The kind of H.264 unit that a picture without older ones is made of


class Film:
    def __init__(self, decryptor, clock, outputs, info, report):
        self.alive = 0
        self.frames = 0
        self.has_settings = False

        self.buffer = bytearray()

        self.clock = clock
        self.decryptor = decryptor
        self.outputs = outputs
        self.report = report

        self.late = None  # The most that a picture came behind its time, in seconds
        if info.get("keepAliveSendStatsAsBody"):
            self.signs = ALIVE_WITH_BODY
        else:
            self.signs = ALIVE

    # What a car with this version of Apple's software does after any of these isn't known: the logs have none
    def end(self):
        if self.buffer:
            self.report(f"The picture's last packet was cut off after {len(self.buffer)} bytes")
        elif not self.frames:
            self.report("The phone opened the picture and showed nothing")

    async def keep(self, reader):
        while piece := await reader.read(2**16):
            self.buffer += piece

            while len(self.buffer) >= HEADER.size:
                length, *header = HEADER.unpack_from(self.buffer)
                if len(self.buffer) < HEADER.size + length:
                    break

                self.show(*header, bytes(self.buffer[HEADER.size:HEADER.size + length]))
                del self.buffer[:HEADER.size + length]

    def show(self, kind, flags, shown_at, width, height, body):
        if kind in (ALIVE, ALIVE_WITH_BODY):
            self.alive += 1
            if kind != self.signs:
                self.report(f"The picture's sign of life is of kind {kind}, and /info asks for {self.signs}")
            return

        if kind == SETTINGS:
            if self.has_settings:
                self.report("The picture's settings came a second time, which some cars ignore")
            if not flags & ENCRYPTED or min(width, height) <= 0:
                self.report(f"The picture's settings have flags {flags:#x} and a size of {width} x {height}")

            self.has_settings = True
            units = split_settings(body)
        elif kind == FRAME:
            units = split_units(self.decryptor.update(body))
            self.frames += 1

            if not self.has_settings:
                self.report("A picture came before its settings")
            if self.frames == 1 and WHOLE not in [unit[0] & 0x1F for unit in units]:
                self.report("The first picture isn't a whole one")
            if self.clock.ahead is not None:
                late = clock.now() + self.clock.ahead - shown_at / 2**32
                self.late = max(late, self.late or late)
        else:
            raise ValueError(f"No packet of the picture is of kind {kind}")

        for output in self.outputs:
            output.write(b"".join(START + unit for unit in units))


def cipher(key, connection):
    # catplay and UxPlay both derive it so, from the connection's ID as an unsigned number
    connection %= 2**64
    stream_key, start = (hashlib.sha512(f"AirPlayStream{kind}{connection}".encode() + key).digest()[:16]
                         for kind in ("Key", "IV"))

    return Cipher(algorithms.AES(stream_key), modes.CTR(start)).decryptor()


# The first one loads OpenSSL, which takes up to 0.6 s on a busy PC. A car has that ready
cipher(b"", 0)


@contextlib.asynccontextmanager
async def open_window():
    # Without the shortest look ahead it starts 3 s late. At 60 pictures a second, the car's most, it never falls behind
    window = await asyncio.create_subprocess_exec(
        "ffplay", "-analyzeduration", "1", "-autoexit", "-f", "h264", "-flags", "low_delay", "-framerate", "60",
        "-loglevel", "error", "-", stdin=subprocess.PIPE)
    try:
        yield window.stdin
    finally:
        await window.communicate()


def split_settings(body):
    # An avcC box, as MP4 files have it: 5 bytes, then the counted SPS and PPS, each behind a length of 2 bytes
    at = 5
    units = []

    for _ in range(2):
        count = body[at] & 0x1F
        at += 1

        for _ in range(count):
            length = int.from_bytes(body[at:at + 2])
            units.append(body[at + 2:at + 2 + length])
            at += 2 + length

    return units


def split_units(body):
    units = []

    while body:
        length = int.from_bytes(body[:4])
        if not 0 < length <= len(body) - 4:
            raise ValueError("The picture can't be read: its key or the lengths in it are wrong")

        units.append(body[4:4 + length])
        body = body[4 + length:]

    return units
