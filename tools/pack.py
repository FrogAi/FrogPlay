# Packs what tests/check.py built into the files that go into the flash. What lies beside our Linux becomes one file, as
# Linux mounts it at /files, and the same files always make the same one. In WSL, from the project's folder:
#   python3 -B -m tools.pack <build folder> <version> <new folder>
# <version> is a whole number that goes up with each
import hashlib
import subprocess
import sys
import tempfile

from pathlib import Path

from loader import build as loader
from tools.launcher import build

# Where updates come from, and the key that they're signed with
PUBLISHER = Path(__file__).parents[1] / "carplay/publisher"


def pack(files):
    # By their paths in it
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        for name, file in files.items():
            place = folder / "files" / name
            place.parent.mkdir(exist_ok=True, parents=True)
            place.write_bytes(file.read_bytes())
            place.chmod(0o755)

        packed = folder / "packed"
        # In blocks of 128 KB, Linux's own choice, with room for Zstandard's best level (chosen: Linux unpacks all of
        # its levels at the same speed)
        subprocess.run([
            "mksquashfs", folder / "files", packed, "-all-root", "-all-time", "0", "-b", "128K", "-comp", "zstd",
            "-mkfs-time", "0", "-no-exports", "-no-progress", "-no-xattrs", "-processors", "4", "-quiet",
            "-Xcompression-level", "22"], check=True)

        return packed.read_bytes()


def software(linux, page, radio, carplay):
    # Of one copy. linux/build.sh and radio/build.sh put the drivers and the firmware beside what they build, and
    # page/build.sh its version beside its own
    firmware = radio / "firmware"

    return {
        "carplay": carplay,
        **{f"firmware/{file.relative_to(firmware)}": file for file in firmware.rglob("*") if file.is_file()},
        "hostapd": radio / "hostapd",
        **{f"modules/{file.name}": file for file in (linux.parent / "modules").iterdir()},
        **{f"page/{file.name}": file for file in page.iterdir() if file.name != "version"},
        "publisher": PUBLISHER,
        "wpa_supplicant": radio / "wpa_supplicant",
    }


if __name__ == "__main__":
    built, version, target = Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3])
    linux = built / "linux/linux.bin"
    carplay = built / "cargo" / build.DONGLE / "release/carplay"
    packed = {
        "files.bin": pack(software(linux, built / "page", built / "radio", carplay)),
        "linux.bin": linux.read_bytes(),
        "loader.bin": loader.image(loader.build()),
    }

    passed = (built / "passed.txt").read_text()
    for name, data in packed.items():
        if f"{hashlib.sha256(data).hexdigest()}  {name}" not in passed:
            sys.exit(f"{name} isn't the one that passed tests/check.py")

    target.mkdir()
    for name, data in packed.items():
        # The loader reads Linux in whole words
        (target / name).write_bytes(data + bytes(-len(data) % 4))
    (target / "version").write_text(version)
