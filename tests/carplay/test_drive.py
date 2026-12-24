# Drives with the pretend Lexus on this PC: the part of carplay between the cable and the hotspot, in one of its own
# tests, and an iPhone there that shows a film and plays a song. It needs root, for networks of their own
import array
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest
import wave

from pathlib import Path

from tests.carplay import carplay, iphone_picture
from tests.lexus import modes, phone

INFO = Path(phone.__file__).with_name("info.plist")
ADDRESS = "fe80::ff:fe00:2"  # What Linux makes of the device's own
LIMIT = 60  # Seconds. Chosen

# A song's samples a second, with two channels, how many are in one packet to the dongle, and in one to the car
RATE = 48000
PACKED = 2 * 1024
SAMPLES = 2 * 352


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
            self.assertLess(abs(end["late"]), iphone_picture.LATE)

    def drive(self, iphone, script, *options, song=""):
        (self.folder / "script").write_text(script)

        dongle = subprocess.Popen(
            ["unshare", "--net", "sh", "-c", 'ip link set lo up && exec "$0" "$@"', self.program, "--exact",
             "--ignored", "--nocapture", "drive::a_drive"],
            env={**os.environ, "DRIVE": str(self.folder), "IPHONE": iphone, "SONG": song}, stderr=subprocess.STDOUT,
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

        self.lines = [json.loads(line) for line in (self.folder / "kept" / "session.jsonl").read_text().splitlines()]
        self.assertEqual((car.returncode, dongle.returncode), (0, 0), f"{car.stderr}\n{log}")

        return log

    def ends(self, kind):
        return [number for number, line in enumerate(self.lines) if line["what"] == f"{kind} ended"]

    def last_gives_sound(self, owner):
        # When the iPhone last said that it's the owner's
        return [line["time"] for line in self.lines
                if line["what"] == "POST /command" and line["body"]["type"] == "modesChanged"
                and line["body"]["params"]["resources"][1]["entity"] == owner][-1]

    def test_a_film(self):
        self.drive("0", "1.4 picture\n2.8 press\n3 leave\n")

        self.check_films((60, 60))

    def test_a_film_at_once(self):
        self.drive("0", "2 leave\n", "--at-once", "--early", ADDRESS, "60000")

        self.check_films((60, 60))

    def test_a_film_without_a_song(self):
        # The iPhone leaves first, and the car must not hear of a sound that it never had
        self.drive("0 3", "1.4 picture\n3.5 leave\n")

        self.check_films((60, 60))

    def test_a_missing_picture_is_noticed(self):
        # By what looks at the real iPhone's film, which there's no other copy of
        film = self.folder / "film.h264"
        units = film.read_bytes().split(b"\0\0\1")
        self.assertEqual(iphone_picture.damage(film), [])

        film.write_bytes(b"\0\0\1".join(units[:9] + units[10:]))
        self.assertNotEqual(iphone_picture.damage(film), [])

    def test_a_pause(self):
        make_song(self.folder / "song.aac", 6)

        self.drive("0", "1.4 picture\n4.5 leave\n", song="0.3 1.65 2.3 3.8")

        # The first part ends between two bursts, so it had four of them
        check_song(self, self.folder, 0, 0.65, 1.05)
        check_song(self, self.folder, 4 * 18, 0.8, 1.2, number=2)
        # The iPhone gave the sound away, so the car got it back at once and not a second later
        end, _ = self.ends("sound")
        self.assertLess(self.lines[end]["time"] - self.last_gives_sound(modes.CAR), 0.2)

    def test_a_refused_sound(self):
        make_song(self.folder / "song.aac", 6)

        log = self.drive("0", "1.4 picture\n4.5 leave\n", "--refuses-sound", song="0.3 1.65 1.65 3.15")

        self.assertIn("the car answers 453", log)
        self.check_films((60, 60))
        check_song(self, self.folder, 4 * 18, 0.8, 1.2)

    def test_a_skip(self):
        make_song(self.folder / "song.aac", 6)

        self.drive("0", "1.4 picture\n4.5 leave\n", song="0.3 1.65 1.65 3.15")

        check_song(self, self.folder, 0, 0.65, 1.05)
        begin, _ = check_song(self, self.folder, 4 * 18, 1, 1.4)
        # One stream has both, and it's heard within half a second. The Lexus itself takes 35 ms until then
        self.assertEqual(len(self.ends("sound")), 1)
        opened = next(line["time"] for line in self.lines
                      if line["what"] == "answer to SETUP /" and line["body"]["streams"][0]["type"] == 100)
        self.assertLess(opened + 0.032 + begin - self.last_gives_sound(modes.PHONE), 0.5 - 0.035)

    def test_a_song(self):
        make_song(self.folder / "song.aac", 4)

        log = self.drive("0", "1.4 picture\n5 leave\n", song="0.3 3.3")

        self.check_films((60, 60))
        # The car takes half a second to open its stream, and is given a bit of it ahead of time
        check_song(self, self.folder, 0, 2.3, 2.7)
        self.assertRegex(log, r"[1-9]\d* were asked for again, 0 never came, 0 were broken. It ran dry 0 times")
        [end] = self.ends("sound")
        end = self.lines[end]
        self.assertEqual((end["lost"], end["over"], end["ran_dry"]), (0, 0, 0))
        # The iPhone kept the sound, so the car's stream went on for a second
        self.assertLess(end["time"], self.lines[-1]["time"] - 0.3)
        self.assertGreater(end["packets"] * SAMPLES / 2 / RATE, 3.4)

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
        make_song(self.folder / "song.aac", 4)

        self.drive("1 2 2.5", "4.3 leave\n", "--at-once", song="0.1 9")

        self.check_films((40, 60), (60, 60))
        check_song(self, self.folder, 0, 0.9, 1.4, number=2)
        # In between the car has its screen and its sound back
        for resource, kind in enumerate(["picture", "sound"]):
            end, *_ = self.ends(kind)
            said = next(line["body"] for line in self.lines[end:] if line["what"] == "POST /command")
            self.assertEqual(said["type"], "modesChanged")
            self.assertEqual(said["params"]["resources"][resource]["entity"], modes.CAR)

    def test_without_an_iphone(self):
        self.drive("", "1.4 picture\n1.6 take screen\n1.8 give screen\n2 leave\n")

        self.check_films()


def check_song(test, folder, packet, least, most, number=1):
    # From one packet of the song on, one of the car's streams plays it as ffmpeg unpacks it, for so many seconds. Gives
    # when it begins and ends
    song = array.array("h", subprocess.run(
        ["ffmpeg", "-v", "error", "-i", folder / "song.aac", "-f", "s16le", "-"], check=True,
        stdout=subprocess.PIPE).stdout)[packet * PACKED:]
    with wave.open(str(folder / "kept" / f"sound-{number}.wav")) as file:
        test.assertEqual((file.getframerate(), file.getnchannels()), (RATE, 2))
        sound = array.array("h", file.readframes(file.getnframes()))

    # What's unpacked first has nothing from the packet before it, so it sounds different
    begin = next(start for start in range(0, len(sound) - 2 * PACKED, SAMPLES) if all(
        abs(ours - theirs) <= 2 for ours, theirs in zip(sound[start + PACKED:start + 2 * PACKED], song[PACKED:])))
    end = next((start for start in range(begin + PACKED, len(sound), SAMPLES)
                if not any(sound[start:start + SAMPLES])), len(sound))
    test.assertEqual([place for place, (ours, theirs) in enumerate(
        zip(sound[begin + PACKED:end - SAMPLES], song[PACKED:])) if abs(ours - theirs) > 2], [])

    begin, end = [place / 2 / RATE for place in [begin, end]]
    test.assertTrue(least <= end - begin <= most, end - begin)

    return begin, end


def make_film(path, seconds, size):
    # As an iPhone sends it: 60 pictures a second, each in one unit, and only the first is a whole one. With the noise
    # it has 8 Mbit/s, near the 10 that the car's part has to carry
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        f"testsrc=duration={seconds}:rate=60:size={size},noise=alls=50:allf=t", "-b:v", "8M", "-c:v", "libx264", "-bf",
        "0", "-g", "100000", "-pix_fmt", "yuv420p", "-x264-params", "slices=1:sei=0:scenecut=0", "-bsf:v",
        "filter_units=remove_types=6", path], check=True)


def make_song(path, seconds):
    # With the 256 kbit/s that Apple Music has
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        f"aevalsrc=0.3*sin(440*2*PI*t)+0.05*random(0)|0.3*sin(554*2*PI*t)+0.05*random(1):duration={seconds}:s={RATE}",
        "-b:a", "256k", "-c:a", "aac", path], check=True)


def pictures(film):
    said = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", film, "-f", "framemd5", "-"], check=True, stdout=subprocess.PIPE, text=True)

    return [line.split(",")[-1] for line in said.stdout.splitlines() if not line.startswith("#")]


if __name__ == "__main__":
    unittest.main()
