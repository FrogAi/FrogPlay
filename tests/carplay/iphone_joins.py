# Has the iPhone come to the dongle's CarPlay on five starts in a row, with the pretend Lexus of tests/lexus as the car,
# and says how long each step took. It needs what tests/carplay/carplay.py says for that, an iPhone beside the dongle,
# and in DONGLE_SETTINGS the path of a folder for the settings,
# outside the repository, with `serial` in it as tests/linux/dongle_swap.py says, and what a car says about itself as
# `car`. The first time the iPhone pairs: "CarPlay Dongle" is then in its Bluetooth settings for three minutes. Run
# it twice for ten starts, five with the iPhone locked and five with it unlocked
import os
import re
import tempfile
import unittest

from pathlib import Path

from tests.carplay import carplay, lexus_by_usb

STARTS = 5
# Behind it the iPhone isn't there, or something's wrong. Ottocast's software took 15.4 at most in the car by itself
SECONDS = 30
# So many misses in a row are one fault, and more starts would only show it again
MISSES = 3

# hostapd says "authenticated" for the first message of a device on the Wi-Fi, and "AP-STA-CONNECTED" once it's in
STEPS = [
    "the hotspot is open", "calling the iPhone", "the iPhone took the call", "the iPhone is signed in",
    "the iPhone gets the hotspot's details", ": authenticated", "AP-STA-CONNECTED", "a device asked for an address",
    "a device has its address", "the iPhone may start CarPlay", "asked for our CarPlay", "a device opened CarPlay",
    "the iPhone is signed in for CarPlay", "the iPhone asks"]


def times(log):
    # Linux puts the seconds since its start in front of each line that has them in the kept log
    found = {}
    for step in STEPS:
        if line := re.search(rf"(?m)^\[ *([0-9.]+)\] .*{re.escape(step)}", log):
            found[step] = float(line[1])

    return found


class IphoneJoinsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.settings = Path(os.environ["DONGLE_SETTINGS"])
        carplay.complete_settings(cls.settings)
        if not (cls.settings / "iphone").exists():
            cls.run_carplay(180)
        if not (cls.settings / "iphone").exists():
            raise RuntimeError("No iPhone paired")

    @classmethod
    def run_carplay(cls, seconds):
        with tempfile.TemporaryDirectory() as folder:
            log, paired = carplay.run(seconds, cls.settings, lambda: lexus_by_usb.drive(
                cls.settings / "car", Path(folder) / "kept", f"{seconds - 5} leave\n"))
        for name, value in paired.items():
            (cls.settings / name).write_bytes(value)

        return log

    def test_every_start_reaches_carplay(self):
        misses = []
        for start in range(1, STARTS + 1):
            is_known = (self.settings / "carplay").exists()
            log = self.run_carplay(SECONDS)
            for step, seconds in times(log).items():
                print(f"start {start}: {seconds:7.3f} s {step}")

            # One that only came the second time, or had to pair once more, is a miss too
            if ("the iPhone asks" not in log or "the iPhone didn't sign in" in log
                    or is_known and "paired for CarPlay" in log):
                misses.append(start)
            if misses[-MISSES:] == list(range(start - MISSES + 1, start + 1)):
                break

        self.assertEqual(misses, [])


if __name__ == "__main__":
    unittest.main()
