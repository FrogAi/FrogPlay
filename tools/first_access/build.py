import sys

from pathlib import Path

from tools.firmware import update_file

NAMES = ["sw-description", "first_access.sh"]


def files():
    return {name: (Path(__file__).parent / name).read_bytes() for name in NAMES}


if __name__ == "__main__":
    update_file.write(sys.argv[1], files())
