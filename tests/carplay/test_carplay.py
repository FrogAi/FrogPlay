# Runs carplay's own tests, and looks at the program that goes on the dongle
import subprocess
import unittest

from pathlib import Path

from tests.carplay import carplay
from tools.launcher import build


class CarplayTest(unittest.TestCase):
    def test_its_own_tests_pass(self):
        subprocess.run(["cargo", "test", "--locked", "--quiet"], check=True, cwd=carplay.CRATE)

    def test_names_no_folder_of_this_pc(self):
        program = build.for_dongle(carplay.CRATE, "carplay").read_bytes()

        for folder in [carplay.CRATE, Path.home()]:
            self.assertNotIn(str(folder).encode(), program)


if __name__ == "__main__":
    unittest.main()
