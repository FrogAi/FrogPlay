# Has Ottocast's own OP-TEE and U-Boot start the loader on the dongle, all from its memory. The flash behind the loader
# is memory too, filled in by the test, since our Linux and its records aren't in the real one before the first install.
# What reads the real one is tried on its own. It needs what tests/linux/dongle.py says
import os
import re
import shutil
import struct
import unittest
import zlib

from pathlib import Path
from types import SimpleNamespace

from loader import build
from tests.linux import dongle, emulator
from tests.loader import test_loader
from tests.loader.test_loader import A, B, BLOCKS, FIRST_TRY, FLASH, SECOND_TRY
from tools.recovery import flash, memory, second_stage

CLOCK_CHIP = 0x07000100
HERE = Path(__file__).parent
# A word of it that nothing else uses
WORLD = 0x10
# Past where the loader puts Linux, and before Ottocast's OP-TEE. The usual place is behind it, and U-Boot uses that
# memory (chosen)
PROGRAMS = 0x41400000

# A copy that hangs with its first instruction, which jumps to itself
STUCK = struct.pack("<I", 0xEAFFFFFE)
# Chosen
TIMES = 20


class DongleLoaderTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.chip = Path(shutil.which("xfel")).parent / "chips/v831.c"
        cls.loader = build.image(build.build("--cfg=stand_in"))

        linux = Path(os.environ["DONGLE_LINUX"])
        cls.programs = emulator.programs(linux, "first_program.rs")

        back = memory.assemble(HERE / "back.S", CLOCK_CHIP=CLOCK_CHIP, WORLD=WORLD)
        linux = back + memory.prepared(linux.read_bytes(), cls.programs, "hang", PROGRAMS)
        # The loader reads whole words
        cls.linux = linux + bytes(-len(linux) % 4)
        cls.restarting = back + memory.assemble(
            HERE / "copy.S", CLOCK_CHIP=CLOCK_CHIP, LETTER=ord("B"), STARTED=test_loader.STARTED, WATCHDOG=0x030090A0)
        cls.stuck = back + STUCK

    def start(self, a, b, record=None):
        memory.set_up(self.chip)

        for place, data in [
            (A, a), (B, b), (BLOCKS[0], (record or test_loader.record(1, {A: a}, {B: b})) + b"\xff" * 64),
            (BLOCKS[1], b"\xff" * 64)]:
            memory.write(FLASH + place, data)
        memory.write(PROGRAMS, self.programs)
        second_stage.start(self.loader, build.PLACE)

        dongle.wait_until_recovery(False)
        dongle.wait_until_recovery(True)

        words = struct.unpack("<5I", memory.read(CLOCK_CHIP, 20))
        memory.set_up(self.chip)
        kept = memory.read(memory.LOG, memory.LOG_SIZE)
        print(f"START {words[0]:#x}, FOUND {words[1]:#x}, TICKS {words[3]}, world {words[4]}")

        return SimpleNamespace(found=words[1], kept=kept, start=words[0], ticks=words[3])

    def test_flash_reads_the_same_as_in_recovery(self):
        boot = flash.read(*flash.SLOTS["boot"])
        memory.set_up(self.chip)
        memory.start(build.build(source=HERE / "rounds.rs"))

        dongle.wait_until_recovery(False)
        dongle.wait_until_recovery(True)

        total, same, _, slowest = struct.unpack("<4I", memory.read(CLOCK_CHIP, 16))
        print(f"The slowest of {same} rounds took {slowest / 24000:.0f} ms for {len(boot) >> 10} KB")
        self.assertEqual((total, same), (zlib.crc32(boot), 19))

    def test_linux_that_hangs_gives_the_other_its_turn(self):
        for name, first in [("in its first instants", self.stuck), ("late", self.linux)]:
            with self.subTest(name):
                flash.xfel("write32", hex(CLOCK_CHIP), "0")

                self.assertEqual(self.start(first, self.restarting).start, A | FIRST_TRY)
                second = self.start(first, self.restarting)

                self.assertEqual((second.found, second.start), (A | FIRST_TRY, B | SECOND_TRY))

    def test_linux_thats_cut_short_is_passed_over(self):
        flash.xfel("write32", hex(CLOCK_CHIP), "0")

        record = test_loader.record(1, {A: self.linux}, {B: self.restarting})
        start = self.start(self.linux[:-4] + b"\xff" * 4, self.restarting, record)

        self.assertEqual(start.start, B | FIRST_TRY)

    def test_starts_linux_every_time(self):
        for number in range(TIMES):
            with self.subTest(number):
                flash.xfel("write32", hex(CLOCK_CHIP), "0")

                start = self.start(self.linux, self.stuck)

                self.assertEqual((start.found, start.start), (0, A | FIRST_TRY))
                self.assertGreater(start.ticks, 0)
                log = emulator.log(start)
                self.assertRegex(log, r"(?m)^bound spi0\.0 spi-nor$")
                if number == 0:
                    print(re.sub(r"(?m)^bound .*\n", "", log))


if __name__ == "__main__":
    unittest.main()
