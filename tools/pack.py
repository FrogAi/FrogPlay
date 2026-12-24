# Packs what lies beside our Linux in the flash into one file, as Linux mounts it at /files. The same files always make
# the same one
import subprocess
import tempfile

from pathlib import Path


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


def software(linux, radio, carplay):
    # Of one copy. linux/build.sh and radio/build.sh put the drivers and the firmware beside what they build
    firmware = radio / "firmware"

    return {
        "carplay": carplay,
        **{f"firmware/{file.relative_to(firmware)}": file for file in firmware.rglob("*") if file.is_file()},
        "hostapd": radio / "hostapd",
        **{f"modules/{file.name}": file for file in (linux.parent / "modules").iterdir()},
    }
