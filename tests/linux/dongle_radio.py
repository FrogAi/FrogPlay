# Opens the dongle's own hotspot for a few seconds, and asks its Bluetooth for answers. It needs what dongle.py says
import os
import secrets
import tempfile
import unittest

from pathlib import Path

from tests.linux import dongle, emulator

# Chosen
COMMANDS = 100
RADIO = Path(__file__).parents[2] / "radio"


class DongleRadioTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        linux = Path(os.environ["DONGLE_LINUX"])
        built = Path(os.environ["DONGLE_RADIO"])

        with tempfile.TemporaryDirectory() as folder:
            settings = Path(folder) / "hostapd.conf"
            settings.write_text(
                f"{(RADIO / 'hostapd.conf').read_text()}country_code=US\nssid=DongleTest\n"
                f"wpa_psk={secrets.token_hex(32)}\n")

            firmware = built / "firmware"
            files = {f"/lib/firmware/{file.relative_to(firmware)}": file
                     for file in firmware.rglob("*") if file.is_file()}
            files |= {"/hostapd": built / "hostapd", "/hostapd.conf": settings}
            cls.log = dongle.log(linux, "radio.rs", str(COMMANDS), emulator.modules(linux) | files)
        print(cls.log)

    def test_bluetooth_answers(self):
        self.assertIn(f"Bluetooth answered {COMMANDS} times", self.log)
        self.assertNotRegex(self.log, "(?m)^Bluetooth: .*(error|fail|timeout)")

    def test_bluetooth_starts_afresh(self):
        # A chip that kept its firmware over the restart, since its power never went, is examined a second time
        self.assertEqual(self.log.count("examining hci_ver"), 1)

    def test_hotspot_opens(self):
        self.assertIn("wlan0: AP-ENABLED", self.log)
        self.assertIn("the hotspot is there", self.log)


if __name__ == "__main__":
    unittest.main()
