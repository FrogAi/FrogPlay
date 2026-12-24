# Drives with the pretend Lexus on this PC: the part of carplay between the cable and the hotspot, in one of its own
# tests, and an iPhone there that shows a film. It needs root, for networks of their own
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest

from pathlib import Path

from tests.carplay import carplay, iphone_picture
from tests.lexus import modes, phone

INFO = Path(phone.__file__).with_name("info.plist")
ADDRESS = "fe80::ff:fe00:2"  # What Linux makes of the device's own
LIMIT = 60  # Seconds. Chosen


class DriveTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.program = carplay.drives()

    def setUp(self):
        self.addCleanup(phone.own_network())
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        make_film(self.folder / "film.h264", 1, "320x120")

    def check_films(self, *lengths):
        # Each is as long as said, from the beginning, and came in time
        sent = pictures(self.folder / "film.h264")
        ends = [line for line in self.lines if line["what"] == "picture ended"]

        self.assertEqual(len(ends), len(lengths))
        for number, (end, (least, most)) in enumerate(zip(ends, lengths), 1):
            kept = pictures(self.folder / "kept" / f"picture-{number}.h264")
            self.assertEqual(kept, sent[:len(kept)])
            self.assertEqual(len(kept), end["pictures"])
            self.assertTrue(least <= len(kept) <= most, len(kept))
            self.assertLess(abs(end["late"]), iphone_picture.LATE + abs(self.set_back))

    def drive(self, iphone, script, *options):
        (self.folder / "script").write_text(script)
        before = time.time() - time.monotonic()

        dongle = subprocess.Popen(
            ["unshare", "--net", "sh", "-c", 'ip link set lo up && exec "$0" "$@"', self.program, "--exact",
             "--ignored", "--nocapture", "drive::a_drive"],
            env={**os.environ, "DRIVE": str(self.folder), "IPHONE": iphone}, stderr=subprocess.STDOUT,
            stdout=subprocess.PIPE, text=True)
        self.addCleanup(dongle.kill)
        while not (self.folder / "cable").exists():
            time.sleep(0.01)
        # The car brings its network with it
        for command in ["address 02:00:00:00:00:02", f"netns {dongle.pid}"]:
            subprocess.run(["ip", "link", "set", "phone", *command.split()], check=True)
        car = subprocess.run([
            sys.executable, "-m", "tests.lexus", self.folder / "cable", "car", INFO, self.folder / "kept", "--script",
            self.folder / "script", *options], stderr=subprocess.PIPE, text=True, timeout=LIMIT)
        log, _ = dongle.communicate(timeout=LIMIT)
        # WSL does that by up to 0.7 s, twice a minute at times, and the dongle's end goes by the clock it changes
        self.set_back = before - (time.time() - time.monotonic())

        self.lines = [json.loads(line) for line in (self.folder / "kept" / "session.jsonl").read_text().splitlines()]
        self.assertEqual((car.returncode, dongle.returncode), (0, 0), f"{car.stderr}\n{log}")

        return log

    def test_a_film(self):
        self.drive("0", "1.4 picture\n2.8 press\n3 leave\n")

        self.check_films((60, 60))

    def test_a_film_at_once(self):
        self.drive("0", "2 leave\n", "--at-once", "--early", ADDRESS, "60000")

        self.check_films((60, 60))

    def test_a_missing_picture_is_noticed(self):
        # By what looks at the real iPhone's film, which there's no other copy of
        film = self.folder / "film.h264"
        units = film.read_bytes().split(b"\0\0\1")
        self.assertEqual(iphone_picture.damage(film), [])

        film.write_bytes(b"\0\0\1".join(units[:9] + units[10:]))
        self.assertNotEqual(iphone_picture.damage(film), [])

    def test_the_car_takes_its_screen_back(self):
        self.drive("0", "1.4 picture\n1.8 take screen\n2.2 picture\n3.8 leave\n")

        self.check_films((10, 40), (60, 60))

    def test_the_car_wants_its_chips_proof(self):
        log = self.drive("0", "1.4 picture\n3 leave\n", "--wants-proof")

        self.assertIn("the car wants its chip's proof first", log)
        self.check_films((60, 60))

    def test_the_icon_is_pressed_before_the_iphone_comes(self):
        self.drive("2", "1.6 picture\n3.8 leave\n")

        self.check_films((60, 60))

    def test_the_iphone_leaves_and_comes_back(self):
        self.drive("1 1.5 2", "3.8 leave\n", "--at-once")

        self.check_films((10, 40), (60, 60))
        # In between the car has its screen back
        end = next(number for number, line in enumerate(self.lines) if line["what"] == "picture ended")
        said = next(line["body"] for line in self.lines[end:] if line["what"] == "POST /command")
        self.assertEqual(said["type"], "modesChanged")
        self.assertEqual(said["params"]["resources"][0]["entity"], modes.CAR)

    def test_without_an_iphone(self):
        self.drive("", "1.4 picture\n1.6 take screen\n1.8 give screen\n2 leave\n")

        self.check_films()


def make_film(path, seconds, size):
    # As an iPhone sends it: 60 pictures a second, each in one unit, and only the first is a whole one. With the noise
    # it has 8 Mbit/s, near the 10 that the car's part has to carry
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        f"testsrc=duration={seconds}:rate=60:size={size},noise=alls=50:allf=t", "-b:v", "8M", "-c:v", "libx264", "-bf",
        "0", "-g", "100000", "-pix_fmt", "yuv420p", "-x264-params", "slices=1:sei=0:scenecut=0", "-bsf:v",
        "filter_units=remove_types=6", path], check=True)


def pictures(film):
    said = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", film, "-f", "framemd5", "-"], check=True, stdout=subprocess.PIPE, text=True)

    return [line.split(",")[-1] for line in said.stdout.splitlines() if not line.startswith("#")]


if __name__ == "__main__":
    unittest.main()
