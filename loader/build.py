# Builds the loader. With the arguments of a test it reads from memory in place of the flash, and finds the chip's parts
# at other addresses: "--cfg=stand_in", "-Clink-arg=--defsym=WATCHDOG=0x1c20ca0". python3 -B -m loader.build <file>
# writes what goes into the flash
import struct
import subprocess
import sys
import tempfile
import zlib

from pathlib import Path

# U-Boot's own, image_header_t in its include/image.h
HEADER = struct.Struct(">7I4B32s")
HERE = Path(__file__).parent
# Where Ottocast's U-Boot reads the loader to. Behind the header it reads, in loader.ld
PLACE = 0x4007F800
# All of the block it lies in. U-Boot reads the first 32 KB, and then as much as is left of the size in the header, so
# anything shorter than 32 KB would have it read almost without end (read from its code)
SIZE = 0x10000


def build(*arguments, source=HERE / "main.rs"):
    with tempfile.TemporaryDirectory() as folder:
        program = Path(folder) / "loader"
        subprocess.run([
            "rustc", "-Clink-arg=-T", f"-Clink-arg={HERE / 'loader.ld'}", "-Clinker=rust-lld", "-Copt-level=3",
            "-Cpanic=abort", "-Cstrip=symbols", "--edition=2024", "--target=armv7a-none-eabi", *arguments, "-o",
            program, source], check=True)
        subprocess.run(["arm-linux-gnueabihf-objcopy", "-O", "binary", program], check=True)

        return program.read_bytes()


def image(loader):
    loader = loader.ljust(SIZE - HEADER.size, b"\xff")

    # A Linux for ARM that isn't packed, and that U-Boot starts where it has read it to: IH_TYPE_KERNEL_NOLOAD in its
    # include/image.h. Its load address and its entry are 0 then, and they have to be. Ottocast's U-Boot takes them for
    # numbers of an Android image too, and moves as many bytes through the memory as the first one says
    fields = [0, len(loader), 0, 0, zlib.crc32(loader), 5, 2, 14, 0, b"loader"]
    checksum = zlib.crc32(HEADER.pack(0x27051956, 0, *fields))

    return HEADER.pack(0x27051956, checksum, *fields) + loader


if __name__ == "__main__":
    Path(sys.argv[1]).write_bytes(image(build()))
