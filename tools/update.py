# Makes the file that a dongle updates itself with, out of what tools/pack.py made. In WSL, from the project's folder:
#   python3 -B -m tools.update <software> <private key> <new file>
# The private key is made once and stays out of the project. Its other half goes into carplay/publisher, below the
# address where dongles look for the file, over https with TLS 1.3, from a server that can give a part of it:
#   openssl genpkey -algorithm ed25519 -out <private key>
#   openssl pkey -in <private key> -outform DER -pubout | tail -c 32 | xxd -p -c 32
#
# The file has 4096 bytes in front: the model, the version, the size and the checksum of our Linux as the record of both
# copies has them, how many blocks its files take, and the SHA-256 of each block. The signature is at their end. Behind
# them come the blocks of the flash, first Linux's and then its files'
import hashlib
import struct
import sys
import zlib

from pathlib import Path

from cryptography.hazmat.primitives import serialization

from tools.recovery import records

HEAD = 4096
MODEL = b"Ottocast U2-Air"
SIGNATURE = 64


def update(linux, files, version, key):
    linux_blocks, files_blocks = [
        [block.ljust(records.BLOCK, b"\xff") for block in records.blocks(part)] for part in [linux, files]]
    blocks = linux_blocks + files_blocks

    head = struct.pack("<16s4I", MODEL, version, len(linux), zlib.crc32(linux), len(files_blocks))
    head += b"".join(hashlib.sha256(block).digest() for block in blocks)
    head = head.ljust(HEAD - SIGNATURE, b"\0")

    return b"".join([head, key.sign(head), *blocks])


if __name__ == "__main__":
    software, key, file = map(Path, sys.argv[1:])
    linux, files = [(software / name).read_bytes() for name in ["linux.bin", "files.bin"]]
    version = int((software / "version").read_text())

    file.write_bytes(update(
        linux, files, version, serialization.load_pem_private_key(key.read_bytes(), password=None)))
