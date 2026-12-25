# Starts our Linux on the dongle itself, from its memory, and reads the log it kept. Writes nothing to the flash.
# The dongle has to be in USB recovery and attached to WSL by usbipd-win with --auto-attach, and PATH needs the folder
# of xfel 1.4.0
import shutil
import time

from pathlib import Path
from types import SimpleNamespace

from tests.linux import emulator
from tools.recovery import memory


def log(linux, source, arguments, files={}):
    return emulator.log(start(linux, source, arguments, files))


def start(linux, source, arguments, files={}, seconds=0, beside=None, there={}):
    # As the emulator's functions for a log take it. `beside` runs on the PC while the program does. `there` goes into
    # memory by its address, and is read back
    chip = Path(shutil.which("xfel")).parent / "chips/v831.c"

    memory.set_up(chip)
    for address, data in there.items():
        memory.write(address, data)
    memory.start(linux.read_bytes(), emulator.programs(linux, source, files), arguments)
    memory.wait_until_recovery(False)
    # A program that runs for long gets that on top
    limit = memory.LIMIT + seconds
    if beside:
        beside()
    memory.wait_until_recovery(True, limit)

    memory.set_up(chip)
    return SimpleNamespace(
        kept=memory.read(memory.LOG, memory.LOG_SIZE),
        there={address: memory.read(address, len(data)) for address, data in there.items()})


def wait_for(happened, limit):
    end = time.monotonic() + limit
    while not (result := happened()):
        if time.monotonic() > end:
            raise TimeoutError(f"Waited {limit} s for the dongle")
        time.sleep(0.01)

    return result
