# Lets the car's stand-in take a film that ffmpeg made, packed the way carplay sends it
import io
import itertools
import plistlib
import struct
import subprocess
import tempfile
import unittest

from pathlib import Path

from tests.carplay import stand_in

CAR = {"hidDevices": [{"name": "SingleTouch Touchpad", "uuid": "pad"}, {"name": "Touchpad Button", "uuid": "button"}]}


def packet(kind, body, stamp=0):
    return stand_in.HEADER.pack(len(body), kind, stamp) + body


class StandInTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # One second. Each picture is in one unit, and the settings are only in front of the first
        film = subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc=duration=1:rate=30:size=320x240", "-c:v", "libx264",
            "-bf", "0", "-g", "100", "-x264-params", "slices=1:sei=0", "-bsf:v", "filter_units=remove_types=6",
            "-f", "h264", "-"], check=True, stdout=subprocess.PIPE).stdout
        units = [unit.rstrip(b"\0") for unit in film.split(b"\0\0\1")[1:]]
        first, second = ([unit for unit in units if unit[0] & 31 == kind][0] for kind in [7, 8])
        cls.pictures = [struct.pack(">I", len(unit)) + unit for unit in units if unit[0] & 31 in [1, 5]]
        cls.settings = b"".join([
            b"\1", first[1:4], b"\xff\xe1", struct.pack(">H", len(first)), first, b"\1", struct.pack(">H", len(second)),
            second])

    def taken(self, pictures, late=0):
        # As a film and its stand-in, of pictures that each came `late` seconds later than the one before
        film = io.BytesIO()
        car = stand_in.StandIn(CAR, film, [])
        car.take(packet(stand_in.SETTINGS, self.settings), 0)
        for number, picture in enumerate(pictures):
            sent = packet(stand_in.PICTURE, picture, (5 + number) << 32)
            # From any parts
            car.take(sent[:100], 0)
            car.take(sent[100:], 9 + number * (1 + late))

        return film.getvalue(), car

    def damage(self, film):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "film.h264"
            path.write_bytes(film)
            return stand_in.damage(path)

    def test_a_missing_picture_is_noticed(self):
        self.assertEqual(self.damage(self.taken(self.pictures)[0]), [])
        self.assertNotEqual(self.damage(self.taken(self.pictures[:9] + self.pictures[10:])[0]), [])

    def test_knows_how_late_pictures_come(self):
        self.assertEqual(self.taken(self.pictures)[1].late, 0)
        self.assertEqual(self.taken(self.pictures[:5], 0.25)[1].late, 1)

    def test_moves_a_finger_and_presses(self):
        car = stand_in.StandIn(CAR, None, ["left", "press"])
        commands = [command for _, command in itertools.islice(car.reports(), stand_in.STEPS + 4)]
        for command in commands:
            self.assertEqual(struct.unpack_from("<I", command)[0], len(command) - 4)
        said = [plistlib.loads(command[4:]) for command in commands]

        self.assertEqual({command["type"] for command in said}, {"hidSendReport"})
        self.assertEqual([command["uuid"] for command in said], ["pad"] * (stand_in.STEPS + 2) + ["button"] * 2)
        reports = [command["hidReport"].hex() for command in said]
        self.assertEqual([reports[0], *reports[-4:]], ["0180008000", "011c008000", "001c008000", "01", "00"])


if __name__ == "__main__":
    unittest.main()
