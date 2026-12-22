import os
import subprocess
import tempfile
import unittest

from pathlib import Path

from dongle.recorder import build, customer
from tests.recovery import test_helper
from tools.recovery import flash, helper

# The line that starts the recorder (docs/recorder.md)
LINE = b"/mnt/customer/recorder/recorder /mnt/UDISK/recorder &"


class CustomerTest(unittest.TestCase):
    def test_a_start_script_without_the_line_that_mounts_the_storage_gives_no_slot(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            (folder / "app").mkdir()
            (folder / "app/lyLink.sh").write_text("#!/bin/sh\nmkdir -p /tmp/app\n")

            with self.assertRaises(ValueError):
                customer.install(folder)

    def test_adds_the_recorder_and_the_line_that_starts_it_after_the_storage_is_mounted(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            (folder / "customer/app").mkdir(parents=True)
            # With a line ended as on Windows and a byte that isn't UTF-8, which stay as they are
            (folder / "customer/app/lyLink.sh").write_bytes(b"#!/bin/sh\r\n\ncheck_udisk.sh\n# \xff\nrcpservice &\n\n")
            (folder / "customer/app/lyLink.sh").chmod(0o755)
            (folder / "customer/app/rcpservice").write_bytes(b"a program")
            subprocess.run(["mksquashfs", folder / "customer", folder / "packed", "-no-progress"], check=True)
            old = (folder / "packed").read_bytes()

            new = customer.add(old)

            for place in ["new", "old"]:
                (folder / place).mkdir()
            script = b"#!/bin/sh\r\n\ncheck_udisk.sh\n" + LINE + b"\n# \xff\nrcpservice &\n\n"
            changed = {
                Path("app/lyLink.sh"): (0o100755, script),
                Path("recorder/recorder"): (0o100755, build.recorder()),
            }
            self.assertEqual(test_helper.files(new, folder / "new"), test_helper.files(old, folder / "old") | changed)

    @unittest.skipUnless("DONGLE_FIRMWARE" in os.environ,
        "DONGLE_FIRMWARE has to name the folder with Ottocast's files")
    def test_ottocasts_slot_takes_the_recorder_beside_the_helper_and_runs_it_once_the_storage_is_mounted(self):
        with tempfile.TemporaryDirectory(dir="/var/tmp") as name:
            folder = Path(name)
            # As files, folders, links and device nodes
            subprocess.run(["cp", "--archive", Path(os.environ["DONGLE_FIRMWARE"], "customer"), folder], check=True)
            # As Ottocast packs it
            subprocess.run(["mksquashfs", folder / "customer", folder / "packed", "-all-root", "-b", "256K", "-comp",
                "xz", "-no-progress"], check=True, stdout=subprocess.DEVNULL)

            slot = customer.add(helper.add((folder / "packed").read_bytes(), b"a key"))

            (folder / "new").mkdir()
            script = (folder / "customer/app/lyLink.sh").read_bytes()
            self.assertEqual(script.count(b"\ncheck_udisk.sh\n"), 1)
            self.assertEqual(test_helper.files(slot, folder / "new")[Path("app/lyLink.sh")][1],
                script.replace(b"\ncheck_udisk.sh\n", b"\ncheck_udisk.sh\n" + LINE + b"\n"))
            self.assertLessEqual(len(slot), flash.SLOTS["customer"][1])


if __name__ == "__main__":
    unittest.main()
