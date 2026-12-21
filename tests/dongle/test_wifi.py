import os
import tempfile
import time
import unittest

from pathlib import Path
from unittest import mock

from tools.dongle import wifi


class WifiTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.events = Path(folder.name) / "events"
        self.wifi = Path(folder.name) / "wifi"

        environment = mock.patch.dict(
            os.environ, {"EVENTS": str(self.events), "PATH": str(Path(__file__).parent), "WIFI": str(self.wifi)})
        environment.start()
        self.addCleanup(environment.stop)

    def come_home(self, wifi_on, events):
        now = time.time()
        self.events.write_text("".join(f"{event} {now + offset}\n" for event, offset in events))
        self.wifi.write_text(wifi_on)

        start = time.monotonic()
        wifi.go_home("home")

        return time.monotonic() - start

    def test_returns_at_once_when_home(self):
        events = [(wifi.ADAPTER_RESTARTED, -10), (wifi.ADAPTER_UPDATED, -10)]

        with mock.patch.object(wifi, "SETTLING", 1):
            took = self.come_home("home", events)

        self.assertLess(took, 0.5)

    def test_waits_for_wsl_adapter_update(self):
        # Restarted on the dongle's Wi-Fi and again once home, each with an update within 0.1 s, then updated again
        events = [
            (wifi.ADAPTER_RESTARTED, -10), (wifi.ADAPTER_UPDATED, -10), (wifi.ADAPTER_RESTARTED, 0.5),
            (wifi.ADAPTER_UPDATED, 0.55), (wifi.ADAPTER_UPDATED, 2)]

        took = self.come_home("dongle", events)

        self.assertGreaterEqual(took, 2)
        self.assertLess(took, 5)

    def test_waits_out_wsl_adapter_that_never_restarts(self):
        events = [(wifi.ADAPTER_RESTARTED, -10), (wifi.ADAPTER_UPDATED, -10), (wifi.ADAPTER_UPDATED, -7)]

        with mock.patch.object(wifi, "SETTLING", 1):
            took = self.come_home("dongle", events)

        self.assertGreaterEqual(took, 1)
        self.assertLess(took, 3)

    def test_wifi_is_home_after(self):
        with mock.patch.object(wifi, "SETTLING", 0):
            self.come_home("dongle", [])

        self.assertEqual(self.wifi.read_text(), "home\n")


if __name__ == "__main__":
    unittest.main()
