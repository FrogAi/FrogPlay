import os
import random
import subprocess
import sys
import tempfile
import unittest

from pathlib import Path


class BackupTest(unittest.TestCase):
    def test_both_copies_hold_the_whole_flash(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        flash = random.Random(1).randbytes(16 * 1024 * 1024)
        (folder / "flash").write_bytes(flash)

        # Nothing else is in reach, so a test can never read a real dongle
        subprocess.run([sys.executable, "-B", "-m", "tools.recovery.backup", folder / "backup"], check=True,
                       env={"FLASH": str(folder / "flash"), "PATH": str(Path(__file__).parent)})

        self.assertEqual([(folder / "backup" / name).read_bytes() for name in ["first.bin", "second.bin"]], [flash] * 2)


if __name__ == "__main__":
    unittest.main()
