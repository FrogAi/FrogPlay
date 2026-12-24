# Plays the car at the other end of the dongle's USB port, for carplay on the dongle: keeps the iPhone's screen as a
# film, takes down how late its pictures come, and has a finger on the car's touchpad
import os
import plistlib
import select
import struct
import subprocess
import time
import tty

from pathlib import Path

PORT = Path("/dev/ttyACM0")
# Seconds until the port is there, which took about ten until now, and then until the dongle answers on it (chosen)
PORT_LIMIT = 60
ANSWER_LIMIT = 5

# What carplay/src/screen.rs hands on: how long the rest is, its kind, and when the picture is from, in parts of 2^32 of
# a second
HEADER = struct.Struct("<IB3xQ112x")
PICTURE = 0
SETTINGS = 1
BLOCK = 64 << 10
START = b"\0\0\0\1"

# What can be done, by its name. On the touchpad a finger moves from the middle to these places, from 0 to 255
# (chosen)
SWIPES = {"down": (128, 228), "left": (28, 128), "right": (228, 128), "up": (128, 28)}
BUTTONS = {"back": 2, "press": 1}
MIDDLE = (128, 128)
# In so many reports, with so many seconds between them, and then a pause (chosen)
STEPS = 8
STEP = 0.015
PAUSE = 0.7


class StandIn:
    def __init__(self, description, film, moves):
        # `moves` are names from above, and are done over and over
        self.controls = {control["name"]: control["uuid"] for control in description["hidDevices"]}
        self.film = film
        self.moves = moves

        self.came = bytearray()
        # When each picture came, and when it's from by the iPhone's clock, in seconds
        self.pictures = []

    @property
    def late(self):
        # Seconds, by which the slowest picture took longer than the quickest one. How long that one took only the
        # dongle's log can say, since this PC doesn't know the iPhone's clock
        took = [came - stamp for came, stamp in self.pictures]

        return max(took) - min(took)

    def run(self):
        # Until the dongle hangs up
        subprocess.run(["modprobe", "cdc_acm"], check=True)
        wait_for_port()
        port = os.open(PORT, os.O_RDWR | os.O_NOCTTY)
        try:
            tty.setraw(port)
            os.write(port, b"\0")
            while not select.select([port], [], [], ANSWER_LIMIT)[0]:
                os.write(port, b"\0")
            os.read(port, 1)

            self.play(port)
        except OSError:
            # What Linux says about a port that's gone
            pass
        finally:
            os.close(port)

    def play(self, port):
        reports = self.reports()
        due = time.monotonic()
        while True:
            readable, _, _ = select.select([port], [], [], max(0, due - time.monotonic()))
            if readable:
                data = os.read(port, BLOCK)
                if not data:
                    return
                self.take(data, time.monotonic())

            # Nothing moves before the first picture
            if due <= time.monotonic():
                due += STEP
                if self.pictures:
                    pause, command = next(reports)
                    os.write(port, command)
                    due += pause

    def reports(self):
        while True:
            for move in self.moves:
                if move in BUTTONS:
                    yield 0, self.command("Touchpad Button", bytes([BUTTONS[move]]))
                    yield PAUSE, self.command("Touchpad Button", bytes(1))
                    continue

                x, y = MIDDLE
                for step in range(STEPS + 1):
                    x, y = (start + (end - start) * step // STEPS for start, end in zip(MIDDLE, SWIPES[move]))
                    yield 0, self.command("SingleTouch Touchpad", struct.pack("<BHH", 1, x, y))
                yield PAUSE, self.command("SingleTouch Touchpad", struct.pack("<BHH", 0, x, y))

    def command(self, control, report):
        command = plistlib.dumps(
            {"hidReport": report, "type": "hidSendReport", "uuid": self.controls[control]}, fmt=plistlib.FMT_BINARY)

        return struct.pack("<I", len(command)) + command

    def take(self, data, now):
        self.came += data
        while len(self.came) >= HEADER.size:
            size, kind, stamp = HEADER.unpack_from(self.came)
            if len(self.came) < HEADER.size + size:
                break

            body = bytes(self.came[HEADER.size:HEADER.size + size])
            del self.came[:HEADER.size + size]
            if kind == SETTINGS:
                self.film.write(settings(body))
            elif kind == PICTURE:
                self.film.write(units(body))
                self.pictures.append((now, stamp / 2 ** 32))
            else:
                raise ValueError(f"The dongle sent something of kind {kind}")


def damage(film):
    # What ffmpeg finds wrong with the film. A picture that's missing it only mentions among all else, and hides
    said = subprocess.run(
        ["ffmpeg", "-v", "level+debug", "-i", film, "-f", "null", "-"], stderr=subprocess.PIPE, text=True).stderr

    return [line for line in said.splitlines() if "[error]" in line or "Frame num gap" in line]


def settings(body):
    # What an avcC box holds, with its name in front or alone (ISO/IEC 14496-15): six bytes, a set of the first kind
    # with its length, how many of the second there are, and that one the same way
    record = body.rpartition(b"avcC")[2]
    first = 8 + int.from_bytes(record[6:8])
    second = first + 3 + int.from_bytes(record[first + 1:first + 3])

    return START + record[8:first] + START + record[first + 3:second]


def units(body):
    # Each has its length in front, and a film has a mark there
    film = bytearray()
    while body:
        size = int.from_bytes(body[:4])
        film += START + body[4:4 + size]
        body = body[4 + size:]

    return bytes(film)


def wait_for_port():
    end = time.monotonic() + PORT_LIMIT
    while not PORT.exists():
        if time.monotonic() > end:
            raise TimeoutError(f"{PORT} wasn't there after {PORT_LIMIT} s")
        time.sleep(0.2)
    # Handing it on to WSL hangs it up once (tests/linux/usb_line.rs)
    time.sleep(1)
