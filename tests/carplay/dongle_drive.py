# Drives with the pretend Lexus at the other end of the dongle's USB port, and a film, a song and a call in place of
# what an iPhone shows and plays. They need what tests/linux/dongle.py says, Zig 0.17.1 on the PATH, and the path of a
# Linux with tests/linux/swap.options in DONGLE_SWAP_LINUX. usbipd sends the dongle's data on to WSL over TCP. Now and
# then a segment gets lost there and only comes again after 0.3 s, so a single gap that long is the PC's
import json
import os
import re
import tempfile
import unittest

from pathlib import Path

from tests.carplay import carplay, lexus_by_usb, test_drive
from tests.linux import dongle, emulator
from tools.launcher import build

FILM = 5  # Seconds. Chosen, since the dongle's memory holds it three times
LIMIT = 60  # Seconds, as start_drive.rs has it


class DongleDriveTest(test_drive.Drive):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        test_drive.make_film(self.folder / "film.h264", FILM, "1280x480")

    def drive(self, times, *files):
        (self.folder / "times").write_text(times)
        program = carplay.drives("--release", "--target", build.DONGLE)

        cars = []
        log = emulator.log(dongle.start(
            Path(os.environ["DONGLE_SWAP_LINUX"]), "start_drive.rs", "",
            {"/drive": program} | {f"/film/{name}": self.folder / name for name in ["film.h264", "times", *files]},
            LIMIT, lambda: cars.append(lexus_by_usb.drive(
                test_drive.INFO, self.folder / "kept", f"1.6 picture\n{FILM + 4} leave\n"))))
        print(log)

        [car] = cars
        self.assertEqual(car.returncode, 0, car.stderr)
        self.assertIn("the drive ends with exit status: 0", log)
        self.lines = [json.loads(line) for line in (self.folder / "kept" / "session.jsonl").read_text().splitlines()]

        return log

    def test_a_film_and_a_call(self):
        test_drive.make_speech(self.folder, 48000, FILM)

        log = self.drive("SONG=\nSPEECH=telephony 0.3\n", "speech")

        self.check_films((60 * FILM, 60 * FILM))
        self.check_streams()
        _, end = test_drive.check_talk(self, self.folder / "kept" / "sound-1.wav", FILM - 0.4)
        begun, opened = self.check_delay(end, FILM)
        # The iPhone got each packet of the car's microphone in its turn, or the drive would have ended with an error
        heard = int(re.search(r"the iPhone heard (\d+) bytes", log)[1]) / 2 / 48000
        self.assertGreater(heard, FILM - (opened - begun) - 0.06)

    def test_a_film_and_a_song(self):
        test_drive.make_song(self.folder / "song.aac", FILM)

        self.drive("SONG=0.3 5.3\n", "song.aac")

        self.check_films((60 * FILM, 60 * FILM))
        self.assertEqual(len(self.check_streams()), 1)
        test_drive.check_song(self, self.folder, 0, FILM - 2, FILM)


if __name__ == "__main__":
    unittest.main()
