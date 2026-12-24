# Starts carplay on the dongle, from its memory, for some seconds. It needs what tests/linux/dongle.py says, and a folder
# with the settings that carplay/src/main.rs names. With an iPhone's key among them it calls that one, and without it one
# may pair
import os
import re
import secrets
import uuid

from pathlib import Path

from tests.linux import dongle, emulator
from tools.launcher import build

CRATE = Path(__file__).parents[2] / "carplay"
# Of Bluetooth and Wi-Fi alike
ADDRESS = re.compile(r"(?i)\b(?:[0-9a-f]{2}:){5}[0-9a-f]{2}\b")
PAIRED = re.compile(r"(?m)paired ([0-9a-f]{50})$")


def new_settings(folder):
    (folder / "country").write_text("US")
    (folder / "id").write_text(str(uuid.uuid4()))
    (folder / "password").write_text(secrets.token_urlsafe(12))


def run(seconds, settings):
    # The log with its times and without anyone's address, and apart from it the key of an iPhone that paired, since
    # whoever has that could pass for the iPhone
    linux = Path(os.environ["DONGLE_LINUX"])
    radio = Path(os.environ["DONGLE_RADIO"])

    files = emulator.firmware(radio) | emulator.modules(linux)
    files |= {"/carplay": build.for_dongle(CRATE, "carplay"), "/hostapd": radio / "hostapd"}
    files |= {f"/settings/{file.name}": file for file in settings.iterdir()}

    log = emulator.log_with_times(dongle.start(linux, "start_carplay.rs", f"{seconds} /settings", files, seconds))
    paired = PAIRED.search(log)
    log = ADDRESS.sub("<address>", PAIRED.sub("paired", log))
    print(log)

    if paired:
        return log, bytes.fromhex(paired[1])
    return log, None
