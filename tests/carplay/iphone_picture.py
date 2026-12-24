# Keeps the iPhone's CarPlay screen as a film for ten minutes, with a finger that moves on it, and looks at whether its
# pictures all came, and in time. It needs what iphone_joins.py does, with an iPhone that has paired already, and in
# DONGLE_FILM where the film goes, outside the repository. DONGLE_MOVES can name other moves, from stand_in.py: a press
# does whatever the screen has there. The first film shows where the car's icon is, and then a second run with the moves
# that lead to it and a press shows whether that reaches the dongle
import itertools
import os
import plistlib
import re
import unittest

from pathlib import Path

from tests.carplay import carplay, stand_in

MOVES = os.environ.get("DONGLE_MOVES", "right right left left").split()

# So long the pictures have to come, and with what's before them
FILM = 600
SECONDS = 640
# The longest a picture may take, in milliseconds, and the longest without a new one while the finger moves, in seconds
# (chosen)
LATE = 500
GAP = 5


class IphonePictureTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        settings = Path(os.environ["DONGLE_SETTINGS"])
        cls.film = Path(os.environ["DONGLE_FILM"])

        with cls.film.open("wb") as film:
            cls.car = stand_in.StandIn(plistlib.loads((settings / "car").read_bytes()), film, MOVES)
            cls.log, _ = carplay.run(SECONDS, settings, cls.car)

    @unittest.skipUnless("press" in MOVES, "DONGLE_MOVES has no press on the car's icon")
    def test_a_press_on_the_cars_icon_reaches_the_dongle(self):
        self.assertIn("the iPhone says requestUI", self.log)

    def test_goes_on_without_bluetooth(self):
        _, _, after = self.log.partition("Bluetooth ends")
        _, gone, after = after.partition("the iPhone is disconnected")

        self.assertTrue(gone)
        self.assertIn("inside CarPlay the iPhone sends message", after)
        self.assertIn("inside CarPlay the iPhone gets an answer", after)

    def test_needs_neither_a_new_pairing_nor_fairplay(self):
        self.assertIn("the iPhone is signed in for CarPlay", self.log)
        self.assertNotIn("paired for CarPlay", self.log)
        self.assertNotIn("/fp-setup", self.log)

    def test_pictures_come_for_ten_minutes(self):
        came = [came for came, _ in self.car.pictures]

        self.assertIn(f"carplay ran for {SECONDS} seconds", self.log)
        self.assertGreaterEqual(came[-1] - came[0], FILM)
        self.assertLess(max(after - before for before, after in itertools.pairwise(came)), GAP)

    def test_pictures_come_in_time(self):
        # carplay says how long after its time the quickest and the slowest picture came
        took = [int(late) for late in re.findall(r"a picture came (-?\d+) ms after its time", self.log)]

        self.assertTrue(took, "The iPhone's clock never answered")
        self.assertLess(max(took), LATE)
        # And here with the way to the PC
        self.assertLess(min(took) + self.car.late * 1000, LATE)

    def test_the_film_is_whole(self):
        self.assertEqual(stand_in.damage(self.film), [])


if __name__ == "__main__":
    unittest.main()
