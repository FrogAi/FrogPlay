import os
import random
import struct
import tempfile
import unittest

from pathlib import Path
from unittest import mock

from tools.recovery import memory


def kept(start, log):
    return struct.pack("<4sII", b"DBGC", start, len(log)) + log


class MemoryTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)

        self.flash = random.Random(1).randbytes(4096)
        self.source = Path(folder.name) / "v831.c"
        self.source.write_text("dram_bin[] = { 0x01, 0x02 };")

        # The stand-in comes first, so a test can never reach a real dongle
        files = {"FLASH": self.flash, "MEMORY": b""}
        for name, content in files.items():
            (Path(folder.name) / name).write_bytes(content)
        environment = mock.patch.dict(os.environ, {name: str(Path(folder.name) / name) for name in files}
                                      | {"PATH": f"{Path(__file__).parent}:{os.environ['PATH']}"})
        environment.start()
        self.addCleanup(environment.stop)

    def test_full_log_starts_at_its_oldest_line(self):
        self.assertEqual(memory.in_order(kept(6, b"third\nfirst\nsecond\n")), b"first\nsecond\nthird\n")

    def test_last_starts_log_is_gone_after_a_new_start(self):
        memory.write(memory.LOG, kept(4, b"old\n"))

        memory.start(b"linux")

        self.assertEqual(memory.read(memory.LINUX, 5), b"linux")
        with self.assertRaisesRegex(ValueError, "no log"):
            memory.in_order(memory.read(memory.LOG, memory.LOG_SIZE))

    def test_log_that_isnt_full_leaves_out_the_rest_of_the_memory(self):
        self.assertEqual(memory.in_order(kept(6, b"first\n") + b"leftover"), b"first\n")

    def test_memory_gets_the_dongles_own_settings(self):
        memory.write(0x27200, b"DRAM")

        memory.set_up(self.source)

        self.assertEqual(memory.read(0x22000, 2), b"\x01\x02")
        self.assertEqual(memory.read(0x27400, 96), self.flash[0x38:0x38 + 96])

    def test_memory_that_doesnt_come_up_is_refused(self):
        memory.write(0x27200, b"\0RAM")

        with self.assertRaisesRegex(ValueError, "didn't come up"):
            memory.set_up(self.source)


if __name__ == "__main__":
    unittest.main()
