# Has the iPhone come to the dongle's CarPlay on five starts in a row, and says how long each step took. It needs what
# tests/linux/dongle.py says, an iPhone beside the dongle, and in DONGLE_SETTINGS the path of a folder for the settings,
# outside the repository. The first time the iPhone pairs: "CarPlay Dongle" is then in its Bluetooth settings for three
# minutes. Run it twice for ten starts, five with the iPhone locked and five with it unlocked
import os
import re
import unittest

from pathlib import Path

from tests.carplay import carplay

STARTS = 5
# Behind it the iPhone isn't there, or something's wrong. Ottocast's software took 15.4 at most in the car by itself
SECONDS = 30
# So many misses in a row are one fault, and more starts would only show it again
MISSES = 3

# hostapd says "authenticated" for the first message of a device on the Wi-Fi, and "AP-STA-CONNECTED" once it's in
STEPS = [
    "the hotspot is open", "calling the iPhone", "the iPhone took the call", "the iPhone is signed in",
    "the iPhone gets the hotspot's details", ": authenticated", "AP-STA-CONNECTED", "a device asked for an address",
    "a device has its address", "the iPhone may start CarPlay", "asked for our CarPlay", "the iPhone opened CarPlay",
    "the iPhone asks"]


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
        if not cls.settings.exists():
            cls.settings.mkdir(0o700)
            carplay.new_settings(cls.settings)

        iphone = cls.settings / "iphone"
        if not iphone.exists():
            _, key = carplay.run(180, cls.settings)
            if not key:
                raise RuntimeError("No iPhone paired")
            iphone.write_bytes(key)

    def test_every_start_reaches_carplay(self):
        misses = []
        for start in range(1, STARTS + 1):
            log, _ = carplay.run(SECONDS, self.settings)
            for step, seconds in times(log).items():
                print(f"start {start}: {seconds:7.3f} s {step}")

            # One that only came the second time is a miss too
            if "the iPhone asks" not in log or "the iPhone didn't come" in log:
                misses.append(start)
            if misses[-MISSES:] == list(range(start - MISSES + 1, start + 1)):
                break

        self.assertEqual(misses, [])


if __name__ == "__main__":
    unittest.main()
