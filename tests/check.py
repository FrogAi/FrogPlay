# Builds the dongle's Linux and the swap test's, then runs every test, one group after another, and stops at the first
# group that fails or skips a test. Runs in WSL from the project's folder:
# DONGLE_FIRMWARE=<Ottocast's files> python3 -B -m tests.check <build folder>
# Once every group passes, PASSED in the build folder holds the sha256 of each program built for the dongle, so a write
# to the dongle can check it writes the exact build every test passed on
import hashlib
import os
import subprocess
import sys
import unittest

from pathlib import Path

from tools.launcher import build as launcher
from tools.recovery import flash

# U-Boot's image header, which goes in the boot slot ahead of Linux: its image_header_t, in include/image.h
HEADER = 64

# The variable a test reads each build's linux.bin from, and the build's folder and extra options
BUILDS = {
    "DONGLE_LINUX": ("linux", []),
    "DONGLE_SWAP_LINUX": ("swap", ["tests/linux/swap.config"]),
}
# What a test file's name starts with, by what the test needs
GROUPS = {
    "this PC alone": "test_*.py",
    "the dongle": "dongle_*.py",
    "the iPhone": "iphone_*.py",
}
PASSED = "passed.txt"
# The programs the tests build for the dongle
PROGRAMS = ["launch", "recorder"]

build = Path(sys.argv[1]).resolve()
(build / PASSED).unlink(missing_ok=True)
for variable, (name, options) in BUILDS.items():
    folder = build / name
    folder.mkdir(exist_ok=True, parents=True)
    subprocess.run(["linux/build.sh", folder, *options], check=True)
    os.environ[variable] = str(folder / "linux.bin")
# Where the tests have cargo build the launcher and the recorder
os.environ["CARGO_TARGET_DIR"] = str(build / "cargo")

size = Path(os.environ["DONGLE_LINUX"]).stat().st_size + HEADER
slot = flash.SLOTS["boot"][1]
print(f"Linux and its header are {size:,} bytes, and Ottocast's boot slot holds {slot:,}", flush=True)
if size > slot:
    sys.exit("Linux doesn't fit the boot slot")

for needs, pattern in GROUPS.items():
    names = [".".join(test.with_suffix("").parts) for test in sorted(Path("tests").rglob(pattern))]
    if not names:
        print(f"No tests need {needs} yet", flush=True)
        continue

    print(f"Tests that need {needs}:", flush=True)
    suite = unittest.defaultTestLoader.loadTestsFromNames(names)
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    if not result.wasSuccessful() or result.skipped:
        sys.exit(f"Tests that need {needs} failed or didn't run")

programs = build / "cargo" / launcher.DONGLE / "release"
(build / PASSED).write_text(
    "".join(f"{hashlib.sha256((programs / name).read_bytes()).hexdigest()}  {name}\n" for name in PROGRAMS))
