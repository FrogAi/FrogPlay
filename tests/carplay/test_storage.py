# Starts the real carplay in the emulator, the way tests/carplay/carplay.py does on the dongle. It has no radio and no
# Apple chip there, so it ends soon, but before that it has opened its storage
import os
import unittest

from pathlib import Path

from tests.carplay import carplay
from tests.linux import emulator
from tools.recovery import records

# The emulator's Linux has its first random numbers less than two seconds after its drivers, so with room (chosen)
SECONDS = 10

# What an iPhone gave when it paired, made up, and one of the things that carplay makes
THERE = {"country": b"US", "iphone": bytes(range(23)), "serial": b"1" * 40}
MADE = {"id": 36, "key": 32, "password": 24}


@unittest.skipUnless("DONGLE_SWAP_LINUX" in os.environ, "DONGLE_SWAP_LINUX has to name a linux.bin with swap.options")
class StorageTest(unittest.TestCase):
    def test_carplay_makes_only_what_is_missing(self):
        linux, files, arguments, storage = carplay.prepared(SECONDS, THERE)
        programs = emulator.programs(linux, "start_carplay.rs", files)

        start = emulator.start(linux.read_bytes(), programs, arguments, {carplay.STORAGE: storage})
        kept = records.settings(start.there[carplay.STORAGE])

        made = {name: len(value) for name, value in kept.items() - THERE.items()}
        self.assertEqual(made, MADE, emulator.log(start))
        self.assertLessEqual(THERE.items(), kept.items())


if __name__ == "__main__":
    unittest.main()
