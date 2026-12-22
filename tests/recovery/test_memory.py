import os
import random
import struct
import subprocess
import sys
import tempfile
import unittest

from pathlib import Path
from unittest import mock

from tools.recovery import memory


def kept(start, log):
    return struct.pack("<4sII", b"DBGC", start, len(log)) + log


def linux_with(node):
    zimage = bytearray(0x40)
    struct.pack_into("<III", zimage, memory.ZIMAGE_MARK_PLACE, memory.ZIMAGE_MARK, 0, len(zimage))
    description = subprocess.run(
        ["dtc", "-O", "dtb", "-q"], capture_output=True, check=True, input=f"/dts-v1/; / {{ {node} }};".encode()).stdout

    return b"start code" + zimage + description


class MemoryTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)

        self.flash = random.Random(1).randbytes(4096)
        self.source = Path(folder.name) / "v831.c"
        self.source.write_text("dram_bin[] = { 0x01, 0x02 };")

        # The stand-in comes first, so a test can never reach a real dongle
        files = {"COMMANDS": b"", "FLASH": self.flash, "MEMORY": b""}
        for name, content in files.items():
            (Path(folder.name) / name).write_bytes(content)
        environment = mock.patch.dict(os.environ, {name: str(Path(folder.name) / name) for name in files}
                                      | {"PATH": f"{Path(__file__).parent}:/usr/bin"})
        environment.start()
        self.addCleanup(environment.stop)

    def test_description_without_the_expected_lines_is_refused(self):
        for node in ["chosen { };", 'other { bootargs = "quiet"; };']:
            with self.assertRaisesRegex(ValueError, "no place for the first programs"):
                memory.prepared(linux_with(node), b"programs", "hang")

    def test_empty_first_programs_keep_their_arguments(self):
        memory.start(linux_with('chosen { bootargs = "quiet"; };'), b"", "hang")

        self.assertIn(b"quiet hang", memory.read(memory.LINUX, 0x1000))

    def test_first_programs_are_found_by_linux(self):
        memory.write(*memory.SETUP_WORKED)
        (self.source.parent / "linux.bin").write_bytes(
            linux_with('chosen { bootargs = "watchdog.stop_on_reboot=0"; };'))
        (self.source.parent / "programs.cpio").write_bytes(b"programs")

        subprocess.run([sys.executable, "-m", "tools.recovery.memory", self.source, self.source.parent / "linux.bin",
                        self.source.parent / "programs.cpio", "hang"], check=True)

        description = subprocess.run(
            ["dtc", "-I", "dtb", "-O", "dts", "-q"], capture_output=True, check=True,
            input=memory.split(memory.read(memory.LINUX, 0x1000))[2]).stdout.decode()
        self.assertEqual(memory.read(memory.PROGRAMS, 8), b"programs")
        self.assertIn('bootargs = "watchdog.stop_on_reboot=0 hang";', description)
        self.assertIn("linux,initrd-start = <0x43000000>;", description)
        self.assertIn("linux,initrd-end = <0x43000008>;", description)

    def test_full_log_starts_at_its_oldest_line(self):
        self.assertEqual(memory.in_order(kept(6, b"third\nfirst\nsecond\n")), b"first\nsecond\nthird\n")

    def test_last_starts_log_is_gone_after_a_new_start(self):
        memory.write(memory.LOG, kept(4, b"old\n"))

        memory.start(b"linux")

        clocks = memory.build_clocks(self.source.parent)
        self.assertEqual(memory.read(0x22000, len(clocks)), clocks)
        self.assertEqual((self.source.parent / "COMMANDS").read_text(), "read32 0x22000\nexec 0x22000\n")
        self.assertEqual(memory.read(memory.LINUX, 5), b"linux")
        with self.assertRaisesRegex(ValueError, "No log"):
            memory.in_order(memory.read(memory.LOG, memory.LOG_SIZE))

    def test_last_starts_log_survives_a_start_that_fails_on_the_pc(self):
        memory.write(memory.LOG, kept(4, b"old\n"))

        with self.assertRaises(ValueError):
            memory.start(b"not a Linux", b"programs")

        self.assertEqual(memory.in_order(memory.read(memory.LOG, 16)), b"old\n")

    def test_log_is_all_that_is_printed(self):
        memory.write(*memory.SETUP_WORKED)
        memory.write(memory.LOG, kept(0, b"log\n"))

        printed = subprocess.run(
            [sys.executable, "-m", "tools.recovery.memory", self.source], capture_output=True, check=True).stdout

        self.assertEqual(printed, b"log\n")

    def test_log_that_isnt_full_leaves_out_the_rest_of_the_memory(self):
        self.assertEqual(memory.in_order(kept(6, b"first\n") + b"leftover"), b"first\n")

    def test_memory_gets_the_dongles_own_settings(self):
        memory.write(*memory.SETUP_WORKED)

        memory.set_up(self.source)

        self.assertEqual(memory.read(0x22000, 2), b"\x01\x02")
        self.assertEqual(memory.read(0x27400, 96), self.flash[0x38:0x38 + 96])

    def test_memory_that_doesnt_come_up_is_refused(self):
        memory.write(memory.SETUP_WORKED[0], b"\0RAM")

        with self.assertRaisesRegex(ValueError, "didn't start up"):
            memory.set_up(self.source)


if __name__ == "__main__":
    unittest.main()
