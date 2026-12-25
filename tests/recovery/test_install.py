import hashlib
import random
import struct
import tempfile
import unittest
import zlib

from pathlib import Path
from unittest import mock

from loader import build
from tools.recovery import flash, forget, install, memory, records, second_stage, settings


class Dongle:
    # Its flash and its clock chip. Before each write it notes what the next start would do if that one were cut, once
    # with the block erased and once half written
    def __init__(self, test):
        backup = bytearray(random.Random(1).randbytes(install.SIZE))
        start, end = install.place("loader")
        backup[start:end] = build.image(backup[start + build.HEADER.size:end])
        self.backup = bytes(backup)
        self.cuts = {}
        # Of each version, what lies beside its Linux
        self.files = {}
        self.loaders = []
        self.now = bytearray(self.backup)
        self.starts = 0
        self.stops_at = None
        self.words = {}
        self.writes = []

        start, end = install.place("uboot")
        stages = hashlib.sha256(self.backup[start:end]).hexdigest()
        for where, name, value in [
            (flash, "chip", lambda: "a chip"), (flash, "read", self.read), (flash, "write", self.write),
            (flash, "xfel", self.xfel), (install, "FLASH", "a chip"), (install, "STARTUP_STAGES", stages),
            (install, "print", mock.Mock()), (install.shutil, "which", lambda name: "/xfel"),
            (memory, "assemble", lambda *_, **__: b"trial"), (memory, "read", self.read_words),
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

    def read_words(self, start, size):
        return struct.pack("<2I", self.words[start], self.words[start + 4])

    def start(self, loader, _):
        # What the loader and trial.S do, which test_loader.py runs for real
        if self.next_start(self.now) == "nothing":
            raise AssertionError("A start that hangs couldn't be saved")

        installed = self.now[slice(*install.place("loader"))] in self.loaders
        self.loaders.append(loader.ljust(install.BLOCK, b"\xff"))
        start, end = install.place("records")
        first, size, checksum, *_ = records.copies(self.now[start:end])[0]
        self.starts += 1
        self.words[install.START + 4] = 0
        if zlib.crc32(self.now[first:first + size]) != checksum:
            return
        if self.starts != self.stops_at:
            self.words[install.START] = first | install.FINE
        elif installed:
            # It hung, and the one in the flash gave the same copy its second try
            self.words |= {install.START: first | install.FINE, install.START + 4: first | 1}

    def write(self, start, data):
        self.writes.append(start)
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
        for name, part, seed in [("files", "files-a", version), ("linux", "linux-a", -1)]:
            _, size = flash.LAYOUT[part]
            (folder / f"{name}.bin").write_bytes(random.Random(seed).randbytes(changed.get(name, size)))
        loader = random.Random(changed.get("loader", -2)).randbytes(build.SIZE - build.HEADER.size)
        (folder / "loader.bin").write_bytes(build.image(loader))
        (folder / "version").write_text(str(version))
        self.dongle.files[version] = (folder / "files.bin").read_bytes()

        return folder

    def test_a_cut_leaves_something_that_starts(self):
        loader, _ = install.place("loader")
        dongle = self.dongle

        install.install(dongle.backup, self.software(1), "US")
        self.assertEqual(dongle.starts, install.TIMES)
        self.assertEqual(dongle.cuts["nothing"], {loader})
        self.assertLessEqual(dongle.cuts.keys(), {"nothing", "ottocast", "recovery", 1})
        self.assertEqual(dongle.next_start(dongle.now), 1)

        # The next version finds the same loader, and leaves what the dongle keeps but for a country that was wrong
        kept = {"carplay": b"1", "country": b"US", "iphone": b"2", "key": b"3"}
        dongle.now = install.replaced(dongle.now, {"log": b"a log", "settings": records.write_settings(kept)})
        dongle.cuts.clear()
        install.install(dongle.backup, self.software(2), "DE")
        self.assertEqual(dongle.starts, install.TIMES)
        self.assertLessEqual(dongle.cuts.keys(), {"recovery", 1, 2})
        self.assertEqual(dongle.next_start(dongle.now), 2)
        self.assertEqual(self.in_part("log")[:5], b"a log")
        self.assertEqual(records.settings(self.in_part("settings")), kept | {"country": b"DE"})

        settings.change(forget.IPHONE, {"home": b"4"})
        self.assertEqual(
            records.settings(self.in_part("settings")), {"country": b"DE", "home": b"4", "key": b"3"})

        # One with another loader is tried again
        dongle.cuts.clear()
        software = self.software(3, loader=-3)
        install.install(dongle.backup, software, "US")
        self.assertEqual(dongle.starts, 2 * install.TIMES)
        self.assertEqual(dongle.cuts["nothing"], {loader})
        # The trial's copy restarts into USB recovery
        trial = zlib.crc32((software / "loader.bin").read_bytes())
        self.assertLessEqual(dongle.cuts.keys(), {"nothing", "recovery", trial, 2, 3})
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

    def test_a_loader_that_fails_once_isnt_updated(self):
        software = self.software(1)
        install.install(self.dongle.backup, software, "US")
        before = self.in_part("loader")
        self.dongle.stops_at = install.TIMES + 7

        with self.assertRaisesRegex(ValueError, "failed at start 7"):
            install.install(self.dongle.backup, self.software(2, loader=-3), "US")

        self.assertEqual(self.in_part("loader"), before)
        self.dongle.stops_at = None
        install.install(self.dongle.backup, software, "US")
        self.assertEqual(self.dongle.next_start(self.dongle.now), 1)

    def test_a_run_that_was_cut_short_goes_on(self):
        software = self.software(1)
        write = self.dongle.write
        install.install(self.dongle.backup, software, "US")
        writes = self.dongle.writes[:]
        parts = [writes.index(install.place(name)[0]) for name in ["loader", "linux-b", "files-b"]]
        # And in the trial's copy, and in the last record
        for cut in [3, *parts, len(writes) - 1]:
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

    def test_a_write_of_the_loader_that_failed_takes_the_same_one(self):
        software = self.software(1)
        write = self.dongle.write

        def fail(start, data):
            write(start, data)
            if start == install.place("loader")[0]:
                self.dongle.now[start + len(data) // 2:start + len(data)] = b"\xff" * (len(data) // 2)
                raise ValueError("cut")

        with mock.patch.object(flash, "write", fail), self.assertRaisesRegex(ValueError, "cut"):
            install.install(self.dongle.backup, software, "US")

        # A try restarts the dongle, and nothing in it starts now
        with self.assertRaisesRegex(ValueError, "the software from back then"):
            install.install(self.dongle.backup, self.software(2, loader=-3), "US")
        self.assertEqual(self.dongle.starts, install.TIMES)

        install.install(self.dongle.backup, software, "US")
        self.assertEqual(self.dongle.next_start(self.dongle.now), 1)

    def test_what_isnt_right_is_refused(self):
        software = self.software(1)
        other = bytearray(self.dongle.backup)
        start, end = install.place("private")
        other[end - 1] ^= 1
        blank = bytearray(self.dongle.backup)
        blank[start + install.IDENTITY:end] = b"\xff" * (end - start - install.IDENTITY)
        _, room = flash.LAYOUT["linux-a"]

        for reason, act in {
            "another dongle": lambda: install.install(other, software, "US"),
            "another dongle, or": lambda: install.install(blank, software, "US"),
            f"holds {room} bytes": lambda: install.install(
                self.dongle.backup, self.software(2, linux=room + 1), "US"),
        }.items():
            with self.subTest(reason), self.assertRaisesRegex(ValueError, reason):
                act()

        start, _ = install.place("files-a")
        self.dongle.now[start] ^= 1
        with self.assertRaisesRegex(ValueError, "rootfs has changed"):
            install.install(self.dongle.backup, software, "US")
        self.dongle.now[start] ^= 1

        with self.assertRaisesRegex(ValueError, "our software's settings"):
            settings.change(forget.IPHONE, {})

        for value, reason in [("FLASH", "flash chip"), ("STARTUP_STAGES", "startup stages")]:
            with mock.patch.object(install, value, ""), self.assertRaisesRegex(ValueError, reason):
                install.install(self.dongle.backup, software, "US")

        self.assertEqual(self.dongle.now, self.dongle.backup)


if __name__ == "__main__":
    unittest.main()
