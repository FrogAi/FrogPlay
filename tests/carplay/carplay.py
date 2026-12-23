# Starts carplay on the dongle, from its memory, for some seconds. It needs what tests/linux/dongle.py says. With the
# file that holds an iPhone's key it calls that one, and without it one may pair
import os
import re

from pathlib import Path

from tests.linux import dongle, emulator
from tools.launcher import build

CRATE = Path(__file__).parents[2] / "carplay"
PAIRED = re.compile(r"(?m)^paired ([0-9a-f]{50})$")


def run(seconds, key=None):
    # The log, and apart from it the key of an iPhone that paired, since whoever has that could pass for the iPhone
    linux = Path(os.environ["DONGLE_LINUX"])

    arguments = str(seconds)
    files = emulator.firmware(Path(os.environ["DONGLE_RADIO"])) | emulator.modules(linux)
    files["/carplay"] = build.for_dongle(CRATE, "carplay")
    if key:
        arguments += " /key"
        files["/key"] = key

    log = dongle.log(linux, "start_carplay.rs", arguments, files, seconds)
    paired = PAIRED.search(log)
    log = PAIRED.sub("paired", log)
    print(log)

    if paired:
        return log, bytes.fromhex(paired[1])
    return log, None
