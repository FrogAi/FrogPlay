# A drive with the pretend Lexus at the other end of the dongle's USB port, and a film and a song in place of what an
# iPhone shows and plays. It needs what tests/linux/dongle.py says, Zig 0.17.1 on the PATH, and the path of a Linux with
# tests/linux/swap.options in DONGLE_SWAP_LINUX
import json
import os
import tempfile
import unittest

from pathlib import Path

from tests.carplay import carplay, iphone_picture, lexus_by_usb, test_drive
from tests.linux import dongle, emulator
from tools.launcher import build

FILM = 5  # Seconds. Chosen, since the dongle's memory holds it three times
LIMIT = 60  # Seconds, as start_drive.rs has it


class DongleDriveTest(unittest.TestCase):
    def test_a_film_and_a_song(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        film = folder / "film.h264"
        test_drive.make_film(film, FILM, "1280x480")
        song = folder / "song.aac"
        test_drive.make_song(song, FILM)

        cars = []
        log = emulator.log(dongle.start(
            Path(os.environ["DONGLE_SWAP_LINUX"]), "start_drive.rs", "",
            {"/drive": carplay.drives("--release", "--target", build.DONGLE), "/film/film.h264": film,
             "/film/song.aac": song},
            LIMIT, lambda: cars.append(
                lexus_by_usb.drive(test_drive.INFO, folder / "kept", f"1.6 picture\n{FILM + 4} leave\n"))))
        print(log)

        [car] = cars
        self.assertEqual(car.returncode, 0, car.stderr)
        self.assertIn("the drive ends with exit status: 0", log)
        self.assertEqual(test_drive.pictures(folder / "kept" / "picture-1.h264"), test_drive.pictures(film))
        test_drive.check_song(self, folder, 0, FILM - 2, FILM)
        lines = [json.loads(line) for line in (folder / "kept" / "session.jsonl").read_text().splitlines()]
        [end] = [line for line in lines if line["what"] == "picture ended"]
        self.assertLess(end["late"], iphone_picture.LATE)
        [end] = [line for line in lines if line["what"] == "sound ended"]
        self.assertEqual((end["lost"], end["over"], end["ran_dry"]), (0, 0, 0))


if __name__ == "__main__":
    unittest.main()
