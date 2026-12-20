import subprocess
import tempfile
import unittest

from pathlib import Path

from tools.first_access import build
from tools.recovery import helper

PAGE = Path("ota/www/cgi-bin/recovery")


def files(slot, folder):
    (folder / "slot").write_bytes(slot)
    subprocess.run(["unsquashfs", "-dest", folder / "files", "-no-progress", folder / "slot"], check=True)

    paths = [path for path in (folder / "files").rglob("*") if path.is_file()]
    return {path.relative_to(folder / "files"): (path.stat().st_mode, path.read_bytes()) for path in paths}


class HelperTest(unittest.TestCase):
    def test_only_adds_its_page_and_driver(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            for place in ["modules", PAGE.parent]:
                (folder / "customer" / place).mkdir(parents=True)
            (folder / "customer/modules/8821cs.ko").write_bytes(b"a driver")
            (folder / "customer/ota/www/cgi-bin/index.cgi").write_bytes(b"a page")
            (folder / "customer/ota/www/cgi-bin/index.cgi").chmod(0o755)
            subprocess.run(["mksquashfs", folder / "customer", folder / "packed", "-no-progress"], check=True)
            old = (folder / "packed").read_bytes()

            new = helper.add(old)

            for place in ["new", "old"]:
                (folder / place).mkdir()
            added = {
                Path("modules/recovery_mark.ko"): (0o100644, build.driver()),
                PAGE: (0o100755, (Path(helper.__file__).parent / "recovery").read_bytes()),
            }
            self.assertEqual(files(new, folder / "new"), files(old, folder / "old") | added)


if __name__ == "__main__":
    unittest.main()
