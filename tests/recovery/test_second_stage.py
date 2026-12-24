import os
import struct
import tempfile
import unittest
import zlib

from pathlib import Path
from unittest import mock

from tools.recovery import memory, second_stage

# The start of U-Boot's command, as in second_stage.py
CODE = bytes.fromhex("2de9f041a0b09046")
DESCRIPTION = 0x4A200000
OPTEE = 0x41980000
U_BOOT = 0x4A000000

SETTINGS = b"\0".join(second_stage.NORMAL)


class SecondStageTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)

        # The stand-in comes first, so a test can never reach a real dongle
        self.files = {name: Path(folder.name) / name for name in ["COMMANDS", "FLASH", "MEMORY"]}
        self.files["COMMANDS"].touch()
        self.files["MEMORY"].touch()
        environment = mock.patch.dict(os.environ, {name: str(path) for name, path in self.files.items()}
                                      | {"PATH": f"{Path(__file__).parent}:/usr/bin"})
        environment.start()
        self.addCleanup(environment.stop)

        memory.write(memory.SETUP_SETTINGS, b"m" * 96)

    def test_everything_is_where_the_first_stage_puts_it(self):
        self.files["FLASH"].write_bytes(flash_with())

        second_stage.start(b"loader", 0x4007F800)

        self.assertEqual(memory.read(0x4007F800, 6), b"loader")
        self.assertEqual(memory.read(DESCRIPTION, 11), b"description")
        optee = memory.read(OPTEE, 0x100)
        self.assertEqual(optee[:0x2C], b"o" * 0x2C)
        self.assertEqual(optee[0x2C:0xAC], b"m" * 96 + b"s" * 32)
        self.assertEqual(optee[0xEC:0xF4], b"12345678")
        u_boot = memory.read(U_BOOT, 0x7000)
        self.assertEqual(u_boot[0x30:0xB0], b"m" * 96 + b"s" * 32)
        self.assertEqual(struct.unpack_from("<I", u_boot, 0xE4), (3,))
        self.assertEqual(struct.unpack_from("<3B9s2I", u_boot, 0x4E8), (1, 0, 0, b"u" * 9, 0x48000, 64))
        # "movs r0, #0" and "bx lr"
        self.assertEqual(u_boot[0x6A94:0x6A9C], bytes.fromhex("00207047") + CODE[4:])
        self.assertEqual(self.files["COMMANDS"].read_text(), "read32 0x22000\nexec 0x22000\n")

    def test_flash_that_u_boot_would_write_is_refused(self):
        other = settings(SETTINGS.replace(b"=boot\0", b"=recovery\0"))
        for copies, reason in [
            ([settings(SETTINGS), other], "differ"),
            ([b"\0" + settings(SETTINGS)[1:]] * 2, "broken"),
            *[([settings(SETTINGS.replace(line, line[:-1]))] * 2, "something else") for line in second_stage.NORMAL],
            ([other] * 2, "something else")]:
            with self.subTest(reason):
                self.files["FLASH"].write_bytes(flash_with(copies=copies))

                with self.assertRaisesRegex(ValueError, reason):
                    second_stage.start(b"loader", 0x4007F800)

                self.assertEqual(self.files["COMMANDS"].read_text(), "")

    def test_other_second_stage_is_refused(self):
        damaged = bytearray(flash_with())
        damaged[0x10800] ^= 1

        for content, reason in [(damaged, "package"), (flash_with(code=bytes(8)), "command")]:
            with self.subTest(reason):
                self.files["FLASH"].write_bytes(content)

                with self.assertRaisesRegex(ValueError, reason):
                    second_stage.start(b"loader", 0x4007F800)

                self.assertEqual(self.files["COMMANDS"].read_text(), "")


def flash_with(code=CODE, copies=None):
    parts = [
        (b"optee", OPTEE, b"o" * 0x1000),
        (b"u-boot", U_BOOT, b"u" * 0x6A94 + code + bytes(0x100)),
        (b"dtb", 0, b"description"),
    ]

    entries = b""
    data = b""
    for name, address, content in parts:
        entries += struct.pack("<64s5I", name, 0x800 + len(data), len(content), 0, 3, address).ljust(368, b"\0")
        data += content
    body = (entries.ljust(0x7C0, b"\0") + data).ljust(0x48000 - 64, b"\0")

    head = [b"sunxi-package", 0x89119800, 0x5F0A6C39, 0, 0, len(parts), 0x48000]
    total = sum(word for word, in struct.iter_unpack("<I", struct.pack("<16s6I", *head).ljust(64, b"\0") + body))
    head[2] = total % (1 << 32)
    package = struct.pack("<16s6I", *head).ljust(64, b"\0") + body

    first_stage = (bytes(0x38) + b"s" * 128).ljust(0xF0, b"\0") + b"12345678"

    return b"".join([
        first_stage.ljust(0x10000, b"\0"), package.ljust(0x50000, b"\0"), *(copies or [settings(SETTINGS)] * 2)])


def settings(text):
    text = text.ljust(0x20000 - 4, b"\0")

    return struct.pack("<I", zlib.crc32(text)) + text


if __name__ == "__main__":
    unittest.main()
