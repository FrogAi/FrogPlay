# Who has the screen (1) and the main sound (2): the phone (1) or the car (2)

import pathlib
import plistlib
import unittest

from tests.lexus import modes, phone


class Modes(unittest.TestCase):
    def setUp(self):
        self.mistakes = []
        self.modes = modes.Modes(
            plistlib.loads(pathlib.Path(__file__).with_name("info.plist").read_bytes()), self.mistakes.append)

    def hear(self, screen, sound, speech=0):
        self.modes.hear(phone.modes_changed(screen, screen, sound, sound, 0, speech, 0)["params"])

    def settle(self, resource, screen, sound):
        self.modes.settle([resource], {
            "params": phone.modes_changed(screen, screen, sound, sound, 0, 0, 0)["params"],
            "status": 0,
        })

    def test_car_gives(self):
        given = self.modes.give(modes.SCREEN)
        self.assertEqual(self.modes.owners, {1: 2, 2: 2})

        self.settle(given, 1, 2)
        self.assertEqual((self.modes.owners, self.mistakes), ({1: 1, 2: 2}, []))

    def test_car_takes_after_the_phone(self):
        self.hear(2, 1)
        self.settle(self.modes.take(modes.SOUND, modes.TAKE), 2, 2)

        self.assertEqual((self.modes.owners, self.mistakes), ({1: 2, 2: 2}, []))

    def test_needs(self):
        siri = {
            "audioType": "speechRecognition",
            "type": 100,
        }

        self.hear(2, 1)
        self.modes.need(siri)
        self.assertEqual(self.mistakes, ["The phone opened Siri's sound without saying that it speaks"])

        self.hear(2, 1, 1)
        self.modes.need(siri)
        self.assertEqual(len(self.mistakes), 1)

    def test_phone_heeds_nothing(self):
        for answer, mistake in [
                (b"", "The phone answered changeModes with b''"),
                ({"status": 1}, "The phone answered changeModes with {'status': 1}"),
                ({"params": phone.modes_changed(2, 2, 1, 1, 0, 0, 0)["params"], "status": 0},
                 "The car took the main sound, and the phone still has it")]:
            with self.subTest(answer):
                self.mistakes.clear()
                self.modes.settle([self.modes.take(modes.SOUND, modes.TAKE)], answer)

                self.assertEqual(self.mistakes, [mistake])

    def test_phone_keeps_to_the_old_state(self):
        self.modes.give(modes.SCREEN)
        self.hear(1, 2)
        self.assertEqual(self.mistakes, [])

        self.modes.take(modes.SCREEN, modes.TAKE)
        self.hear(1, 2)
        self.assertEqual(self.mistakes, ["The phone says that it has the screen, which the car hasn't given"])

    def test_phone_takes_the_screen_back(self):
        self.settle(self.modes.take(modes.SCREEN, modes.TAKE), 2, 2)
        self.hear(1, 2)

        self.assertEqual((self.modes.owners, self.mistakes), ({1: 1, 2: 2}, []))
