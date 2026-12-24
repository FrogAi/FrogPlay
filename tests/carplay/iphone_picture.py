# Has the iPhone show its CarPlay on the pretend Lexus of tests/lexus for ten minutes, with a finger that moves on its
# touchpad, and looks at whether the pictures all came, and in time, and whether any sound had a gap. Someone has to
# play a song on the iPhone meanwhile. It needs what iphone_joins.py does, with an iPhone that has paired already, and
# in DONGLE_DRIVE a folder that isn't there yet, outside the repository, where all of it is kept. DONGLE_MOVES can name
# other moves, from below: a press does whatever the screen has there. The first film shows where the car's icon is, and
# then a second run with the moves that lead to it and a press shows whether that reaches the dongle
import json
import os
import re
import subprocess
import unittest

from pathlib import Path

from tests.carplay import carplay, lexus_by_usb

MOVES = os.environ.get("DONGLE_MOVES", "right right left left").split()

# Seconds: so long the pictures have to come, when the car leaves, and how long carplay goes on. An iPhone that comes
# late has 60 of them for that
FILM = 600
LEAVES = 660
SECONDS = 700
# The longest a picture may take (chosen)
LATE = 0.5
# Packets of a song, which have 1,024 samples each. It has to play for half the film (chosen)
SONG = FILM / 2 * 48000 / 1024

# When the hand begins, with the car's screen given to CarPlay before that
BEGINS = 2
# On the touchpad a finger moves from the middle to these places, from 0 to 255, in so many reports, with so many
# seconds between them, and then a pause (chosen)
SWIPES = {"down": (128, 228), "left": (28, 128), "right": (228, 128), "up": (128, 28)}
MIDDLE = (128, 128)
STEPS = 8
STEP = 0.015
PAUSE = 0.7


class IphonePictureTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        settings = Path(os.environ["DONGLE_SETTINGS"])
        cls.folder = Path(os.environ["DONGLE_DRIVE"])

        def car():
            cls.car = lexus_by_usb.drive(settings / "car", cls.folder, script())

        cls.log = carplay.run(SECONDS, settings, car)
        cls.lines = [json.loads(line) for line in (cls.folder / "session.jsonl").read_text().splitlines()]

    def test_goes_on_without_bluetooth(self):
        # The iPhone still asks where the car is, and the car answers, long after its Bluetooth is gone
        _, _, after = self.log.partition("Bluetooth ends")
        self.assertIn("the iPhone is disconnected", after)

        late = {line["what"] for line in self.lines if line["time"] > FILM}
        self.assertLessEqual({"FFFA", "FFFB"}, late)

    def test_needs_neither_a_new_pairing_nor_fairplay(self):
        self.assertIn("the iPhone is signed in for CarPlay", self.log)
        self.assertNotIn("paired for CarPlay", self.log)
        self.assertNotIn("/fp-setup", self.log)

    @unittest.skipUnless("press" in MOVES, "DONGLE_MOVES has no press on the car's icon")
    def test_a_press_on_the_cars_icon_reaches_the_dongle(self):
        self.assertIn("the iPhone says requestUI", self.log)

    def test_pictures_come_for_ten_minutes(self):
        [begin] = [line["time"] for line in self.lines if line["what"] == "picture"]
        [end] = [line for line in self.lines if line["what"] == "picture ended"]

        self.assertIn(f"carplay ran for {SECONDS} seconds", self.log)
        self.assertGreaterEqual(end["time"] - begin, FILM)
        self.assertLess(end["late"], LATE)
        self.assertEqual(damage(self.folder / "picture-1.h264"), [])

    def test_sounds_have_no_gap(self):
        # From the iPhone to the dongle, where each runs dry once when it ends, and from there to the car
        said = re.findall(
            r"a sound ends: (\d+) packets came, \d+ .* again, (\d+) never came, (\d+) were broken. It ran dry (\d+)",
            self.log)
        sounds = [[int(number) for number in sound] for sound in said]
        ends = [line for line in self.lines if line["what"] == "sound ended"]

        self.assertGreater(max(came for came, *_ in sounds), SONG)
        self.assertEqual([sound for sound in sounds if sound[1:3] != [0, 0] or sound[3] > 1], [])
        self.assertEqual([(end["lost"], end["over"], end["ran_dry"]) for end in ends], [(0, 0, 0)] * len(ends))

    def test_the_car_finds_no_mistake(self):
        self.assertEqual(self.car.returncode, 0, self.car.stderr)


def damage(film):
    # What ffmpeg finds wrong with it. A picture that's missing it only mentions among all else, and hides
    said = subprocess.run(
        ["ffmpeg", "-v", "level+debug", "-i", film, "-f", "null", "-"], stderr=subprocess.PIPE, text=True).stderr

    return [line for line in said.splitlines() if "[error]" in line or "Frame num gap" in line]


def script():
    lines = []
    seconds = BEGINS
    while seconds < LEAVES:
        for move in MOVES:
            if move not in SWIPES:
                lines.append(f"{seconds:.3f} {move}")
                seconds += PAUSE
                continue

            for step in range(STEPS + 1):
                x, y = (start + (end - start) * step // STEPS for start, end in zip(MIDDLE, SWIPES[move]))
                lines.append(f"{seconds:.3f} touch {x} {y}")
                seconds += STEP
            lines.append(f"{seconds:.3f} lift")
            seconds += PAUSE

    # Behind the car's own wish for its screen, 1.27 s after the start (tests/lexus/hands.py)
    return "\n".join(["1.6 picture", *lines, f"{seconds:.3f} leave"])


if __name__ == "__main__":
    unittest.main()
