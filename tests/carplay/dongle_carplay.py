# Has carplay open the dongle's hotspot, set up its Bluetooth, and call an iPhone that isn't there, once the pretend
# Lexus of tests/lexus is, and go into USB recovery when the PC asks. It needs what tests/carplay/carplay.py says, and
# `serial` as tests/linux/dongle_swap.py says
import os
import re
import shutil
import tempfile
import unittest

from pathlib import Path

from tests.carplay import carplay, lexus_by_usb, test_drive
from tests.linux import dongle, dongle_swap, emulator
from tools.recovery import ask

# Of Linux's settings, a bit each (BlueZ's doc/mgmt-protocol.rst). Whether the chip has the newer encryption is its own
# matter
ANY = 1 << 11
FOUND = 1 << 3
PAIRABLE = 1 << 4
# On, open to calls, pairs without a number, and Bluetooth's older kind, which CarPlay uses
SET_UP = 1 << 0 | 1 << 1 | 1 << 6 | 1 << 7
# The limit in docs/design.md from a crash to a picture is 10 s, and the car takes 4.7 of them
AGAIN = 10 - 4.7
# How long one call looks for the iPhone
CALL = 5.12
# Chosen
RECOVERIES = 10
# Room for two calls
SECONDS = 20


class DongleCarplayTest(unittest.TestCase):
    def assertSettings(self, log, wanted):
        settings, = re.findall(r"(?m)Bluetooth is ready, with settings (0x[0-9a-f]+)$", log)

        self.assertEqual(int(settings, 16) & ~ANY, wanted, settings)

    def run_carplay(self, iphone=None, car=None, *more):
        with tempfile.TemporaryDirectory() as folder:
            settings = Path(folder)
            shutil.copy(Path(os.environ["DONGLE_SETTINGS"]) / "serial", settings)
            if iphone:
                (settings / "iphone").write_bytes(iphone)
            log = carplay.run(SECONDS, settings, car, *more)

        self.assertIn(f"carplay ran for {SECONDS} seconds", log)
        return log

    def test_a_killed_one_is_ready_again(self):
        log = self.run_carplay(None, None, "killed")

        killed, ready = (
            [float(time) for time in re.findall(rf"\[ *([0-9.]+)\] {line}", log)]
            for line in ["carplay is killed", "the dongle is ready"])
        self.assertEqual((len(killed), len(ready)), (5, 6))
        for before, after in zip(killed, ready[1:]):
            self.assertLess(after - before, AGAIN)

    def test_anyone_may_pair_without_an_iphone(self):
        log = self.run_carplay()

        self.assertSettings(log, SET_UP | FOUND | PAIRABLE)
        self.assertIn("the hotspot is open", log)
        self.assertNotIn("calling the iPhone", log)

    def test_pc_sends_it_into_recovery(self):
        serial = (Path(os.environ["DONGLE_SETTINGS"]) / "serial").read_bytes()
        # It never gets to the end of these
        seconds = 2 * dongle_swap.LIMIT
        linux, files, arguments, storage = carplay.prepared(
            seconds, {"country": b"US", "serial": serial}, "recovery")

        def beside():
            with dongle_swap.wait_for(lambda: ask.iphones().get(serial.decode())).open("rb+", buffering=0) as device:
                ask.request(device, *ask.RECOVER)

        for number in range(RECOVERIES):
            log = emulator.log(dongle.start(
                linux, "start_carplay.rs", arguments, files, seconds, beside, {carplay.STORAGE: storage}))

            self.assertRegex(log, r"(?s)the PC asks for USB recovery\n.*the dongle restarts", number)
            self.assertNotIn("carplay ran for", log, number)

    def test_only_the_paired_iphone_is_called(self):
        # An address that no device is sold with, as its second bit says, and a key without a number to compare
        iphone = bytes.fromhex("010000000002" "00" "04") + bytes(range(16)) + b"\0"
        folder = Path(self.enterContext(tempfile.TemporaryDirectory())) / "kept"
        # Its time counts from where the car and the dongle know each other
        log = self.run_carplay(iphone, lambda: lexus_by_usb.drive(test_drive.INFO, folder, f"{SECONDS - 3} leave\n"))

        self.assertSettings(log, SET_UP)
        self.assertLess(log.index("the hotspot is open"), log.index("calling the iPhone"))
        # One right behind the other, with half a second between them
        first, second = (
            float(re.search(rf"\[ *([0-9.]+)\] {line}", log)[1])
            for line in ["calling the iPhone", "calls that the iPhone didn't hear: 2"])
        self.assertAlmostEqual(second - first, 2 * CALL + 0.5, delta=0.5)


if __name__ == "__main__":
    unittest.main()
