# The whole check, before anything of ours goes on the dongle. It builds everything and runs every test of the project,
# from the project's folder, in WSL as root:
#   DONGLE_FIRMWARE=<Ottocast's files> LEXUS_RECORDING=<the car's starts> python3 -B -m tests.check <build folder>
# Behind that go the groups to run, such as "test" when the dongle isn't there, or "none" to only build. Without any it
# runs them all
#
# The dongle's and the iPhone's tests also need DONGLE_SETTINGS, as tests/linux/dongle_swap.py says, and the iPhone's
# need more, which tests/carplay/iphone_joins.py and iphone_picture.py say
#
# DONGLE_FIRMWARE holds these, made in that folder. <unpacked> is the folder that tools/firmware/unpack.py makes:
#   customer          unsquashfs -d customer <unpacked>/update/customer
#   factory           cp -r <unpacked>/factory .
#   kernel.raw        tail -c +$((0x3be9 + 1)) <unpacked>/update/kernel | xz -dc --single-stream > kernel.raw
#   qemu-arm-static   usr/bin/qemu-arm-static out of Ubuntu's qemu-user-static, with apt-get download and dpkg -x
#   root              unsquashfs -d root <unpacked>/factory/rootfs.fex
#
# LEXUS_RECORDING holds start-1.txt to start-3.txt, the logs of Ottocast's software plugged into the Lexus, and
# info.plist, the car's answer to /info
#
# To build, it needs arm-linux-gnueabihf-gcc 13.3.0 with its binutils 2.42, bc 1.07.1, bison 3.8.2, cmake 3.28.3, curl
# 8.5.0, flex 2.6.4, kmod 31, patch 2.7.6, Python 3.12.3, Rust 1.100.1 by rust-toolchain.toml, squashfs-tools 4.6.1, and
# Zig 0.17.1. The tests also need dtc 1.7.0, ffmpeg 6.1.1, gdb-multiarch 15.1, iproute2 6.1.0, mkimage 2025.10, OpenSSL
# 3.0.13, Python's cryptography 41.0.7, and QEMU 11.2.0
import hashlib
import os
import shutil
import subprocess
import sys
import unittest

from pathlib import Path

from loader import build as loader
from tools import build, pack
from tools.recovery import flash

# What the tests that begin with each word need, in the order they run
GROUPS = {
    "test": "this PC alone",
    "dongle": "the dongle",
    "iphone": "the iPhone",
}
QEMU = "11.2.0"
ZIG = "0.17.1"


def build_linux(folder, first_program, *options):
    folder.mkdir(exist_ok=True, parents=True)
    subprocess.run(["linux/build.sh", folder, first_program, *options], check=True)

    return folder / "linux.bin"


def check(folder, groups):
    versions = [("zig version", ZIG)]
    if groups:
        versions += [("qemu-arm --version", QEMU), ("qemu-system-arm --version", QEMU)]

    for command, wanted in versions:
        version = subprocess.run(
            command.split(), check=True, stdout=subprocess.PIPE, text=True).stdout.splitlines()[0]
        print(f"{command}: {version}")
        if wanted not in version.split():
            sys.exit(f"{command} has to say {wanted}")

    # An older program in them could pass for this one
    cargo = folder / "cargo"
    passed = folder / "passed.txt"
    if cargo.exists():
        shutil.rmtree(cargo)
    passed.unlink(missing_ok=True)

    os.environ["CARGO_TARGET_DIR"] = str(cargo)
    first_program = build.for_dongle(Path("carplay").resolve(), "init")
    linux = build_linux(folder / "linux", first_program)
    swap_linux = build_linux(folder / "swap", first_program, "tests/linux/swap.options")
    for script in ["page/build.sh", "radio/build.sh"]:
        subprocess.run([script, folder], check=True)

    page = folder / "page"
    radio = folder / "radio"
    packed = pack.pack(pack.software(linux, page, radio, build.for_dongle(Path("carplay").resolve(), "carplay")))
    for part, size in [("files-a", len(packed)), ("linux-a", linux.stat().st_size)]:
        _, room = flash.LAYOUT[part]
        print(f"{part} is {size:,} bytes, and its place in the flash holds {room:,}")
        if size > room:
            sys.exit(f"{part} doesn't fit its place in the flash")

    os.environ |= {
        "DONGLE_LINUX": str(linux),
        "DONGLE_PAGE": str(page),
        "DONGLE_RADIO": str(radio),
        "DONGLE_SWAP_LINUX": str(swap_linux),
    }

    # The made-up path keeps LLVM's own part of them from being built
    for fuzz in sorted(Path().glob("*/fuzz")):
        print(f"Checking {fuzz}")
        subprocess.run(["cargo", "check", "--locked"], check=True, cwd=fuzz,
                       env=os.environ | {"CUSTOM_LIBFUZZER_PATH": "/not/built"})

    for word in groups:
        run_group(word, GROUPS[word])

    # tools/pack.py takes nothing else
    done = {
        "files.bin": packed,
        "linux.bin": linux.read_bytes(),
        "loader.bin": loader.image(loader.build()),
    }
    passed.write_text("".join(f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name, data in done.items()))
    if groups:
        print(f"Every {' and '.join(groups)} test passed. The programs they passed on are in {passed}")
    else:
        print(f"No test has run. {passed} names the programs that were built")


def run_group(word, needed):
    names = [".".join(file.with_suffix("").parts) for file in sorted(Path("tests").rglob(f"{word}_*.py"))]
    # This PC's always has some
    if not names and word != "test":
        print(f"No tests need {needed} yet")
        return

    print(f"Tests that need {needed}:")
    result = unittest.TextTestRunner(verbosity=2).run(unittest.defaultTestLoader.loadTestsFromNames(names))
    if result.skipped or result.testsRun == 0 or not result.wasSuccessful():
        sys.exit(f"Tests that need {needed} failed or didn't run")


if __name__ == "__main__":
    # Otherwise these lines come behind the tests' and the tools' in a file
    sys.stdout.reconfigure(line_buffering=True)
    folder, *words = sys.argv[1:]
    if words == ["none"]:
        groups = []
    elif words:
        groups = words
    else:
        groups = GROUPS
    check(Path(folder).resolve(), groups)
