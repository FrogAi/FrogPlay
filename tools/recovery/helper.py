import functools
import os
import subprocess
import tempfile

from pathlib import Path

from tools.first_access import build
from tools.launcher import build as launcher


def add(customer, key):
    return repack(customer, functools.partial(install, key=key))


def install(files, key):
    (files / "launcher").mkdir()
    (files / "launcher/key").write_bytes(key)
    (files / "modules/recovery_mark.ko").write_bytes(build.driver())

    # Ottocast's lyUpdate.sh serves everything in ota/www/cgi-bin
    programs = {
        "launcher/launch": launcher.launcher(),
        "ota/www/cgi-bin/launch": (launcher.CRATE / "page").read_bytes(),
        "ota/www/cgi-bin/recovery": (Path(__file__).parent / "recovery").read_bytes(),
    }
    for name, program in programs.items():
        (files / name).write_bytes(program)
        (files / name).chmod(0o755)


def repack(customer, change):
    # The slot, unpacked, changed by change(files), and packed again. Files that change take the slot's own build time,
    # which mksquashfs takes from SOURCE_DATE_EPOCH, so the same change packs to the same bytes and a write that's
    # already done isn't done again
    with tempfile.TemporaryDirectory() as folder:
        files, new, old = [Path(folder) / name for name in ["files", "new", "old"]]

        old.write_bytes(customer)
        subprocess.run(["unsquashfs", "-dest", files, "-no-progress", old], check=True)

        change(files)

        # As Ottocast packs it. The build time is the superblock's third 4 bytes (squashfs-tools' squashfs_fs.h)
        built = str(int.from_bytes(customer[8:12], "little"))
        subprocess.run(
            ["mksquashfs", files, new, "-all-root", "-b", "256K", "-comp", "xz", "-no-progress"], check=True,
            env=os.environ | {"SOURCE_DATE_EPOCH": built})

        return new.read_bytes()
