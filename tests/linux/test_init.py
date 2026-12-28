import os
import re
import struct
import tempfile
import unittest

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from tests.linux import emulator, test_start
from tools import pack
from tools.recovery import flash, install, memory, records

# The clock chip's words, as carplay/src/init.rs has them
TICKS = install.START + 12
COUNTED = install.START + 20

A, _ = flash.LAYOUT["linux-a"]
B, _ = flash.LAYOUT["linux-b"]
# The lower half of the word START
FIRST_TRY = 1
GOOD = 3
PLANNED = 4  # No failed start is counted for the restart behind it

# Where each one's Linux lies, its size and checksum, its version, its failed starts in a row, and whether CarPlay ever
# ran on it
NEW = (A, 1000, 1, 2, 1, 0)
OLD = (B, 2000, 2, 1, 0, 1)

CRASHED = b"[    1.000000] wlan0: STA 02:00:00:00:00:01 is here\n[    2.000000] Internal error: Oops\n"


@unittest.skipUnless("DONGLE_SWAP_LINUX" in os.environ, "DONGLE_SWAP_LINUX has to name a linux.bin with swap.options")
class InitTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        file = Path(os.environ["DONGLE_SWAP_LINUX"])
        linux = file.read_bytes()

        with tempfile.TemporaryDirectory() as folder:
            carplay = Path(folder) / "carplay"
            emulator.compile_program("pretend_carplay.rs", carplay)

            files = pack.software(file, *[Path(os.environ[name]) for name in ["DONGLE_PAGE", "DONGLE_RADIO"]], carplay)
            good = in_flash(files)
            cls.flashes = {
                "from memory": good,
                "good": good,
                "never ready": in_flash(files | {"stuck": carplay}),
                "never ready again": in_flash(files | {"stuck-later": carplay}),
                "restarts": in_flash(files | {"restarts": carplay}),
            }

        # What the loader leaves in START and FOUND, and the last start in COUNTED. The other copy hung in its first try
        words = {
            "from memory": (0, 0, 0),
            "good": (A | FIRST_TRY, B | FIRST_TRY, B | FIRST_TRY),
            # Before it could count that
            "never ready": (A | FIRST_TRY, B | FIRST_TRY, 0),
            "never ready again": (A | FIRST_TRY, 0, 0),
            "restarts": (A | FIRST_TRY, 0, 0),
        }
        with ThreadPoolExecutor() as pool:
            running = {name: pool.submit(emulator.start, linux, there={
                install.START: struct.pack("<2I", *words[name][:2]),
                COUNTED: struct.pack("<I", words[name][2]),
                TICKS: struct.pack("<I", 385 * 24000),
                emulator.FLASH: cls.flashes[name],
                memory.LOG: memory.LOG_HEADER.pack(memory.LOG_MARK, len(CRASHED), len(CRASHED)) + CRASHED,
            }) for name in cls.flashes}
        cls.starts = {name: start.result() for name, start in running.items()}

    def in_part(self, name, part):
        start, size = flash.LAYOUT[part]

        return self.starts[name].there[emulator.FLASH][start:start + size]

    def test_a_good_start(self):
        start = self.starts["good"]
        log = records.log(self.in_part("good", "log"))

        # Its count is back at 0, and CarPlay ran. The other one's is as it was, since it counted its last start itself
        self.assertEqual(records.copies(self.in_part("good", "records")), [(*NEW[:4], 0, 1), OLD])
        self.assertEqual([start.registers[place] for place in [install.START, COUNTED]], [A | GOOD, 0])
        self.assertTrue(log.startswith(
            "1 0 version 2 from files-a, after 1 failed starts in a row. The loader began at 385 ms. Before it, a "
            "crash, with 1 in START. The last words:\n"), log)
        self.assertRegex(log, r"""(?s)^1 \d+ Bluetooth is there
.*1 \d+ carplay is started with \["settings"\], for version 2
.*1 \d+ as CarPlay begins: the log has both lines: \[false, false\], and the lights are 1+
.*1 \d+ while CarPlay runs: the log has both lines: \[true, false\], and the lights are 0+
.*1 \d+ after it: the log has both lines: \[true, true\], and the lights are 0+
.*1 \d+ carplay ended with exit status: 0\n""".replace("^1", "\n1"))
        # When it's ready, when CarPlay runs, behind the timings, and after CarPlay. The emulator has no sensor
        self.assertEqual(len(re.findall(r"\n1 \d+ cpu +[\d ]+, MemAvailable: +\d+ kB, heat: \n", log)), 4)
        # The drivers are there already when it's started again. The second end in a row restarts the dongle, not into
        # recovery. What was said last is only sure to be in Linux's kept log, where the next start finds it
        self.assertRegex(emulator.log(start), "(?s)" + ".*".join([
            "Bluetooth is there", "Bluetooth is there", "carplay is started again", "the dongle restarts"]))
        self.assertEqual(test_start.ending(start), (0, 0))

    def test_one_from_memory_writes_nothing(self):
        start = self.starts["from memory"]

        self.assertIn("the loader didn't start this Linux", emulator.log(start))
        self.assertEqual(start.there[emulator.FLASH], self.flashes["from memory"])
        self.assertEqual(test_start.ending(start), test_start.IN_RECOVERY)
        # Linux restarts by itself. The watchdog would take 16
        self.assertLess(start.seconds, 16)

    def test_one_that_carplay_restarts(self):
        # What was said while CarPlay ran is in the flash by then
        start = self.starts["restarts"]

        self.assertIn("the phone with <address> is here", records.log(self.in_part("restarts", "log")))
        self.assertNotIn("carplay is started again", emulator.log(start))
        self.assertEqual(start.registers[install.START], A | PLANNED)
        self.assertEqual(test_start.ending(start), (0, 0))

    def test_one_that_never_gets_ready(self):
        start = self.starts["never ready"]
        log = records.log(self.in_part("never ready", "log"))

        self.assertEqual(records.copies(self.in_part("never ready", "records")), [(*NEW[:4], 2, 0), (*OLD[:4], 1, 1)])
        self.assertEqual([start.registers[place] for place in [install.START, COUNTED]], [A | FIRST_TRY] * 2)
        self.assertIn("a crash, with 1 in START. The last words:\n", log)
        self.assertIn("wlan0: STA <address> is here", log)
        self.assertIn("the dongle restarts", emulator.log(start))
        self.assertEqual(test_start.ending(start), test_start.IN_RECOVERY)

    def test_one_that_never_gets_ready_again(self):
        start = self.starts["never ready again"]

        self.assertRegex(emulator.log(start), "(?s)carplay is started again.*the dongle restarts")
        self.assertEqual(test_start.ending(start), (0, 0))


def in_flash(files):
    # With nothing but what `init` needs
    parts = {
        "files-a": pack.pack(files),
        "records": records.write_copies(NEW, OLD),
    }
    data = bytearray(b"\xff" * flash.SIZE)
    for name, part in parts.items():
        start, _ = flash.LAYOUT[name]
        data[start:start + len(part)] = part

    return bytes(data)
