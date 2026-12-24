# Drives with the pretend Lexus on this PC: the part of carplay between the cable and the hotspot, in one of its own
# tests, and an iPhone there that shows a film, plays a song, and speaks or rings. It needs root, for networks of their
# own
import array
import io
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

# A song's samples a second, with two channels, how many are in one packet to the dongle, how many of those come at
# once, and how many samples are in one packet to the car
RATE = 48000
PACKED = 2 * 1024
BURST = 18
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

    def check_streams(self):
        # The car got each of its sounds without a gap, and never too early
        ends = [self.lines[number] for number in self.ends("sound")]
        self.assertEqual([(end["lost"], end["over"], end["ran_dry"]) for end in ends], [(0, 0, 0)] * len(ends))

        return ends

    def drive(self, iphone, script, *options, song="", speech=""):
        (self.folder / "script").write_text(script)

        dongle = subprocess.Popen(
            ["unshare", "--net", "sh", "-c", 'ip link set lo up && exec "$0" "$@"', self.program, "--exact",
             "--ignored", "--nocapture", "drive::a_drive"],
            env={**os.environ, "DRIVE": str(self.folder), "IPHONE": iphone, "SONG": song, "SPEECH": speech},
            stderr=subprocess.STDOUT, stdout=subprocess.PIPE, text=True)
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

    def test_a_direction_over_a_song(self):
        make_song(self.folder / "song.aac", 4)
        make_speech(self.folder, 16000)

        self.drive("0", "1.4 picture\n5 leave\n", song="0.3 3.3", speech="101 1.2")

        # The song goes on under it
        check_song(self, self.folder, 0, 2.3, 2.7)
        check_speech(self, self.folder, 2, 1)
        self.check_streams()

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
        check_song(self, self.folder, 4 * BURST, 0.8, 1.2, number=2)
        # The iPhone gave the sound away, so the car got it back at once and not a second later
        end, _ = self.ends("sound")
        self.assertLess(self.lines[end]["time"] - self.last_gives_sound(modes.CAR), 0.2)

    def test_a_refused_sound(self):
        make_song(self.folder / "song.aac", 6)

        # By then the first part is over, and the car must not hear of the end of what it never had
        log = self.drive("0", "1.4 picture\n4.5 leave\n", "--refuses-sound", song="0.3 0.5 1.65 3.15")

        self.assertIn("the car answers 453", log)
        self.check_films((60, 60))
        check_song(self, self.folder, BURST, 0.8, 1.2)

    def test_a_ring_behind_a_song(self):
        make_song(self.folder / "song.aac", 4)
        make_speech(self.folder, 48000)

        self.drive("0", "1.4 picture\n5 leave\n", song="0.3 1.65", speech="100 1.8")

        # It has a stream of its own, though the song's was still there
        check_song(self, self.folder, 0, 0.65, 1.05)
        check_speech(self, self.folder, 2, 2)
        self.assertEqual(len(self.check_streams()), 2)

    def test_a_ring_over_a_song(self):
        make_song(self.folder / "song.aac", 7)
        make_speech(self.folder, 48000)

        self.drive("0", "1.4 picture\n6.5 leave\n", song="0.3 5.8", speech="100 1.2")

        check_speech(self, self.folder, 2, 2)
        _, end, packet = check_song(self, self.folder, 4 * BURST, 1.2, 2.2, bursts=10, number=3)
        # The song went on without being heard, and isn't behind by more than what the car needs for a new stream
        begun, *_ = [line["time"] for line in self.lines
                     if line["what"] == "POST /command" and line["body"]["type"] == "modesChanged"
                     and line["body"]["params"]["resources"][1]["entity"] == modes.PHONE]
        *_, opened = [line["time"] for line in self.lines
                      if line["what"] == "answer to SETUP /" and line["body"]["streams"][0]["type"] == 100]
        self.assertLess(opened - begun - packet * PACKED / 2 / RATE, 0.9)

    def test_a_skip(self):
        make_song(self.folder / "song.aac", 6)

        self.drive("0", "1.4 picture\n4.5 leave\n", song="0.3 1.65 1.65 3.15")

        check_song(self, self.folder, 0, 0.65, 1.05)
        begin, *_ = check_song(self, self.folder, 4 * BURST, 1, 1.4)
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
        [end] = self.check_streams()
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


def check_song(test, folder, packet, least, most, bursts=1, number=1):
    # From one packet of the song on, or from the first one of a burst behind it, one of the car's streams plays it as
    # ffmpeg unpacks it, for so many seconds. Gives when it begins and ends, and with which packet
    song = array.array("h", subprocess.run(
        ["ffmpeg", "-v", "error", "-i", folder / "song.aac", "-f", "s16le", "-"], check=True,
        stdout=subprocess.PIPE).stdout)
    with wave.open(str(folder / "kept" / f"sound-{number}.wav")) as file:
        test.assertEqual((file.getframerate(), file.getnchannels()), (RATE, 2))
        sound = array.array("h", file.readframes(file.getnframes()))

    # What's unpacked first has nothing from the packet before it, so it sounds different
    begin, packet = next(
        (start, first) for first in range(packet, packet + bursts * BURST, BURST)
        for start in range(0, len(sound) - 2 * PACKED, SAMPLES) if all(
            abs(ours - theirs) <= 2 for ours, theirs in zip(
                sound[start + PACKED:start + 2 * PACKED], song[(first + 1) * PACKED:(first + 2) * PACKED])))
    song = song[packet * PACKED:]
    end = next((start for start in range(begin + PACKED, len(sound), SAMPLES)
                if not any(sound[start:start + SAMPLES])), len(sound))
    test.assertEqual([place for place, (ours, theirs) in enumerate(
        zip(sound[begin + PACKED:end - SAMPLES], song[PACKED:])) if abs(ours - theirs) > 2], [])

    begin, end = [place / 2 / RATE for place in [begin, end]]
    test.assertTrue(least <= end - begin <= most, end - begin)

    return begin, end, packet


def check_speech(test, folder, number, channels):
    # One of the car's streams has all of it as ffmpeg unpacks it, the same on each channel
    speech = array.array("h", subprocess.run(
        ["ffmpeg", "-v", "error", "-c:a", "libopus", "-i", folder / "speech.opus", "-f", "s16le", "-"], check=True,
        stdout=subprocess.PIPE).stdout)
    with wave.open(str(folder / "kept" / f"sound-{number}.wav")) as file:
        test.assertEqual((file.getframerate(), file.getnchannels()), (RATE, channels))
        sound = array.array("h", file.readframes(file.getnframes()))

    test.assertEqual(sound[::channels], sound[channels - 1::channels])
    sound = sound[::channels]

    # ffmpeg leaves out the first few that Opus gives, and has a decoder that counts with fractions: 8 was the most that
    # one was apart from ours
    def is_same(begin, first, last):
        return all(abs(ours - theirs) <= 10
                   for ours, theirs in zip(sound[begin + first:begin + last], speech[first:last], strict=True))

    test.assertTrue(any(is_same(begin, RATE // 2, RATE // 2 + 200) and is_same(begin, 0, len(speech))
                        for begin in range(len(sound) - len(speech))))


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


def make_speech(folder, rate):
    # A voice's pitch goes up and down. ffmpeg only gives the packets in a row, and their lengths beside them
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        f"aevalsrc=0.4*sin(2*PI*t*(300+100*sin(2*PI*2*t))):duration=1.5:s={rate}", "-c:a", "libopus",
        "-frame_duration", "20", folder / "speech.opus"], check=True)
    said = subprocess.run(
        ["ffprobe", "-v", "error", "-show_entries", "packet=size", "-of", "json", folder / "speech.opus"], check=True,
        stdout=subprocess.PIPE)
    lengths = [int(packet["size"]) for packet in json.loads(said.stdout)["packets"]]
    packets = io.BytesIO(subprocess.run(
        ["ffmpeg", "-v", "error", "-i", folder / "speech.opus", "-map", "0", "-c", "copy", "-f", "data", "-"],
        check=True, stdout=subprocess.PIPE).stdout)

    (folder / "speech").write_bytes(b"".join(
        length.to_bytes(2, "big") + packets.read(length) for length in lengths))


def pictures(film):
    said = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", film, "-f", "framemd5", "-"], check=True, stdout=subprocess.PIPE, text=True)

    return [line.split(",")[-1] for line in said.stdout.splitlines() if not line.startswith("#")]


if __name__ == "__main__":
    unittest.main()
