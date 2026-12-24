import hashlib
import random
import struct
import tempfile
import unittest
import zlib

from pathlib import Path
from unittest import mock

from tools.recovery import flash, install, memory, records, second_stage


class Dongle:
    # Its flash and its clock chip. Before each write it notes what the next start would do if that one were cut, once
    # with the block erased and once half written
    def __init__(self, test):
        self.backup = random.Random(1).randbytes(install.SIZE)
        self.cuts = {}
        # Of each version, what lies beside its Linux
        self.files = {}
        self.loaders = []
        self.now = bytearray(self.backup)
        self.starts = 0
        self.stops_at = None
        self.words = {}

        start, end = install.place("uboot")
        stages = hashlib.sha256(self.backup[start:end]).hexdigest()
        for where, name, value in [
            (flash, "read", self.read), (flash, "write", self.write), (flash, "xfel", self.xfel),
            (install, "STARTUP_STAGES", stages), (install.shutil, "which", lambda name: "/xfel"),
            (install, "print", mock.Mock()), (memory, "assemble", lambda *_, **__: b"trial"),
            (memory, "read", self.read_word),
            (memory, "set_up", mock.Mock()), (memory, "wait_until_recovery", mock.Mock()),
            (second_stage, "check_settings", mock.Mock()), (second_stage, "start", self.start)]:
            patch = mock.patch.object(where, name, value, create=name == "print")
            patch.start()
            test.addCleanup(patch.stop)

    def next_start(self, now):
        start, end = install.place("loader")
        ours = now[start:end] in self.loaders
        if not ours:
            # What it needs to start, which its update mode's slots and its own storage aren't part of
            for name in ["uboot", "env", "boot", "rootfs", "customer"]:
                first, size = flash.SLOTS[name]
                if now[first:first + size] != self.backup[first:first + size]:
                    return "nothing"
            return "ottocast"

        start, end = install.place("records")
        try:
            copies = records.copies(now[start:end])
        except ValueError:
            return "recovery"
        for first, size, checksum, version, *_ in copies:
            if size and zlib.crc32(now[first:first + size]) == checksum:
                files = {install.place(f"linux-{copy}")[0]: install.place(f"files-{copy}") for copy in ["a", "b"]}
                # The loader doesn't look at those, so nothing may ever lead here with others or half of them
                if first in files and now[slice(*files[first])] != self.files[version]:
                    return "mixed"
                return version
        return "recovery"

    def read(self, start, size):
        return bytes(self.now[start:start + size])

    def read_word(self, start, size):
        return struct.pack("<I", self.words[start])

    def start(self, loader, _):
        # What the loader and trial.S do, which test_loader.py runs for real
        self.loaders.append(loader.ljust(install.BLOCK, b"\xff"))
        start, end = install.place("records")
        first, size, checksum, *_ = records.copies(self.now[start:end])[0]
        self.starts += 1
        if zlib.crc32(self.now[first:first + size]) == checksum and self.starts != self.stops_at:
            self.words[install.START] = first | install.FINE

    def write(self, start, data):
        for half in [b"", data[:len(data) // 2]]:
            cut = bytearray(self.now)
            cut[start:start + len(data)] = half.ljust(len(data), b"\xff")
            self.cuts.setdefault(self.next_start(cut), set()).add(start)
        self.now[start:start + len(data)] = data

    def xfel(self, _, address, value):
        self.words[int(address, 16)] = int(value, 16)


class InstallTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.dongle = Dongle(self)

    def in_part(self, name):
        start, end = install.place(name)

        return self.dongle.now[start:end]

    def software(self, version, **changed):
        folder = self.folder / str(version)
        folder.mkdir()
        # A new version often changes neither the loader nor Linux
        for name, part, seed in [("files", "files-a", version), ("linux", "linux-a", -1), ("loader", "loader", -2)]:
            _, size = flash.LAYOUT[part]
            (folder / f"{name}.bin").write_bytes(random.Random(seed).randbytes(changed.get(name, size)))
        (folder / "version").write_text(str(version))
        self.dongle.files[version] = (folder / "files.bin").read_bytes()

        return folder

    def test_a_cut_leaves_something_that_starts(self):
        loader, _ = install.place("loader")
        dongle = self.dongle

        install.install(dongle.backup, self.software(1), "US")
        self.assertEqual(dongle.starts, install.TIMES)
        self.assertEqual(dongle.cuts["nothing"], {loader})
        self.assertLessEqual(dongle.cuts.keys(), {"nothing", "ottocast", "recovery", 0, 1})
        self.assertEqual(dongle.next_start(dongle.now), 1)

        # The next version finds the same loader, and leaves what the dongle keeps
        start, end = install.place("log")
        dongle.now[start:start + 5] = b"a log"
        dongle.cuts.clear()
        install.install(dongle.backup, self.software(2), "DE")
        self.assertEqual(dongle.starts, install.TIMES)
        self.assertLessEqual(dongle.cuts.keys(), {"recovery", 1, 2})
        self.assertEqual(dongle.next_start(dongle.now), 2)
        self.assertEqual(self.in_part("log")[:5], b"a log")
        self.assertEqual(records.settings(self.in_part("settings")), {"country": b"US"})

        # One with another loader is tried again
        dongle.cuts.clear()
        install.install(dongle.backup, self.software(3, loader=1000), "US")
        self.assertEqual(dongle.starts, 2 * install.TIMES)
        self.assertEqual(dongle.cuts["nothing"], {loader})
        # The trial's copy says version 0, and restarts into USB recovery
        self.assertLessEqual(dongle.cuts.keys(), {"nothing", "recovery", 0, 2, 3})
        self.assertEqual(dongle.next_start(dongle.now), 3)

        # And back
        dongle.cuts.clear()
        install.undo(dongle.backup)
        self.assertEqual(dongle.cuts.keys(), {"nothing", "recovery"})
        self.assertEqual(dongle.cuts["nothing"], {loader})
        self.assertEqual(dongle.now, dongle.backup)

    def test_a_loader_that_fails_once_isnt_written(self):
        self.dongle.stops_at = 7

        with self.assertRaisesRegex(ValueError, "failed at start 7"):
            install.install(self.dongle.backup, self.software(1), "US")

        self.assertEqual(self.dongle.next_start(self.dongle.now), "ottocast")
        # What Ottocast's software has saved since stays, and the rest is as it was
        start, _ = flash.SLOTS["UDISK"]
        self.dongle.now[start:start + 5] = b"saved"
        wanted = bytearray(self.dongle.backup)
        wanted[start:start + 5] = b"saved"
        install.undo(self.dongle.backup)
        self.assertEqual(self.dongle.now, wanted)

    def test_a_run_that_was_cut_short_goes_on(self):
        software = self.software(1)
        write = self.dongle.write
        # In the trial's copy, the loader, the drivers and the last record
        for cut in [3, 32, 100, 200]:
            with self.subTest(cut):
                self.dongle.now[:] = self.dongle.backup
                left = iter(range(cut))

                def cut_short(start, data):
                    if next(left, None) is None:
                        self.dongle.now[start:start + len(data)] = data[:100].ljust(len(data), b"\xff")
                        raise ValueError("cut")
                    write(start, data)

                with mock.patch.object(flash, "write", cut_short), self.assertRaisesRegex(ValueError, "cut"):
                    install.install(self.dongle.backup, software, "US")
                install.install(self.dongle.backup, software, "US")

                self.assertEqual(self.dongle.next_start(self.dongle.now), 1)

    def test_what_isnt_right_is_refused(self):
        software = self.software(1)
        other = bytearray(self.dongle.backup)
        start, end = install.place("private")
        other[end - 1] ^= 1
        blank = bytearray(self.dongle.backup)
        blank[start + install.IDENTITY:end] = b"\xff" * (end - start - install.IDENTITY)

        for reason, act in {
            "another dongle": lambda: install.install(other, software, "US"),
            "another dongle, or": lambda: install.install(blank, software, "US"),
            "holds 2228224 bytes": lambda: install.install(
                self.dongle.backup, self.software(2, linux=0x220001), "US")}.items():
            with self.subTest(reason), self.assertRaisesRegex(ValueError, reason):
                act()

        with mock.patch.object(install, "STARTUP_STAGES", ""), self.assertRaisesRegex(ValueError, "startup stages"):
            install.install(self.dongle.backup, software, "US")

        self.assertEqual(self.dongle.now, self.dongle.backup)


if __name__ == "__main__":
    unittest.main()
