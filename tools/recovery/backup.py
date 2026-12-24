# Saves the whole flash of a dongle in USB recovery twice, and compares the two. In WSL as root, from the project's
# folder, with the folder of xfel 1.4.0 on the PATH:
#   python3 -B -m tools.recovery.backup <new folder>
import sys

from pathlib import Path

from tools.recovery import flash

if __name__ == "__main__":
    folder = Path(sys.argv[1])
    start, size = flash.SLOTS["UDISK"]

    folder.mkdir()
    for copy in ["first", "second"]:
        (folder / f"{copy}.bin").write_bytes(flash.read(0, start + size))
    flash.load_backup(folder)
    print("Both copies are whole and the same")
