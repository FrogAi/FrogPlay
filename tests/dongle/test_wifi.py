import itertools
import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest

from datetime import UTC, datetime, timedelta
from pathlib import Path
from unittest import mock

from tools.dongle import wifi

# Windows would find its own netsh.exe before the stand-in, and take the whole PC offline
if sys.platform == "win32":
    raise unittest.SkipTest("Runs in WSL only")

HOME = "My home"
NETWORK = "The dongle"

PYTHON = [sys.executable, "-B", "-c"]
# The tool, with a flag only Windows' Python has, the dongle's page on this PC, the Python that starts the way home, and
# a note of the network the PC is on as the tool ends, before the way home does anything
TOOL = [*PYTHON, """
import atexit, os, runpy, shutil, socket, subprocess, sys
atexit.register(shutil.copy, os.environ["PC"] + "/network", os.environ["PC"] + "/network-at-the-end")
connect = socket.create_connection
page = {("192.168.1.101", 80): ("127.0.0.1", int(os.environ["PAGE"]))}
socket.create_connection = lambda address, timeout: connect(page[address], timeout)
subprocess.CREATE_NO_WINDOW = 0
sys.executable = os.environ.get("PYTHON", sys.executable)
runpy.run_path("tools/dongle/wifi.py", run_name="__main__")
"""]


class WifiTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)

        self.folder = Path(folder.name)
        (self.folder / "asks").touch()
        (self.folder / "events").write_text("[]")
        (self.folder / "failures").touch()
        (self.folder / "network").write_text(HOME)
        os.utime(self.folder / "network", (0, 0))

        self.page = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(self.page.close)

        # Nothing else is in reach, so a test can never move a real PC
        environment = mock.patch.dict(os.environ, {
            "EVENTS": "[[0.1, 124], [0.2, 143], [1.3, 143]]",
            "JOIN": "1",
            "KNOWN": f"{HOME}\n{NETWORK}",
            "PAGE": str(self.page.getsockname()[1]),
            "PATH": str(Path(__file__).parent),
            "PC": folder.name,
        })
        environment.start()
        self.addCleanup(environment.stop)

    def test_a_command_past_its_seconds_is_ended(self):
        result = run(NETWORK, "3", *PYTHON, "import time; time.sleep(60)")

        self.assertEqual(result.returncode, 1)
        self.assertEqual((self.folder / "network-at-the-end").read_text(), HOME)

    def test_a_command_runs_on_the_network_and_its_code_comes_back(self):
        code = ("import sys; from tools.dongle import wifi; print(wifi.connected_profile(), sys.argv[1:]); "
                "print('error', file=sys.stderr); sys.exit(3)")
        arguments = ["-x", "two\nlines", ""]

        result = run(NETWORK, "10", *PYTHON, code, *arguments)

        self.assertEqual(result.returncode, 3, result.stderr)
        self.assertEqual(result.stderr, "The PC is offline until this is done\nerror\n")
        self.assertEqual(result.stdout, f"{NETWORK} {arguments}\n")
        self.assertEqual((self.folder / "network-at-the-end").read_text(), HOME)

    def test_a_kill_with_everything_it_started_brings_the_pc_home(self):
        code = "import time; print('running', flush=True); time.sleep(60)"
        tool = subprocess.Popen([*TOOL, NETWORK, "60", *PYTHON, code], stderr=subprocess.PIPE, stdout=subprocess.PIPE)
        tool.stdout.readline()
        asked = asks()

        kill(tool.pid)
        # The way home holds the error output until it's done
        tool.communicate(timeout=60)

        self.assertEqual(asked, [NETWORK])
        self.assertEqual(wifi.connected_profile(), HOME)

    def test_a_log_that_cant_be_read_costs_the_longest_wait(self):
        result = run(NETWORK, "10", *PYTHON, "import sys; sys.exit(3)", NO_LOG="1")

        self.assertEqual(result.returncode, 3, result.stderr)
        self.assertGreaterEqual(since_home(), 20)
        self.assertLess(since_home(), 25)

    def test_a_page_that_never_answers(self):
        self.page.close()

        result = run(NETWORK, "3", *PYTHON, "print('ran')")

        self.assertEqual(result.returncode, 1)
        self.assertIn("The dongle's Wi-Fi didn't answer\n", result.stderr)
        self.assertEqual(result.stdout, "")
        self.assertEqual((self.folder / "network-at-the-end").read_text(), HOME)

    def test_a_refused_ask_is_made_again(self):
        result = run(NETWORK, "30", *PYTHON, "print('ran')", REFUSE="1")

        self.assertEqual(result.stdout, "ran\n")
        self.assertEqual(asks(), [NETWORK, NETWORK, HOME, HOME])
        self.assertEqual((self.folder / "network-at-the-end").read_text(), HOME)

    def test_a_restart_between_the_two_looks_isnt_settled(self):
        since = datetime.now(UTC)
        before = {124: since + timedelta(seconds=1), 143: since + timedelta(seconds=4)}
        after = {124: since + timedelta(seconds=10), 143: since + timedelta(seconds=10.1)}
        looks = itertools.chain([before], itertools.repeat(after))

        with mock.patch.object(wifi, "last_adapter_event", lambda event: next(looks)[event]):
            self.assertGreaterEqual(settling(since), 1)

    def test_a_slow_join_and_page_leave_the_command_its_seconds(self):
        page = socket.socket()
        self.addCleanup(page.close)
        page.bind(("127.0.0.1", 0))
        threading.Timer(4, page.listen).start()

        code = "import time; time.sleep(5); print('finished')"
        result = run(NETWORK, "7", *PYTHON, code, PAGE=str(page.getsockname()[1]))

        self.assertEqual(result.stdout, "finished\n")

    def test_an_adapter_that_isnt_settled_costs_the_limit(self):
        now = time.time()
        for events in [[], [[now - 5, 124, "WSL"]], [[now - 5, 124, "WSL"], [now - 4.9, 143, "WSL"]],
                       [[now - 15, 124, "WSL"], [now - 12, 143, "WSL"]]]:
            with self.subTest(events=events):
                (self.folder / "events").write_text(json.dumps(events))

                self.assertGreaterEqual(settling(datetime.fromtimestamp(now - 10, UTC)), 1)

    def test_connected_profile_names_only_a_joined_network(self):
        network = self.folder / "network"
        self.assertEqual(wifi.connected_profile(), HOME)

        os.utime(network, (0, time.monotonic() + 60))
        self.assertIsNone(wifi.connected_profile())

        network.write_text("")
        self.assertIsNone(wifi.connected_profile())

    def test_connected_profile_without_an_answer_is_an_error(self):
        for failure, error in [("fail", subprocess.CalledProcessError), ("no interface", KeyError)]:
            (self.folder / "failures").write_text(failure)
            with self.assertRaises(error):
                wifi.connected_profile()

    def test_ends_after_the_adapters_later_update(self):
        for restart in [-0.5, 1.5]:
            with self.subTest(restart=restart):
                events = [[restart, 124], [restart + 0.1, 143], [restart + 3, 143]]
                run(NETWORK, "10", *PYTHON, "", EVENTS=json.dumps(events))

                self.assertGreaterEqual(since_home(), restart + 3)
                self.assertLess(since_home(), restart + 8)

    def test_home_at_the_first_look_needs_no_wait(self):
        run(NETWORK, "10", "netsh.exe", "wlan", "connect", f"name={HOME}", EVENTS="[]", JOIN="0")

        self.assertEqual(asks(), [NETWORK, HOME])
        self.assertLess(since_home(), 10)

    def test_last_adapter_event_is_the_newest_of_wsls(self):
        self.assertIsNone(wifi.last_adapter_event(124))

        now = time.time()
        events = [[now - 30, 124, "WSL"], [now - 20, 124, "WSL"], [now - 10, 124, "Other"], [now - 5, 143, "WSL"]]
        (self.folder / "events").write_text(json.dumps(events))
        self.assertEqual(wifi.last_adapter_event(124), datetime.fromtimestamp(now - 20, UTC))

        with mock.patch.dict(os.environ, {"NO_LOG": "1"}), self.assertRaises(subprocess.CalledProcessError):
            wifi.last_adapter_event(124)

    def test_netsh_failures_end_the_tool_and_not_the_way_home(self):
        # The first is the tool's
        code = "import os; open(os.environ['PC'] + '/failures', 'w').write('fail\\nfail\\nno interface\\n')"
        result = run(NETWORK, "10", *PYTHON, code)

        self.assertEqual(result.returncode, 1)
        self.assertEqual(wifi.connected_profile(), HOME)

    def test_stays_home_when_it_cant_start(self):
        command = [NETWORK, "10", *PYTHON, "print('ran')"]
        join_first = ("Join your home Wi-Fi first, then run this again. It goes back to that network when it's "
                      "done.\n")
        no_way_home = ("Couldn't start the part that brings the PC back to your home Wi-Fi, so the PC stayed where it "
                       "is.\n")
        for network, arguments, options, message in [
                ("", command, {}, join_first), (NETWORK, command, {}, join_first), (HOME, [], {}, "ValueError"),
                (HOME, [NETWORK], {}, "ValueError"), (HOME, [NETWORK, "10"], {}, "ValueError"),
                (HOME, command, {"KNOWN": HOME}, f"name={NETWORK}"),
                (HOME, command, {"KNOWN": NETWORK}, f"name={HOME}"),
                (HOME, command, {"PYTHON": "/bin/true"}, no_way_home),
                (HOME, command, {"PYTHON": "/none"}, no_way_home)]:
            with self.subTest(arguments=arguments, network=network, options=options):
                (self.folder / "network").write_text(network)
                os.utime(self.folder / "network", (0, 0))

                result = run(*arguments, **options)

                self.assertEqual(result.returncode, 1)
                self.assertIn(message, result.stderr)
                self.assertEqual(result.stdout, "")
                self.assertEqual(asks(), [])


def asks():
    return Path(os.environ["PC"], "asks").read_text().splitlines()


def kill(process):
    # As taskkill /T does, which finds what a program started through the parents that still run
    children = subprocess.run(["/usr/bin/pgrep", "-P", str(process)], stdout=subprocess.PIPE, text=True).stdout
    os.kill(process, signal.SIGKILL)
    for child in children.split():
        kill(int(child))


def run(*arguments, **options):
    # Ends once the way home has too, since it holds the error output
    return subprocess.run([*TOOL, *arguments], capture_output=True, env=os.environ | options, text=True, timeout=60)


def settling(since):
    start = time.monotonic()
    wifi.settle(since, 1, 1)

    return time.monotonic() - start


def since_home():
    return time.monotonic() - Path(os.environ["PC"], "network").stat().st_mtime


if __name__ == "__main__":
    unittest.main()
