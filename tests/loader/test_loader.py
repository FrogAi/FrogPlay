import struct
import subprocess
import tempfile
import unittest
import zlib

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from loader import build
from tools.recovery import flash, memory, records

# QEMU has no V831. Its Orange Pi PC, with an Allwinner H3, has the same processor and watchdog, and plain memory where
# the clock chip's words go
CLOCK_CHIP = 0x67000100
WATCHDOG = 0x01C20CA0
RAM = 0x40000000

# tests/loader/flash.rs has the flash's first byte here
FLASH = 0x40200000
# Where a copy leaves its letter (chosen)
STARTED = 0x43000000

RECORDS, _ = flash.LAYOUT["records"]
BLOCKS = [RECORDS, RECORDS + records.BLOCK]
# Where the two copies lie in the flash
A, _ = flash.LAYOUT["linux-a"]
B, _ = flash.LAYOUT["linux-b"]

FIRST_TRY = 1
SECOND_TRY = 2
FINE = 3
PLANNED = 4

MARK = 0x5AA5A55A


class LoaderTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.loader = build.build(
            "--cfg=stand_in", f"-Clink-arg=--defsym=CLOCK_CHIP={CLOCK_CHIP:#x}",
            f"-Clink-arg=--defsym=WATCHDOG={WATCHDOG:#x}")

        a = {A: copy("A")}
        b = {B: copy("B")}
        good_a = {A: copy("A", STATE=FINE)}
        both = {BLOCKS[0]: record(1, a, b)}
        trial = {A: memory.assemble(memory.HERE / "trial.S", CLOCK_CHIP=CLOCK_CHIP, WATCHDOG=WATCHDOG)}
        damaged = bytearray(copy("A"))
        damaged[-1] ^= 1
        # What follows A in the flash, B included, up to four bytes past the most that the loader takes
        large = b"".join([copy("A").ljust(B - A, b"\0"), copy("B")]).ljust(0x980004, b"\0")

        # What's in the flash, what START holds, and how many starts to see at most
        cases = {
            "a hangs": (a | {B: copy("B", STATE=FINE)} | {BLOCKS[0]: record(1, a, {B: copy("B", STATE=FINE)})}, 0, 3),
            "a is all there is": (a | {BLOCKS[0]: record(1, a, {})}, 0, 3),
            "a is damaged": ({A: damaged} | b | both, 0, 1),
            "a is too large": ({A: large, BLOCKS[0]: record(1, {A: large}, b)}, 0, 1),
            "after recovery": (a | b | both, A | SECOND_TRY, 1),
            "b hung": (a | b | both, B | FIRST_TRY, 1),
            "both hang": (a | b | both, 0, 3),
            "newest in the first block": (a | b | {
                BLOCKS[0]: record(3, b, a),
                BLOCKS[1]: record(1, a, b) + record(2, a, b),
            }, 0, 1),
            "newest in the second block": (a | b | {
                BLOCKS[0]: record(1, a, b) + record(2, a, b),
                BLOCKS[1]: record(3, b, a),
            }, 0, 1),
            "newest is cut short": (a | b | {
                BLOCKS[0]: record(1, a, b) + record(2, b, a)[:32].ljust(64, b"\xff"),
            }, 0, 1),
            "no copy": ({BLOCKS[0]: record(1, {}, {})}, 0, 1),
            "no record": (a | b, 0, 1),
            "planned restart": (a | b | both, B | PLANNED, 1),
            "record behind a damaged one": (a | b | {
                BLOCKS[0]: record(1, a, b)[:32].ljust(64, b"\xff") + record(2, b, a),
            }, 0, 1),
            "record in the last place": (a | b | {BLOCKS[1]: record(1, a, b) * 1023 + record(2, b, a)}, 0, 1),
            "runs well": (good_a | b | {BLOCKS[0]: record(1, good_a, b)}, 0, 3),
            "trial": (trial | {BLOCKS[0]: record(1, trial, {})}, 0, 1),
        }
        with ThreadPoolExecutor(4) as pool:
            running = {name: pool.submit(starts, cls.loader, *case) for name, case in cases.items()}
        cls.starts = {name: case.result()[0] for name, case in running.items()}
        cls.watchdogs = {name: case.result()[1] for name, case in running.items()}

    def test_copy_that_hangs_gives_the_other_its_turn(self):
        # The third start goes back to the record's order, since our programs in B haven't written a new one
        self.assertEqual(self.starts["a hangs"], [
            ("A", A | FIRST_TRY, 0, 0), ("B", B | FINE, A | FIRST_TRY, 0), ("A", A | FIRST_TRY, B | FINE, 0)])
        self.assertEqual(self.starts["b hung"], [("A", A | SECOND_TRY, B | FIRST_TRY, MARK)])

    def test_copy_that_isnt_whole_is_passed_over(self):
        for name in ["a is damaged", "a is too large"]:
            with self.subTest(name):
                self.assertEqual(self.starts[name], [("B", B | FIRST_TRY, 0, 0)])

    def test_copy_without_another_gets_a_second_try(self):
        self.assertEqual(self.starts["a is all there is"], [
            ("A", A | FIRST_TRY, 0, 0), ("A", A | SECOND_TRY, A | FIRST_TRY, MARK)])

    def test_image_has_what_u_boot_reads(self):
        # The one that goes into the flash
        image = build.image(build.build())

        with tempfile.NamedTemporaryFile() as file:
            Path(file.name).write_bytes(image)
            listed = subprocess.run(["mkimage", "-l", file.name], check=True, stdout=subprocess.PIPE, text=True).stdout

        self.assertEqual(len(image), records.BLOCK)
        self.assertRegex(listed, r"ARM Linux Kernel Image \(no loading done\) \(uncompressed\)")
        self.assertRegex(listed, r"Load Address: 0+\nEntry Point: +0+\n")

    def test_newest_good_record_counts(self):
        for name in ["newest in the first block", "newest in the second block", "record behind a damaged one",
                     "record in the last place"]:
            with self.subTest(name):
                self.assertEqual(self.starts[name], [("B", B | FIRST_TRY, 0, 0)])
        self.assertEqual(self.starts["newest is cut short"], [("A", A | FIRST_TRY, 0, 0)])

    def test_nothing_to_start_ends_in_recovery(self):
        for name in ["no copy", "no record"]:
            with self.subTest(name):
                self.assertEqual(self.starts[name], [("", 0, 0, MARK)])
                # 16 seconds
                self.assertIn("count 11", self.watchdogs[name])

    def test_start_after_a_good_one(self):
        self.assertEqual(self.starts["planned restart"], [("A", A | FIRST_TRY, B | PLANNED, 0)])
        self.assertEqual(self.starts["runs well"], [("A", A | FINE, 0, 0)] + 2 * [("A", A | FINE, A | FINE, 0)])

    def test_trial_says_that_it_ran(self):
        # tools/recovery/install.py asks for this before it writes the loader
        self.assertEqual(self.starts["trial"], [("", A | FINE, 0, MARK)])

    def test_two_hangs_in_a_row_end_in_recovery(self):
        self.assertEqual(self.starts["both hang"], [
            ("A", A | FIRST_TRY, 0, 0), ("B", B | SECOND_TRY, A | FIRST_TRY, MARK)])
        # Someone was there since
        self.assertEqual(self.starts["after recovery"], [("A", A | FIRST_TRY, A | SECOND_TRY, 0)])


def copy(letter, **state):
    return memory.assemble(
        Path(__file__).parent / "copy.S", CLOCK_CHIP=CLOCK_CHIP, LETTER=ord(letter), STARTED=STARTED,
        WATCHDOG=WATCHDOG, **state)


def record(number, *copies):
    words = [number]
    for one in copies:
        for place, linux in one.items() or [(0, b"")]:
            words += [place, len(linux), zlib.crc32(linux)]

    data = struct.pack("<15I", *words, *range(8))

    return data + struct.pack("<I", zlib.crc32(data))


def starts(loader, flash, start, most):
    # Until one ends in USB recovery, where Ottocast's first startup stage goes when it finds the mark. Each gives the
    # letter of the copy that ran, and what START, FOUND and RECOVERY held then. Beside them is what the watchdogs were
    # told
    results = []
    watchdogs = ""

    with tempfile.TemporaryDirectory() as folder:
        ram = Path(folder) / "ram"
        with ram.open("wb") as file:
            file.truncate(1 << 30)
            for address, data in [
                (build.PLACE + build.HEADER.size, loader), (CLOCK_CHIP, struct.pack("<I", start)),
                *((FLASH + block, bytes([0xFF]) * records.BLOCK) for block in BLOCKS),
                *((FLASH + place, data) for place, data in flash.items())]:
                file.seek(address - RAM)
                file.write(data)

        while len(results) < most and (not results or results[-1][3] == 0):
            with ram.open("r+b") as file:
                file.seek(STARTED - RAM)
                file.write(bytes(4))
            watchdogs += subprocess.run([
                "timeout", "60", "qemu-system-arm", "-M", "orangepi-pc,memory-backend=ram", "-device",
                f"loader,addr={build.PLACE + build.HEADER.size:#x},cpu-num=0", "-display", "none", "-no-reboot",
                "-object", f"memory-backend-file,id=ram,mem-path={ram},share=on,size=1G", "-serial", "null",
                "-trace", "allwinner_wdt_update_timer"], check=True, stderr=subprocess.PIPE, text=True).stderr

            with ram.open("rb") as file:
                file.seek(STARTED - RAM)
                letter = file.read(4).strip(b"\0").decode()
                file.seek(CLOCK_CHIP - RAM)
                *held, ticks = struct.unpack("<4I", file.read(16))
            if ticks == 0:
                raise ValueError("The loader didn't write down when it began")
            results.append((letter, *held))

    return results, watchdogs
