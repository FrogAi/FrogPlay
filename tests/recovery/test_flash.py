import os
import random
import signal
import tempfile
import time
import unittest

from pathlib import Path
from threading import Thread
from unittest import mock

from tools.recovery import flash

SIZE = 16 * 1024 * 1024


class FlashTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)

        self.backup = random.Random(1).randbytes(SIZE)
        self.folder = Path(folder.name)
        self.path = self.folder / "flash"
        self.path.write_bytes(self.backup)

        # Nothing else is in reach, so a test can never write to a real dongle
        environment = mock.patch.dict(os.environ, {"FLASH": str(self.path), "PATH": str(Path(__file__).parent)})
        environment.start()
        self.addCleanup(environment.stop)

    def test_a_copy_cut_short_is_refused(self):
        start, size = flash.SLOTS["customer"]
        with self.assertRaisesRegex(ValueError, "whole slot"):
            flash.put_back(self.backup, "customer", self.backup[start:start + size - 1])

        self.assertEqual(self.path.read_bytes(), self.backup)

    def test_a_failed_read_back_says_to_write_again(self):
        for failure in ["CUT_READ", "NO_FLASH"]:
            with mock.patch.dict(os.environ, {failure: ""}), \
                    self.assertRaisesRegex(ValueError, "check.*write it again"):
                flash.write(0xE30000, b"new")

    def test_a_failed_read_says_to_try_again(self):
        with mock.patch.dict(os.environ, {"CUT_READ": ""}), self.assertRaisesRegex(ValueError, "failed.*try again"):
            flash.read(0, 16)

    def test_a_read_that_isnt_saved_whole_is_refused(self):
        with mock.patch.dict(os.environ, {"FULL_DISK": ""}), self.assertRaisesRegex(ValueError, "Only 1 of 16 bytes"):
            flash.read(0, 16)

    def test_a_stuck_write_is_left_running(self):
        stuck = self.folder / "stuck"
        stuck.touch()

        with mock.patch.dict(os.environ, {"STUCK": str(stuck)}), mock.patch.object(flash, "LIMIT", 1), \
                self.assertRaisesRegex(ValueError, "still running after 1 s.*don't start another$"):
            flash.write(0xE30000, b"new")

        stuck.unlink()
        self.assertFalse(os.WIFSIGNALED(os.wait()[1]))

    def test_a_write_that_stops_partway_says_to_write_again(self):
        with mock.patch.dict(os.environ, {"CUT": ""}), self.assertRaisesRegex(ValueError, "finish.*write it again"):
            flash.write_slot(self.backup, "customer", b"new")

    def test_another_dongles_backup_is_refused(self):
        with self.assertRaisesRegex(ValueError, "another dongle"):
            flash.write_slot(bytes(SIZE), "customer", b"new")

        self.assertEqual(self.path.read_bytes(), self.backup)

    def test_backup_that_isnt_whole_is_refused(self):
        for copy in ["first", "second"]:
            (self.folder / f"{copy}.bin").write_bytes(self.backup[:-1])

        with self.assertRaisesRegex(ValueError, "the whole flash"):
            flash.load_backup(self.folder)

    def test_copies_that_differ_are_refused(self):
        (self.folder / "first.bin").write_bytes(b"one")
        (self.folder / "second.bin").write_bytes(b"two")

        with self.assertRaisesRegex(ValueError, "differ"):
            flash.load_backup(self.folder)

    def test_ctrl_c_waits_for_a_write(self):
        stuck = self.folder / "stuck"
        stuck.touch()

        def press():
            while self.path.read_bytes()[0xE30000:0xE30003] != b"\xff\xff\xff":
                time.sleep(0.01)
            os.kill(os.getpid(), signal.SIGINT)
            time.sleep(0.5)
            stuck.unlink()

        Thread(target=press).start()
        with mock.patch.dict(os.environ, {"STUCK": str(stuck)}), self.assertRaises(KeyboardInterrupt):
            flash.write(0xE30000, b"new")

        self.assertEqual(self.path.read_bytes()[0xE30000:0xE30003], b"new")

    def test_its_chip(self):
        self.assertEqual(flash.chip(), "a chip")

    def test_only_the_slot_changes(self):
        flash.write_slot(self.backup, "customer", b"new")

        start, size = flash.SLOTS["customer"]
        slot = b"new" + b"\xff" * (size - 3)
        self.assertEqual(self.path.read_bytes(), self.backup[:start] + slot + self.backup[start + size:])

    def test_put_back_writes_a_whole_copy(self):
        start, size = flash.SLOTS["customer"]
        copy = bytes(size)
        flash.put_back(self.backup, "customer", copy)

        self.assertEqual(self.path.read_bytes(), self.backup[:start] + copy + self.backup[start + size:])

    def test_protected_slots_are_refused(self):
        for name in ["env", "uboot"]:
            with self.assertRaisesRegex(ValueError, "never written"):
                flash.write_slot(self.backup, name, b"new")

        self.assertEqual(self.path.read_bytes(), self.backup)

    def test_slots_fill_the_flash(self):
        end = 0
        for start, size in flash.SLOTS.values():
            self.assertEqual(start, end)
            end += size

        self.assertEqual(end, SIZE)

    def test_startup_stages_are_refused(self):
        with self.assertRaisesRegex(ValueError, "never written"):
            flash.write(0x50000, b"new")

        self.assertEqual(self.path.read_bytes(), self.backup)

    def test_too_much_data_is_refused(self):
        with self.assertRaisesRegex(ValueError, "holds 65536 bytes"):
            flash.write_slot(self.backup, "private", bytes(65537))

        self.assertEqual(self.path.read_bytes(), self.backup)

    def test_worn_out_flash_is_noticed(self):
        with mock.patch.dict(os.environ, {"WORN_OUT": ""}), self.assertRaisesRegex(ValueError, "doesn't hold"):
            flash.write(0xE30000, b"new")


if __name__ == "__main__":
    unittest.main()
