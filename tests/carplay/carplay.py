# Starts carplay on the dongle, from its memory, for some seconds. It needs what tests/linux/dongle.py says, Zig 0.17.1
# on the PATH, the path of a Linux with tests/linux/swap.options in DONGLE_SWAP_LINUX, and a folder for what carplay
# keeps in its storage, a file for each. What isn't there yet carplay makes itself. With an iPhone's key among them it
# calls that one, and without it one may pair
import json
import os
import re
import subprocess

from pathlib import Path

from tests.linux import dongle, emulator
from tools import pack
from tools.launcher import build
from tools.recovery import flash, records

CRATE = Path(__file__).parents[2] / "carplay"
# Of Bluetooth and Wi-Fi alike
ADDRESS = re.compile(r"(?i)\b(?:[0-9a-f]{2}:){5}[0-9a-f]{2}\b")

# The storage takes the end of the dongle's 64 MB, and Linux gets what's in front of it
MEMORY = 0x40000000
_, SIZE = flash.LAYOUT["settings"]
STORAGE = MEMORY + (64 << 20) - SIZE


def drives(*options):
    # The program of its own tests, which has the drives of carplay/src/drive.rs
    said = subprocess.run(
        ["cargo", "test", "--bin", "carplay", "--locked", "--message-format=json", "--no-run", *options], check=True,
        cwd=CRATE, stdout=subprocess.PIPE, text=True).stdout
    [program] = [built["executable"] for built in map(json.loads, said.splitlines()) if built.get("executable")]

    return program


def prepared(seconds, kept, *more):
    # What tests/linux/start_carplay.rs needs, with its storage
    linux, page, radio = [Path(os.environ[name]) for name in ["DONGLE_SWAP_LINUX", "DONGLE_PAGE", "DONGLE_RADIO"]]

    arguments = " ".join([
        emulator.pretend_flash("pretend", STORAGE, SIZE), f"mem={STORAGE - MEMORY >> 10}K@{MEMORY:#x}", str(seconds),
        *more])
    # What an installed dongle has packed in its flash
    software = pack.software(linux, page, radio, build.for_dongle(CRATE, "carplay"))
    files = {f"/files/{name}": file for name, file in software.items()}

    return linux, files, arguments, records.write_settings(kept).ljust(SIZE, b"\xff")


def run(seconds, settings, car=None):
    # Gives the log with its times and without anyone's address. Whoever has an iPhone's key could pass for it, so what
    # an iPhone gave when it paired only goes into the folder `settings`. `car` plays the car beside it
    # (lexus_by_usb.py), whose description may be in that folder too
    kept = {"country": b"US"} | {file.name: file.read_bytes() for file in settings.iterdir() if file.name != "car"}
    more = []
    if car:
        more = ["car"]
    linux, files, arguments, storage = prepared(seconds, kept, *more)

    start = dongle.start(linux, "start_carplay.rs", arguments, files, seconds, car, {STORAGE: storage})
    for name, value in records.settings(start.there[STORAGE]).items():
        (settings / name).write_bytes(value)
    log = ADDRESS.sub("<address>", emulator.log_with_times(start))
    print(log)

    return log
