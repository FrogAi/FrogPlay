import os
import subprocess
import tempfile
import unittest

from pathlib import Path

from tools.first_access import build
from tools.launcher import build as launcher
from tools.recovery import helper

PAGES = Path("ota/www/cgi-bin")
# A made-up slot's build time, in seconds since 1970
BUILT = 1600000000


def files(slot, folder):
    (folder / "slot").write_bytes(slot)
    subprocess.run(["unsquashfs", "-dest", folder / "files", "-no-progress", folder / "slot"], check=True)

    paths = [path for path in (folder / "files").rglob("*") if path.is_file()]
    return {path.relative_to(folder / "files"): (path.stat().st_mode, path.read_bytes()) for path in paths}


def slot(folder):
    # A made-up customer slot with a driver and a page, built at BUILT
    for place in ["modules", PAGES]:
        (folder / "customer" / place).mkdir(parents=True)
    (folder / "customer/modules/8821cs.ko").write_bytes(b"a driver")
    (folder / "customer/ota/www/cgi-bin/index.cgi").write_bytes(b"a page")
    (folder / "customer/ota/www/cgi-bin/index.cgi").chmod(0o755)
    for path in [*(folder / "customer").rglob("*"), folder / "customer"]:
        os.utime(path, (BUILT, BUILT))
    subprocess.run(
        ["mksquashfs", folder / "customer", folder / "packed", "-mkfs-time", str(BUILT), "-no-progress"], check=True)

    return (folder / "packed").read_bytes()


class HelperTest(unittest.TestCase):
    def test_keeps_the_slots_build_time_on_what_it_changes(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            new = helper.add(slot(folder), b"a key")

            (folder / "new").write_bytes(new)
            subprocess.run(["unsquashfs", "-dest", folder / "files", "-no-progress", folder / "new"], check=True)
            times = {path.lstat().st_mtime for path in [*(folder / "files").rglob("*"), folder / "files"]}
            self.assertEqual((int.from_bytes(new[8:12], "little"), times), (BUILT, {BUILT}))

    def test_only_adds_its_pages_driver_and_launcher(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            old = slot(folder)

            new = helper.add(old, b"a key")

            for place in ["new", "old"]:
                (folder / place).mkdir()
            added = {
                Path("launcher/key"): (0o100644, b"a key"),
                Path("launcher/launch"): (0o100755, launcher.launcher()),
                Path("modules/recovery_mark.ko"): (0o100644, build.driver()),
                PAGES / "launch": (0o100755, (launcher.CRATE / "page").read_bytes()),
                PAGES / "recovery": (0o100755, (Path(helper.__file__).parent / "recovery").read_bytes()),
            }
            self.assertEqual(files(new, folder / "new"), files(old, folder / "old") | added)


if __name__ == "__main__":
    unittest.main()
