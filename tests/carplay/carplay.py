# Starts carplay on the dongle, from its memory, for some seconds. It needs what tests/linux/dongle.py says, Zig 0.17.1
# on the PATH, and a folder with the settings that carplay/src/main.rs names. With an iPhone's key among them it calls
# that one, and without it one may pair. Where the PC plays the car it needs the path of a Linux with
# tests/linux/swap.options too, in DONGLE_SWAP_LINUX
import json
import os
import re
import secrets
import subprocess
import uuid

from pathlib import Path

from tests.linux import dongle, emulator
from tools.launcher import build

CRATE = Path(__file__).parents[2] / "carplay"
# Of Bluetooth and Wi-Fi alike
ADDRESS = re.compile(r"(?i)\b(?:[0-9a-f]{2}:){5}[0-9a-f]{2}\b")
PAIRED = re.compile(r"(?m)paired( for CarPlay)? ([0-9a-f]{50,})$")


def complete_settings(folder):
    settings = {
        "country": b"US", "id": str(uuid.uuid4()).encode(), "key": secrets.token_bytes(32),
        "password": secrets.token_urlsafe(12).encode()}

    folder.mkdir(0o700, exist_ok=True)
    for name, value in settings.items():
        if not (folder / name).exists():
            (folder / name).write_bytes(value)


def drives(*options):
    # The program of its own tests, which has the drives of carplay/src/drive.rs
    said = subprocess.run(
        ["cargo", "test", "--locked", "--message-format=json", "--no-run", *options], check=True, cwd=CRATE,
        stdout=subprocess.PIPE, text=True).stdout
    [program] = [built["executable"] for built in map(json.loads, said.splitlines()) if built.get("executable")]

    return program


def run(seconds, settings, car=None):
    # The log with its times and without anyone's address, and apart from it the settings that an iPhone gave when it
    # paired, since whoever has its key could pass for the iPhone. `car` plays the car beside it (lexus_by_usb.py)
    arguments = f"{seconds} /settings"
    beside = None
    linux = Path(os.environ["DONGLE_LINUX"])
    radio = Path(os.environ["DONGLE_RADIO"])
    if car:
        arguments += " car"
        beside = car
        linux = Path(os.environ["DONGLE_SWAP_LINUX"])

    files = emulator.firmware(radio) | emulator.modules(linux)
    files |= {"/carplay": build.for_dongle(CRATE, "carplay"), "/hostapd": radio / "hostapd"}
    files |= {f"/settings/{file.name}": file for file in settings.iterdir()}

    log = emulator.log_with_times(dongle.start(linux, "start_carplay.rs", arguments, files, seconds, beside))
    paired = {}
    for for_carplay, value in PAIRED.findall(log):
        if for_carplay:
            paired["carplay"] = bytes.fromhex(value)
        else:
            paired["iphone"] = bytes.fromhex(value)
    log = ADDRESS.sub("<address>", PAIRED.sub(r"paired\1", log))
    print(log)

    return log, paired
