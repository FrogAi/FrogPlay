# Has carplay open the dongle's hotspot, set up its Bluetooth, and call an iPhone that isn't there. It needs what
# tests/linux/dongle.py says, and `serial` as tests/linux/dongle_swap.py says
import os
import plistlib
import re
import shutil
import tempfile
import unittest

from pathlib import Path

from tests.carplay import carplay

# Of Linux's settings, a bit each (BlueZ's doc/mgmt-protocol.rst). Whether the chip has the newer encryption is its own
# matter
ANY = 1 << 11
FOUND = 1 << 3
PAIRABLE = 1 << 4
# On, open to calls, pairs without a number, and Bluetooth's older kind, which CarPlay uses
SET_UP = 1 << 0 | 1 << 1 | 1 << 6 | 1 << 7
# Room for two calls: one looks for 5.12 seconds, and then it rests for 6
SECONDS = 20


class DongleCarplayTest(unittest.TestCase):
    def assertSettings(self, log, wanted):
        settings, = re.findall(r"(?m)Bluetooth is ready, with settings (0x[0-9a-f]+)$", log)

        self.assertEqual(int(settings, 16) & ~ANY, wanted, settings)

    def run_carplay(self, iphone=None):
        with tempfile.TemporaryDirectory() as folder:
            settings = Path(folder)
            carplay.complete_settings(settings)
            (settings / "car").write_bytes(plistlib.dumps({}, fmt=plistlib.FMT_BINARY))
            shutil.copy(Path(os.environ["DONGLE_SETTINGS"]) / "serial", settings)
            if iphone:
                (settings / "iphone").write_bytes(iphone)
            log, _ = carplay.run(SECONDS, settings)

        self.assertIn(f"carplay ran for {SECONDS} seconds", log)
        return log

    def test_anyone_may_pair_without_an_iphone(self):
        log = self.run_carplay()

        self.assertSettings(log, SET_UP | FOUND | PAIRABLE)
        self.assertIn("the hotspot is open", log)
        self.assertNotIn("calling the iPhone", log)

    def test_only_the_paired_iphone_is_called(self):
        # An address that no device is sold with, as its second bit says, and a key without a number to compare
        log = self.run_carplay(bytes.fromhex("010000000002" "00" "04") + bytes(range(16)) + b"\0")

        self.assertSettings(log, SET_UP)
        self.assertEqual(log.count("calling the iPhone"), 2)
        self.assertLess(log.index("the hotspot is open"), log.index("calling the iPhone"))
        self.assertIn("the call failed: Host is down", log)


if __name__ == "__main__":
    unittest.main()
