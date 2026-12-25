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
            flash.write(0xE30000, b"new")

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

    def test_slots_fill_the_flash(self):
        end = 0
        for start, size in flash.SLOTS.values():
            self.assertEqual(start, end)
            end += size

        self.assertEqual(end, SIZE)

    def test_u_boot_and_its_settings_are_refused(self):
        for start in [0x50000, 0x90000]:
            with self.assertRaisesRegex(ValueError, "never written"):
                flash.write(start, b"new")

        self.assertEqual(self.path.read_bytes(), self.backup)

    def test_worn_out_flash_is_noticed(self):
        with mock.patch.dict(os.environ, {"WORN_OUT": ""}), self.assertRaisesRegex(ValueError, "doesn't hold"):
            flash.write(0xE30000, b"new")
