# Builds the dongle's Linux and the swap test's, then runs every test, one group after another, and stops at the first
# group that fails or skips a test. Runs in WSL from the project's folder:
# DONGLE_FIRMWARE=<Ottocast's files> python3 -B -m tests.check <build folder>
# Once every group passes, PASSED in the build folder holds the sha256 of each thing built for the dongle, so a write
# to the dongle can check it writes the exact build every test passed on
#
# What <Ottocast's files> has to hold, and how each is made from the folder tools/firmware/unpack.py makes, <unpacked>:
# customer: unsquashfs -d customer <unpacked>/update/customer
# factory: cp -r <unpacked>/factory .
# kernel.raw: tail -c +$((0x3be9 + 1)) <unpacked>/update/kernel | xz -dc --single-stream > kernel.raw
# qemu-arm-static: usr/bin/qemu-arm-static out of Ubuntu's qemu-user-static, apt-get download and dpkg -x
# root: unsquashfs -d root <unpacked>/factory/rootfs.fex
#
# What it needs, with the versions it has passed on: arm-linux-gnueabihf-gcc 13.3.0, bc 1.07.1, bison 3.8.2, cpio 2.15,
# curl 8.5.0, dtc 1.7.0, flex 2.6.4, gdb-multiarch 15.1, Python 3.12.3, QEMU 11.2.0, the Rust in rust-toolchain.toml,
# and squashfs-tools 4.6.1
import hashlib
import os
import shutil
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
QEMU = "11.2.0"

if __name__ == "__main__":
    for emulator in ["qemu-arm", "qemu-system-arm"]:
        version = subprocess.run([emulator, "--version"], check=True, stdout=subprocess.PIPE, text=True).stdout
        print(version.splitlines()[0], flush=True)
        if f"version {QEMU}\n" not in version:
            sys.exit(f"{emulator} has to be version {QEMU}")

    build = Path(sys.argv[1]).resolve()
    # Where the tests have cargo build the launcher and the recorder. An older build there could pass for this one
    cargo = build / "cargo"
    os.environ["CARGO_TARGET_DIR"] = str(cargo)
    if cargo.exists():
        shutil.rmtree(cargo)
    (build / PASSED).unlink(missing_ok=True)

    for variable, (name, options) in BUILDS.items():
        folder = build / name
        folder.mkdir(exist_ok=True, parents=True)
        subprocess.run(["linux/build.sh", folder, *options], check=True)
        os.environ[variable] = str(folder / "linux.bin")

    linux = Path(os.environ["DONGLE_LINUX"])
    size = linux.stat().st_size + HEADER
    slot = flash.SLOTS["boot"][1]
    print(f"Linux and its header are {size:,} bytes, and Ottocast's boot slot holds {slot:,}", flush=True)
    if size > slot:
        sys.exit("Linux doesn't fit the boot slot")

    # No test runs the fuzz programs, so this shows whether they still build. The made-up path has cargo leave out
    # LLVM's own part, which only a real run needs
    for folder in sorted(Path().glob("*/*/fuzz")):
        print(f"Checking {folder}", flush=True)
        subprocess.run(["cargo", "check", "--locked", "--quiet"], check=True, cwd=folder,
                       env=os.environ | {"CUSTOM_LIBFUZZER_PATH": "/none/libfuzzer.a"})

    for needs, pattern in GROUPS.items():
        names = [".".join(test.with_suffix("").parts) for test in sorted(Path("tests").rglob(pattern))]
        if not names and needs != "this PC alone":
            print(f"No tests need {needs} yet", flush=True)
            continue

        print(f"Tests that need {needs}:", flush=True)
        suite = unittest.defaultTestLoader.loadTestsFromNames(names)
        result = unittest.TextTestRunner(verbosity=2).run(suite)
        if not result.testsRun or not result.wasSuccessful() or result.skipped:
            sys.exit(f"Tests that need {needs} failed or didn't run")

    # The recovery mark's driver, which tools/first_access builds, isn't among them
    built = [linux, *(cargo / launcher.DONGLE / "release" / name for name in PROGRAMS)]
    (build / PASSED).write_text(
        "".join(f"{hashlib.sha256(file.read_bytes()).hexdigest()}  {file.name}\n" for file in built))
    print(f"Every test passed. The programs they passed on are in {build / PASSED}")
