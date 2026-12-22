import contextlib
import io
import itertools
import os
import subprocess
import sys
import tempfile
import time
import unittest
import warnings

from datetime import UTC, datetime, timedelta
from pathlib import Path
from unittest import mock

from tools.dongle import wifi

# In place of START_WAY_HOME, a start that fails, which also stops a test that gets past a refusal
FAILED_START = "raise SystemExit(1)"


class WifiTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.events = Path(folder.name) / "events"
        self.wifi = Path(folder.name) / "wifi"

        environment = mock.patch.dict(os.environ, {
            "EVENTS": str(self.events),
            "JOINS_IN": "0",
            "PATH": str(Path(__file__).parent),
            "WIFI": str(self.wifi),
        })
        environment.start()
        self.addCleanup(environment.stop)

        # The program leaves the detached copy's input open until it ends, on purpose
        self.enterContext(warnings.catch_warnings(action="ignore", category=ResourceWarning))

    def come_home(self, wifi_on, events):
        self.log(events)
        self.wifi.write_text(wifi_on)

        start = time.monotonic()
        wifi.go_home("home")

        return time.monotonic() - start

    def log(self, events):
        now = time.time()
        self.events.write_text("".join(f"{event} {now + offset}\n" for event, offset in events))

    def run_on_dongle(self, *command, answers_in=0, dongle="dongle", seconds=5, start_way_home=""):
        answers_at = time.monotonic() + answers_in

        # Only Windows can start the detached copy, so Python is given nothing to run in its place
        with (mock.patch.multiple(
                  wifi, SETTLING=0, START_WAY_HOME=start_way_home, page_answers=lambda: time.monotonic() > answers_at),
              contextlib.redirect_stderr(io.StringIO()) as self.errors):
            return wifi.run_on_dongle(dongle, seconds, command)

    def test_command_past_its_limit_is_ended(self):
        self.wifi.write_text("home")

        with self.assertRaises(subprocess.TimeoutExpired):
            self.run_on_dongle("/bin/sleep", "30", seconds=1)

        self.assertEqual(self.wifi.read_text(), "home\n")

    def test_failed_query_ends_go_home(self):
        # Trying again there would keep the detached copy waiting for this program to end
        failed = subprocess.CalledProcessError(1, "netsh.exe")

        with (mock.patch.object(wifi, "connected_profile", side_effect=[failed, "home"]),
              self.assertRaises(subprocess.CalledProcessError)):
            wifi.go_home("home")

    def test_offline_warning_stays_out_of_output(self):
        self.wifi.write_text("home")

        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.run_on_dongle("/bin/true")

        self.assertEqual(self.errors.getvalue(), "The PC is offline until this is done\n")
        self.assertEqual(output.getvalue(), "")

    def test_page_that_answers_too_late_ends_at_home(self):
        self.wifi.write_text("home")

        with self.assertRaises(TimeoutError):
            self.run_on_dongle("/bin/true", answers_in=5, seconds=1)

        self.assertEqual(self.wifi.read_text(), "home\n")

    def test_refuses_unknown_networks(self):
        for home, dongle in [("home", "misspelt"), ("misread", "dongle")]:
            with self.subTest(home=home, dongle=dongle):
                self.wifi.write_text(home)

                with self.assertRaises(subprocess.CalledProcessError):
                    self.run_on_dongle("/bin/true", dongle=dongle, start_way_home=FAILED_START)

    def test_refuses_when_not_on_home_wifi(self):
        for wifi_on in ["disconnected", "dongle"]:
            with self.subTest(wifi_on):
                self.wifi.write_text(wifi_on)

                with self.assertRaises(ValueError):
                    self.run_on_dongle("/bin/true", start_way_home=FAILED_START)

    def test_restart_between_queries_is_waited_out(self):
        now = datetime.now(UTC)
        first = {wifi.ADAPTER_RESTARTED: now, wifi.ADAPTER_UPDATED: now}
        later = dict.fromkeys(first, now + timedelta(seconds=3))
        logs = itertools.chain([first], itertools.repeat(later))

        start = time.monotonic()
        with mock.patch.object(wifi, "last_adapter_event", side_effect=lambda event: next(logs)[event]):
            wifi.settle(now - timedelta(seconds=1), 1, 1)

        self.assertGreaterEqual(time.monotonic() - start, 1)

    def test_returns_at_once_when_home(self):
        events = [(wifi.ADAPTER_RESTARTED, -10), (wifi.ADAPTER_UPDATED, -10)]

        with mock.patch.object(wifi, "SETTLING", 1):
            took = self.come_home("home", events)

        self.assertLess(took, 0.5)

    def test_returns_code_of_command_run_on_dongle_wifi(self):
        self.wifi.write_text("home")

        code = self.run_on_dongle("/bin/sh", "-c", 'read -r wifi < "$WIFI"; [ "$wifi" = dongle ] && exit 3')

        self.assertEqual(code, 3)
        self.assertEqual(self.wifi.read_text(), "home\n")

    def test_slow_join_leaves_command_its_time(self):
        os.environ["JOINS_IN"] = "1"
        self.wifi.write_text("home")

        self.assertEqual(self.run_on_dongle("/bin/sleep", "0.2", seconds=1), 0)

    def test_stays_home_when_way_home_fails_to_start(self):
        self.wifi.write_text("home")

        with self.assertRaises(RuntimeError):
            self.run_on_dongle("/bin/true", start_way_home=FAILED_START)

        self.assertEqual(self.wifi.read_text(), "home")

    def test_waits_for_restart_before_wifi_is_seen_home(self):
        os.environ["JOINS_IN"] = "1"
        events = [(wifi.ADAPTER_RESTARTED, 0.5), (wifi.ADAPTER_UPDATED, 0.55), (wifi.ADAPTER_UPDATED, 2)]

        took = self.come_home("dongle", events)

        self.assertGreaterEqual(took, 2)
        self.assertLess(took, 5)

    def test_waits_for_wsl_adapter_update(self):
        # Restarted on the dongle's Wi-Fi and again once home, each with an update within 0.1 s, then updated again
        events = [
            (wifi.ADAPTER_RESTARTED, -10), (wifi.ADAPTER_UPDATED, -10), (wifi.ADAPTER_RESTARTED, 0.5),
            (wifi.ADAPTER_UPDATED, 0.55), (wifi.ADAPTER_UPDATED, 2)]

        took = self.come_home("dongle", events)

        self.assertGreaterEqual(took, 2)
        self.assertLess(took, 5)

    def test_waits_out_restart_without_update(self):
        with mock.patch.object(wifi, "SETTLING", 1):
            took = self.come_home("dongle", [(wifi.ADAPTER_RESTARTED, 0.5)])

        self.assertGreaterEqual(took, 1)
        self.assertLess(took, 3)

    def test_waits_out_unreadable_log(self):
        self.wifi.write_text("dongle")

        start = time.monotonic()
        with mock.patch.object(wifi, "SETTLING", 1):
            wifi.go_home("home")

        self.assertGreaterEqual(time.monotonic() - start, 1)
        self.assertEqual(self.wifi.read_text(), "home\n")

    def test_waits_out_wsl_adapter_that_never_restarts(self):
        events = [(wifi.ADAPTER_RESTARTED, -10), (wifi.ADAPTER_UPDATED, -10), (wifi.ADAPTER_UPDATED, -7)]

        with mock.patch.object(wifi, "SETTLING", 1):
            took = self.come_home("dongle", events)

        self.assertGreaterEqual(took, 1)
        self.assertLess(took, 3)

    def test_way_home_tries_until_home(self):
        self.wifi.write_text("dongle")
        way_home = subprocess.Popen([sys.executable, wifi.__file__, "home"], stdin=subprocess.PIPE)
        self.addCleanup(way_home.kill)

        # Waits while its input is open, then through a netsh that fails and one that finds no interface
        time.sleep(1)
        self.assertEqual(self.wifi.read_text(), "dongle")
        self.wifi.unlink()
        way_home.stdin.close()
        time.sleep(1)
        self.wifi.write_text("no interface")
        time.sleep(1)
        self.assertIsNone(way_home.poll())

        self.log([(wifi.ADAPTER_RESTARTED, 2), (wifi.ADAPTER_UPDATED, 3.5)])
        self.wifi.write_text("dongle")
        self.assertEqual(way_home.wait(15), 0)
        self.assertEqual(self.wifi.read_text(), "home\n")

    def test_wifi_is_home_after(self):
        with mock.patch.object(wifi, "SETTLING", 0):
            self.come_home("dongle", [])

        self.assertEqual(self.wifi.read_text(), "home\n")


if __name__ == "__main__":
    unittest.main()
