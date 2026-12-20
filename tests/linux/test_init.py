import subprocess
import tempfile
import unittest

from pathlib import Path


class InitTest(unittest.TestCase):
    def test_own_tests_pass(self):
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder) / "init"
            subprocess.run(
                ["rustc", "--edition=2024", "--test", "-o", program, Path(__file__).parent / "init.rs"], check=True)

            subprocess.run([program], check=True)


if __name__ == "__main__":
    unittest.main()
