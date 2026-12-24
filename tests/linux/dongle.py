# Starts our Linux on the dongle itself, from its memory, and reads the log it kept. Writes nothing to the flash.
# The dongle has to be in USB recovery and attached to WSL by usbipd-win with --auto-attach, and PATH needs the folder
# of xfel 1.4.0
import shutil
import time

from pathlib import Path
from types import SimpleNamespace

from tests.linux import emulator
from tools.recovery import memory

# Seconds the dongle gets to leave recovery, and to come back, which took 18 in ten starts of first_program.rs. A
# program that runs for long gets that on top
LIMIT = 90
# Allwinner's, in USB recovery
VENDOR = "1f3a"


def log(linux, source, arguments, files={}):
    return emulator.log(start(linux, source, arguments, files))


def start(linux, source, arguments, files={}, seconds=0, beside=None, there={}):
    # As the emulator's functions for a log take it. `beside` runs on the PC while the program does. The program's own
    # USB device looks like recovery, so that has to go first. `there` goes into memory by its address, and is read back
    chip = Path(shutil.which("xfel")).parent / "chips/v831.c"

    memory.set_up(chip)
    for address, data in there.items():
        memory.write(address, data)
    memory.start(linux.read_bytes(), emulator.programs(linux, source, files), arguments)
    wait_until_recovery(False)
    if beside:
        beside()
        wait_until_recovery(False, LIMIT + seconds)
    wait_until_recovery(True, LIMIT + seconds)

    memory.set_up(chip)
    return SimpleNamespace(
        kept=memory.read(memory.LOG, memory.LOG_SIZE),
        there={address: memory.read(address, len(data)) for address, data in there.items()})


def wait_until_recovery(wanted, limit=LIMIT):
    end = time.monotonic() + limit
    # Asking xfel instead could hang it, when the dongle leaves in the middle of its answer
    while any(file.read_text().strip() == VENDOR for file in Path("/sys/bus/usb/devices").glob("*/idVendor")) != wanted:
        if time.monotonic() > end:
            raise TimeoutError(f"Waited {limit} s for the dongle's USB recovery to be {wanted}")
        time.sleep(0.5)
