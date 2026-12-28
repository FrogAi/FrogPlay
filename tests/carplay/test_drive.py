# Drives with the pretend Lexus on this PC: the part of carplay between the cable and the hotspot, in one of its own
# tests, and an iPhone there that shows a film, plays a song, and speaks, rings or has a talk. It needs root, for
# networks of their own
import array
import io
import itertools
import json
import os
import plistlib
import re
import subprocess
import sys
import tempfile
import time
import unittest
import wave

from pathlib import Path

from tests.carplay import carplay, iphone_picture
from tests.lexus import accessory, airplay, iap2, modes, phone
from tests.lexus import sound as microphone

INFO = Path(phone.__file__).with_name("info.plist")
ADDRESS = "fe80::ff:fe00:2"  # What Linux makes of the device's own
LIMIT = 60  # Seconds. Chosen
PAGE = None  # In the place of a film's length

# A song's samples a second, with two channels, how many are in one packet to the dongle, how many of those come at
# once, and how many samples are in one packet to the car
RATE = 48000
PACKED = 2 * 1024
BURST = 18
SAMPLES = 2 * 352


class Drive(unittest.TestCase):
    # What there is to check in `folder`, and in the `lines` of the car's log, once a drive is over

    def check_delay(self, end, seconds):
        # Whoever talks for so many seconds is heard a fifth of a second later, when the car's sound ends at the end.
        # The Lexus itself takes 80 ms on top of that. Gives when the iPhone and the car began
        [begun, *_], [opened] = self.gives_sound(modes.PHONE), self.opens_sound()
        self.assertLess(opened + 0.032 + end - begun - seconds, 0.23)

        return begun, opened

    def check_films(self, *lengths):
        # Each is as long as said, from the beginning, and came in time, but for those with our own page
        sent = pictures(self.folder / "film.h264")
        ends = [line for line in self.lines if line["what"] == "picture ended"]

        self.assertEqual(len(ends), len(lengths))
        for number, (end, length) in enumerate(zip(ends, lengths), 1):
            film = self.folder / "kept" / f"picture-{number}.h264"
            kept = pictures(film)
            if length == PAGE:
                self.assertEqual(iphone_picture.damage(film), [])
                self.assertEqual(len(kept), end["pictures"])
                self.assertFalse(set(kept) & set(sent))
                continue
            least, most = length
            self.assertEqual(kept, sent[:len(kept)])
            self.assertEqual(len(kept), end["pictures"])
            self.assertTrue(least <= len(kept) <= most, len(kept))
            self.assertLess(abs(end["late"]), iphone_picture.LATE)

    def check_screen_stays(self):
        # Once the iPhone has the screen, the car never hears that it gave it up
        self.assertEqual(self.screens(), [modes.CAR, modes.PHONE])

    def check_streams(self):
        # The car got each of its sounds without a gap, and never too early
        ends = [self.lines[number] for number in self.ends("sound")]
        self.assertEqual([(end["lost"], end["over"], end["ran_dry"]) for end in ends], [(0, 0, 0)] * len(ends))

        return ends

    def ends(self, kind):
        return [number for number, line in enumerate(self.lines) if line["what"] == f"{kind} ended"]

    def gives_sound(self, owner):
        # Each time that the iPhone said that it's the owner's
        return [line["time"] for line in self.lines
                if line["what"] == "POST /command" and line["body"]["type"] == "modesChanged"
                and line["body"]["params"]["resources"][1]["entity"] == owner]

    def opens_sound(self):
        # Each time that the car had opened its main one
        return [line["time"] for line in self.lines
                if line["what"] == "answer to SETUP /" and line["body"]["streams"][0]["type"] == 100]

    def says(self, kind):
        # Each of the iPhone's commands of a kind
        return [line["body"] for line in self.lines
                if line["what"] == "POST /command" and line["from"] == "phone" and line["body"]["type"] == kind]

    def screens(self):
        # Who has the screen, one after the other, by all that the iPhone says and answers
        said = [(line["body"] or {}).get("params", {}) for line in self.lines
                if line["what"] in ("POST /command", "RTSP/1.0 200 OK") and line["from"] == "phone"]

        return [owner for owner, _ in itertools.groupby(
            params["resources"][0]["entity"] for params in said if "resources" in params)]


class DriveTest(Drive):
    @classmethod
    def setUpClass(cls):
        cls.program = carplay.drives()

    def setUp(self):
        self.addCleanup(phone.own_network())
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        make_film(self.folder / "film.h264", 1, "320x120")

    def drive(self, iphone, script, *options, song="", speech="", taps="", **more):
        (self.folder / "script").write_text(script)

        dongle = subprocess.Popen(
            ["unshare", "--net", "sh", "-c", 'ip link set lo up && exec "$0" "$@"', self.program, "--exact",
             "--ignored", "--nocapture", "drive::a_drive"],
            env={
                **os.environ,
                "DRIVE": str(self.folder),
                "IPHONE": iphone,
                "SONG": song,
                "SPEECH": speech,
                "TAPS": taps,
                **more,
            },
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

    def iphone(self, visit=0):
        # What the iPhone heard: the car's description, its commands, and its messages by their numbers
        heard = plistlib.loads((self.folder / f"iphone-{visit}").read_bytes())
        messages = {
            int.from_bytes(message[:2], "big"): dict(iap2.split_parts(message[2:])) for message in heard["messages"]
        }

        return heard["info"], heard["commands"], messages

    def test_a_button_ends_a_song(self):
        make_song(self.folder / "song.aac", 6)

        self.drive("0", "1.4 picture\n2.5 next\n5.3 leave\n", song="0.3 4.5")

        pressed = next(line["time"] for line in self.lines
                       if line["what"] == "POST /command" and line["body"]["type"] == "hidSendReport")
        pressed -= self.opens_sound()[0] + 0.032
        quiet, loud = next((begin, end) for begin, end in silences("-i", self.folder / "kept" / "sound-1.wav")
                           if end > pressed)
        # What the car has ahead of time is still heard
        self.assertLess(quiet - pressed, 0.15)
        # This iPhone doesn't skip, so its song is heard again
        self.assertAlmostEqual(loud - pressed, 1.2, delta=0.1)
        self.check_streams()

    def test_a_call(self):
        make_speech(self.folder, 48000)

        self.drive("0", "1.4 picture\n3 leave\n", speech="telephony 0.3")

        _, end = check_talk(self, self.folder / "kept" / "sound-1.wav", 1.1)
        self.check_streams()
        begun, opened = self.check_delay(end, 1.5)
        # What the car's microphone hears from the stream's first moment on, but for what isn't a whole packet
        check_microphone(self, self.folder / "heard-0", 48000, 1.5 - (opened - begun) - 0.06)

    def test_a_car_that_answers_nothing_more(self):
        log = self.drive("0", "", "--at-once", "--first-sound", "never", speech="telephony 0.3")

        self.assertIn("the car's turn ends: the car didn't answer in time", log)

    def test_a_car_too_slow_for_siri(self):
        make_speech(self.folder, 24000, 13)

        # One request comes after the other, so there's no picture either until the car has answered
        self.drive("0", "11.6 picture\n14.5 leave\n", "--first-sound", "late", speech="speechRecognition 0.3")

        # What's said by then is lost, and the rest is heard as if the car had been quick
        _, end = check_talk(self, self.folder / "kept" / "sound-1.wav", 1.1)
        begun, opened = self.check_delay(end, 13)
        check_microphone(self, self.folder / "heard-0", 24000, 13 - (opened - begun) - 0.06)
        self.check_films((60, 60))

    def test_a_direction_over_a_song(self):
        make_song(self.folder / "song.aac", 4)
        make_speech(self.folder, 16000)

        self.drive("0", "1.4 picture\n5 leave\n", song="0.3 3.3", speech="default 1.2")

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

        # The first part ends between two bursts, so it had three of them
        check_song(self, self.folder, 0, 0.65, 1.05)
        check_song(self, self.folder, 3 * BURST, 0.8, 1.2, number=2)
        # The iPhone gave the sound away, so the car got it back at once and not a second later
        end, _ = self.ends("sound")
        self.assertLess(self.lines[end]["time"] - self.gives_sound(modes.CAR)[-1], 0.2)

    def test_a_refused_sound(self):
        make_song(self.folder / "song.aac", 6)

        # By then the first part is over, and the car must not hear of the end of what it never had
        log = self.drive("0", "1.4 picture\n4.5 leave\n", "--first-sound", "refused", song="0.3 0.72 1.65 3.15")

        self.assertIn("the car answers 453", log)
        self.check_films((60, 60))
        check_song(self, self.folder, BURST, 0.8, 1.2)

    def test_a_ring_behind_a_song(self):
        make_song(self.folder / "song.aac", 4)
        make_speech(self.folder, 48000)

        self.drive("0", "1.4 picture\n5 leave\n", song="0.3 1.65", speech="alert 1.8")

        # It has a stream of its own, though the song's was still there
        check_song(self, self.folder, 0, 0.65, 1.05)
        check_speech(self, self.folder, 2, 2)
        self.assertEqual(len(self.check_streams()), 2)

    def test_a_ring_over_a_song(self):
        make_song(self.folder / "song.aac", 7)
        make_speech(self.folder, 48000)

        self.drive("0", "1.4 picture\n6.5 leave\n", song="0.3 5.8", speech="alert 1.2")

        check_speech(self, self.folder, 2, 2)
        _, end, packet = check_song(self, self.folder, 3 * BURST, 1.2, 2.2, bursts=10, number=3)
        # The song went on without being heard, and isn't behind by more than what the car needs for a new stream
        begun, opened = self.gives_sound(modes.PHONE)[0], self.opens_sound()[-1]
        self.assertLess(opened - begun - packet * PACKED / 2 / RATE, 0.9)

    def test_a_silent_car(self):
        # Longer than it waits for something from us (airplay.py)
        self.drive("0", "1.4 picture\n40 leave\n")

        self.check_films((60, 60))

    def test_a_skip(self):
        make_song(self.folder / "song.aac", 6)

        self.drive("0", "1.4 picture\n4.5 leave\n", song="0.3 1.65 1.65 3.15")

        check_song(self, self.folder, 0, 0.65, 1.05)
        begin, *_ = check_song(self, self.folder, 3 * BURST, 0.85, 1.25)
        # One stream has both, and it's heard within 0.58 s. The Lexus itself takes 35 ms until then
        self.assertEqual(len(self.ends("sound")), 1)
        self.assertLess(self.opens_sound()[0] + 0.032 + begin - self.gives_sound(modes.PHONE)[-1], 0.58 - 0.035)

    def test_a_song(self):
        make_song(self.folder / "song.aac", 4)

        # The car's button for that ends no song
        log = self.drive("0", "1.4 picture\n2 play\n5 leave\n", song="0.3 3.3")

        self.check_films((60, 60))
        # The car takes half a second to open its stream, and is given a bit of it ahead of time
        check_song(self, self.folder, 0, 2.3, 2.7)
        self.assertRegex(log, r"[1-9]\d* were asked for again, 0 never came, 0 were broken. It ran dry 0 times")
        [end] = self.check_streams()
        # The iPhone kept the sound, so the car's stream went on for a second
        self.assertLess(end["time"], self.lines[-1]["time"] - 0.3)
        self.assertGreater(end["packets"] * SAMPLES / 2 / RATE, 3.4)

    def test_full_access(self):
        # The iPhone hears of no limits, and the next one gets all else that's new
        self.drive("0 2.2 2.6", "1.4 picture\n1.6 limit\n1.8 night\n3.6 leave\n", FULL_ACCESS="")
        info, _, _ = self.iphone(1)
        _, commands, _ = self.iphone()

        self.assertNotIn("setLimitedUI", [command["type"] for command in commands])
        self.assertEqual((info["limitedUI"], info["nightMode"]), (False, True))

    def test_our_page(self):
        # One step to the right, and back to CarPlay
        self.drive(
            "0", "1.4 picture\n2.4 touch 60 100\n2.5 touch 130 110\n2.6 lift\n2.9 back\n4.3 leave\n", taps="1.9")
        _, commands, _ = self.iphone()

        self.check_films((10, 45), PAGE, (60, 60))
        # An empty one, and then the page in two parts, and the step
        self.assertEqual(len(set(pictures(self.folder / "kept" / "picture-2.h264"))), 4)
        self.check_screen_stays()
        # Of all the reports the iPhone only hears what's let go
        self.assertEqual(
            [command["hidReport"][0] for command in commands if command["type"] == "hidSendReport"], [0, 0])
        # The touchpad says that the page has moved, and then twice what the iPhone wants of it
        vibrates = [said["params"]["uuid"] for said in self.says("performHapticFeedback")]
        self.assertEqual((vibrates[0], len(vibrates)), ("touchpad", 3))

    def test_our_page_after_siri(self):
        # The iPhone borrows its screen for that, and has the touchpad for as long
        self.drive("0", "1.4 picture\n2.8 press\n3.6 back\n5.2 leave\n", LOAN="2.4 3", taps="1.9")
        _, commands, _ = self.iphone()

        self.check_films((10, 45), PAGE, (20, 40), PAGE, (60, 60))
        self.check_screen_stays()
        self.assertEqual(
            [command["hidReport"][0] for command in commands if command["type"] == "hidSendReport"], [1, 0, 0])

    def test_our_page_after_siri_opened_something(self):
        self.drive("0", "1.4 picture\n3.2 take screen\n4.2 leave\n", KEEPS_LOAN="", LOAN="2.4 2.8", taps="1.9")
        _, commands, _ = self.iphone()

        self.check_films((10, 45), PAGE, (20, 60))
        # The car takes its screen at the start and at the end, and in between our icon wants it
        self.assertEqual([command["type"] for command in commands].count("changeModes"), 3)

    def test_our_page_in_a_call(self):
        # For that the iPhone takes its screen for good, and our page is gone
        self.drive("0", "1.4 picture\n3 night\n3.2 take screen\n4.2 leave\n", LOAN="2.4", taps="1.9")
        _, commands, _ = self.iphone()

        self.check_films((10, 45), PAGE, (15, 60))
        # Our own hold on the screen ends before the car's night
        self.assertEqual(
            [command["type"] for command in commands][-3:], ["changeModes", "setNightMode", "changeModes"])

    def test_our_page_in_the_iphones_stream(self):
        # The car would show its own menu between one stream and the next. In between comes Siri, over our page
        self.drive("0", "1.4 picture\n3.6 back\n5 leave\n", LOAN="2.4 3", OUR_SETTINGS="", taps="1.9")

        [end] = self.ends("picture")
        kept = pictures(self.folder / "kept" / "picture-1.h264")
        self.assertEqual(iphone_picture.damage(self.folder / "kept" / "picture-1.h264"), [])
        self.assertEqual(len(kept), self.lines[end]["pictures"])
        # The film has ten pictures, and our page three
        film, page = kept[:10], kept[10:13]
        self.assertEqual(len({*film, *page}), 13)
        self.assertEqual(kept, [*film, *page, *film, *page, *film])

    def test_our_page_leads_to_the_cars_own(self):
        self.drive("0", "1.4 picture\n2.4 press\n3 picture\n4.2 leave\n", taps="1.9")

        self.check_films((10, 45), PAGE, (60, 60))
        # In the words that the iPhone has for it
        self.assertEqual(self.says("requestUI"), [{"params": {}, "type": "requestUI"}])

    def test_our_page_switches_full_access(self):
        # The car limits what the iPhone may show, before that and while it's on. Two steps to the right are to it
        self.drive("0", (
            "1.4 picture\n1.6 limit\n2.4 touch 10 100\n2.5 touch 80 100\n2.6 touch 200 100\n2.7 lift\n2.8 press\n"
            "3 limit\n3.2 press\n4 leave\n"), taps="1.9")
        _, commands, _ = self.iphone()

        limits = [command["params"]["limitedUI"] for command in commands if command["type"] == "setLimitedUI"]
        self.assertEqual(limits, [True, False, True])

    def test_our_page_when_the_car_takes_its_screen(self):
        self.drive("0", "1.4 picture\n2.4 take screen\n2.8 picture\n4 leave\n", taps="1.9")

        self.check_films((10, 45), PAGE, (60, 60))
        self.assertEqual(self.screens(), [modes.CAR, modes.PHONE, modes.CAR, modes.PHONE])
        self.assertEqual(self.says("requestUI"), [])

    def test_our_page_when_the_iphone_keeps_its_screen(self):
        self.drive("0", "1.4 picture\n4.2 leave\n", STUBBORN="", taps="1.9")

        self.check_films((60, 60))
        self.assertEqual(len(self.says("requestUI")), 1)

    def test_our_page_when_the_iphone_leaves(self):
        self.drive("0 2.4 2.8", "4.8 leave\n", "--at-once", taps="1")

        self.check_films((10, 60), PAGE, (10, 60), PAGE)
        # The next one hears nothing about the first one's page, but is asked for its screen itself
        _, commands, _ = self.iphone(1)
        self.assertEqual([command["type"] for command in commands].count("changeModes"), 1)

    def test_siri_five_times(self):
        make_speech(self.folder, 24000, 0.7)

        self.drive("0", "1.4 picture\n6 leave\n", speech="speechRecognition 0.3 1.3 2.3 3.3 4.3")

        self.assertEqual(len(self.check_streams()), 5)
        for number in range(5):
            check_talk(self, self.folder / "kept" / f"sound-{number + 1}.wav", 0.4)
            check_microphone(self, self.folder / f"heard-{number}", 24000, 0.3)

    def test_the_car_takes_its_screen_back(self):
        log = self.drive("0", "1.4 picture\n1.8 take screen\n2.2 picture\n3.8 leave\n")

        self.check_films((10, 40), (60, 60))
        self.assertIn("the next one begins with the chip's proof: false", log)

    def test_the_car_takes_its_screen_back_ten_times(self):
        turns = "".join(f"{1.4 + turn} picture\n{1.8 + turn} take screen\n" for turn in range(10))

        self.drive("0", f"{turns}11.4 picture\n13 leave\n")

        self.check_films(*[(10, 40)] * 10, (60, 60))

    def test_the_car_wants_its_chips_proof(self):
        log = self.drive("0", "1.4 picture\n3 leave\n", "--wants-proof", "at-once")

        self.assertIn("the car wants its chip's proof first", log)
        self.assertIn("the next one begins with the chip's proof: true", log)
        self.check_films((60, 60))

    def test_the_car_wants_its_chips_proof_later(self):
        log = self.drive("0", "3 leave\n", "--wants-proof", "later")

        self.assertIn("the car refuses CarPlay", log)
        self.assertIn("the next one begins with the chip's proof: true", log)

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
        # And the second time the iPhone hears again what the car wants to know
        for visit in range(2):
            self.assertLessEqual({0x4154, 0x5000}, self.iphone(visit)[2].keys())

    def test_the_iphone_leaves_without_a_goodbye(self):
        self.drive("0 2 14.5", "17 leave\n", "--at-once", WIFI="12")

        self.check_films((40, 60), (60, 60))
        end, *_ = self.ends("picture")
        # It left after 2 s and counts as gone 10 later. Without that, the car had its screen back after 15.8
        self.assertLess(self.lines[end]["time"], 14)
        said = next(line["body"] for line in self.lines[end:] if line["what"] == "POST /command")
        self.assertEqual((said["type"], said["params"]["resources"][0]["entity"]), ("modesChanged", modes.CAR))

    def test_timings(self):
        make_song(self.folder / "song.aac", 4)
        make_speech(self.folder, 16000)

        # During the film nobody can tell which picture answers a press or a swipe. Behind it a press changes nothing,
        # and our page answers a swipe. There a button for songs changes nothing, and a press switches full access on
        log = self.drive("0", (
            "1.4 picture\n2 press\n2.2 touch 10 100\n2.3 touch 80 100\n2.4 lift\n2.65 press\n2.8 touch 10 100\n"
            "2.9 touch 80 100\n3 lift\n3.8 touch 10 100\n3.9 touch 80 100\n4 touch 200 100\n4.1 lift\n4.2 next\n"
            "4.8 press\n5.6 leave\n"), song="0.3 3.3", speech="default 1.2", taps="3.1")

        timings = {}
        [line] = re.findall("^timings: (.*)", log, re.MULTILINE)
        for name, count, times in re.findall(r"([^,]+?) (\d+): ([^,]+)", line):
            timings[name.strip()] = int(count), [float(time) for time in times.split()]

        self.assertEqual(timings.keys(), {
            "KB left for car", "Wi-Fi", "car answers", "car closes", "car opens screen", "car opens sound",
            "iPhone answers", "music late", "picture late", "picture over Wi-Fi", "press", "sound to car late",
            "speech late", "swipe", "vibration"})
        self.assertAlmostEqual(timings["car opens sound"][1][0], 1000 * airplay.SOUND_AFTER, delta=50)
        self.assertGreater(timings["music late"][1][2], 1000 * BURST * PACKED / 2 / RATE - 50)
        self.assertEqual(timings["picture over Wi-Fi"][0], 60)
        self.assertEqual([timings[name][0] for name in ["press", "swipe", "vibration"]], [1, 1, 2])
        self.assertLess(timings["press"][1][0], 500)
        [slow] = re.findall(r"^slow: swipe (\d+)$", log, re.MULTILINE)
        self.assertAlmostEqual(float(slow), timings["swipe"][1][0], delta=1)
        self.assertEqual(log.count("touchpad: Press"), 3)

    def test_what_else_the_car_says(self):
        # All of its buttons and the touchpad, Siri, and that it's night
        self.drive("0", (
            "1.4 picture\n1.5 touch 10 200\n1.6 touch 250 20\n1.7 lift\n1.8 press\n2 back\n2.2 play\n2.4 pause\n"
            "2.6 next\n2.8 previous\n3 siri\n3.2 night\n3.3 limit\n3.5 leave\n"))
        info, commands, messages = self.iphone()
        said = [line["body"] for line in self.lines if line["what"] == "POST /command" and line["from"] == "car"]
        heard = json.loads(json.dumps(
            [command for command in commands if command["type"] != "iAPSendMessage"], default=bytes.hex))
        answers = {line["what"]: line for line in self.lines if line["from"] == "phone"}

        # Each goes to the iPhone as it is
        self.assertEqual(heard, said)

        # Each touch and each button vibrates, and the iPhone knows that the touchpad can
        self.assertEqual(info["vehicleInformation"], plistlib.loads(INFO.read_bytes())["vehicleInformation"])
        reports = [command["uuid"] for command in said if command["type"] == "hidSendReport"]
        vibrations = [line["body"]["params"]["uuid"] for line in self.lines
                      if line["what"] == "POST /command" and line["body"]["type"] == "performHapticFeedback"]
        self.assertEqual(vibrations, reports)

        # The car has a line with its speed, but isn't asked for it
        self.assertEqual(messages[0xFFFB], {0: accessory.text(accessory.PLACES[1])})
        self.assertEqual(answers["FFFA"]["body"], iap2.part(1).hex())
        self.assertIn(iap2.part(1, b"Song\0").hex(), answers["5001"]["body"])

    def test_without_an_iphone(self):
        self.drive("", "1.4 picture\n1.6 take screen\n1.8 give screen\n2 leave\n")

        self.check_films()


def check_microphone(test, path, rate, least):
    # The iPhone hears the tone that the car's microphone does, for so many seconds at the least
    test.assertEqual(silences("-f", "s16le", "-ar", str(rate), "-ac", "1", "-i", path), [])
    sound = array.array("h", path.read_bytes())
    seconds = len(sound) / rate

    test.assertGreater(seconds, least)
    waves = sum(before < 0 <= after for before, after in zip(sound, sound[1:]))
    test.assertAlmostEqual(waves / seconds, microphone.TONE, delta=5)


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


def check_talk(test, path, least):
    # The car plays it without a gap, for so many seconds at the least, at the best rate that the Lexus has for it.
    # Gives when it begins and ends
    with wave.open(str(path)) as file:
        test.assertEqual((file.getframerate(), file.getnchannels()), (24000, 1))
        end = file.getnframes() / 24000

    quiet = silences("-i", path)
    if quiet[:1] and quiet[0][0] <= 0:
        _, begin = quiet.pop(0)
    else:
        begin = 0
    if quiet[-1:] and quiet[-1][1] > end - 0.001:
        end, _ = quiet.pop()
    test.assertEqual(quiet, [])
    test.assertGreater(end - begin, least)

    return begin, end


def make_film(path, seconds, size):
    # As an iPhone sends it: 60 pictures a second, each in one unit, and only the first is a whole one. With the noise
    # it has 9 Mbit/s, near the 10 that the car's part has to carry. Without a small buffer (chosen) it would begin
    # with 80, and how high an iPhone's goes isn't known
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        f"testsrc=duration={seconds}:rate=60:size={size},noise=alls=50:allf=t", "-b:v", "10M", "-maxrate", "10M",
        "-bufsize", "1M", "-c:v", "libx264", "-bf", "0", "-g", "100000", "-pix_fmt", "yuv420p", "-x264-params",
        "slices=1:sei=0:scenecut=0", "-bsf:v", "filter_units=remove_types=6", path], check=True)


def make_song(path, seconds):
    # With the 256 kbit/s that Apple Music has
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        f"aevalsrc=0.3*sin(440*2*PI*t)+0.05*random(0)|0.3*sin(554*2*PI*t)+0.05*random(1):duration={seconds}:s={RATE}",
        "-b:a", "256k", "-c:a", "aac", path], check=True)


def make_speech(folder, rate, seconds=1.5):
    # A voice's pitch goes up and down, here from 200 to 400 Hz. ffmpeg only gives the packets in a row, and their
    # lengths beside them
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        f"aevalsrc=0.4*sin(600*PI*t-50*cos(4*PI*t)):duration={seconds}:s={rate}", "-c:a", "libopus",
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


def silences(*sound):
    # When each silence of 20 ms or more begins and ends
    said = subprocess.run(
        ["ffmpeg", "-nostats", *sound, "-af", "silencedetect=n=-40dB:d=0.02", "-f", "null", "-"], check=True,
        stderr=subprocess.PIPE, text=True)

    return [(float(begin), float(end))
            for begin, end in re.findall(r"silence_start: (\S+).*?silence_end: (\S+)", said.stderr, re.DOTALL)]
