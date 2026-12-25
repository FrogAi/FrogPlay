# Makes the file that gets us into a dongle with Ottocast's software. From the project's folder:
#   python3 -B -m tools.first_access.build <new file>
import subprocess
import sys
import tempfile

from pathlib import Path

from tools.firmware import update_file

FOLDER = Path(__file__).parent


def driver(*options):
    with tempfile.TemporaryDirectory() as folder:
        output = Path(folder) / "recovery_mark.ko"
        # Ubuntu's compiler writes code for shared libraries by default, and Linux can't load that as a driver
        subprocess.run([
            "arm-linux-gnueabihf-gcc", "-O2", "-Wall", "-Werror", "-Wextra", "-c", "-fno-pic", *options, "-o", output,
            FOLDER / "recovery_mark.c"], check=True)

        return output.read_bytes()


def files():
    # Ottocast's updater only looks at the first file for its instructions
    texts = {name: (FOLDER / name).read_bytes() for name in ["sw-description", "first_access.sh"]}
    return texts | {"recovery_mark.ko": driver()}


if __name__ == "__main__":
    update_file.write(sys.argv[1], files())
