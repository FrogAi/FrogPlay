# Runs a command on the dongle's Wi-Fi, then comes home: python -B tools/dongle/wifi.py NETWORK SECONDS COMMAND ...
import contextlib
import re
import socket
import subprocess
import sys
import time

from datetime import UTC, datetime, timedelta
from pathlib import Path

# The numbers in Hyper-V's switch log for "a network adapter restarted" and "its settings were updated"
ADAPTER_RESTARTED = 124
ADAPTER_UPDATED = 143
# The longest wait in seconds for WSL's adapter, over twice the 8.1 s its restart and later update took at most
SETTLING = 20

# Seconds between two looks (chosen, not measured)
PAUSE = 0.5

# The dongle's address on its own network (Ottocast's lyLoadModule.sh, June 2025)
DONGLE_ADDRESS = "192.168.1.101"


def ask(network):
    # Windows also refuses while it's between networks, so a refusal isn't an error
    subprocess.run(["netsh.exe", "wlan", "connect", f"name={network}"], stdout=subprocess.DEVNULL)

    # About three times the 3.7 s that joining the dongle's Wi-Fi took
    end = time.monotonic() + 10
    while connected_profile() != network and time.monotonic() < end:
        time.sleep(PAUSE)


def connected_profile():
    answer = subprocess.run(["netsh.exe", "wlan", "show", "interfaces"], check=True, stdout=subprocess.PIPE,
                            text=True).stdout
    fields = dict(re.findall(r"^ +(.+?) +: (.*?) *$", answer, re.MULTILINE))

    # Without a Wi-Fi interface there's no state, which is an error and not the same as being on no network
    if fields["State"] != "connected":
        return None

    return fields["Profile"]


def go_home(home):
    if connected_profile() == home:
        return

    # The adapter often restarts before the PC is seen home
    asked = datetime.now(UTC)
    while connected_profile() != home:
        ask(home)

    # An update within 0.1 s of the restart doesn't count. The one 3.0 s after it does, since it cuts a USB link to WSL
    settle(asked, 1, SETTLING)


def join(network, end):
    while time.monotonic() < end:
        if connected_profile() != network:
            ask(network)
        else:
            # 1 s for each try is chosen, not measured
            with contextlib.suppress(OSError), socket.create_connection((DONGLE_ADDRESS, 80), timeout=1):
                return

    sys.exit("The dongle's Wi-Fi didn't answer")


def last_adapter_event(event):
    query = f"*[System[EventID={event}] and EventData[Data[@Name='NicFName']='WSL']]"
    answer = subprocess.run(["wevtutil.exe", "qe", "Microsoft-Windows-Hyper-V-VmSwitch-Operational", "/c:1", "/f:xml",
                             f"/q:{query}", "/rd:true"], capture_output=True, check=True, text=True).stdout
    if not answer:
        return None

    return datetime.fromisoformat(re.search("SystemTime='(.+?)'", answer)[1])


def settle(since, gap, limit):
    end = time.monotonic() + limit
    while time.monotonic() < end:
        # A log that can't be read counts as not settled
        with contextlib.suppress(OSError, subprocess.CalledProcessError):
            # In this order, a restart between the two looks is newer than the update
            updated = last_adapter_event(ADAPTER_UPDATED)
            restarted = last_adapter_event(ADAPTER_RESTARTED)
            if restarted and updated and since < restarted < updated - timedelta(seconds=gap):
                return
        time.sleep(PAUSE)


def way_home(home):
    print("running", flush=True)

    # The tool holds the other end, which Windows closes however the tool ends
    sys.stdin.read()

    while True:
        try:
            go_home(home)
            break
        except Exception:
            # Nothing else is left to bring the PC home, so no failure ends this
            time.sleep(PAUSE)


if __name__ == "__main__":
    network, seconds, command, *arguments = sys.argv[1:]
    seconds = int(seconds)
    end = time.monotonic() + seconds

    home = connected_profile()
    if home in [None, network]:
        sys.exit("Join your home Wi-Fi first, then run this again. It goes back to that network when it's done.")
    for name in [home, network]:
        subprocess.run(["netsh.exe", "wlan", "show", "profile", f"name={name}"], check=True, stdout=subprocess.DEVNULL)

    # A program in between starts the way home and ends, so killing the tool with everything it started misses it. A
    # console of its own, without a window, keeps it out of reach of Ctrl+C and of this console closing
    try:
        starter = subprocess.Popen(
            [sys.executable, "-B", "-c", "import subprocess, sys; subprocess.Popen(sys.argv[1:])",
             sys.executable, "-B", "-c", "import sys, wifi; wifi.way_home(sys.argv[1])", home],
            creationflags=subprocess.CREATE_NO_WINDOW, cwd=Path(__file__).parent, stdin=subprocess.PIPE,
            stdout=subprocess.PIPE)
        starter.wait()
        running = starter.stdout.readline()
    except OSError:
        running = None
    if not running:
        sys.exit("Couldn't start the part that brings the PC back to your home Wi-Fi, so the PC stayed where it is.")

    print("The PC is offline until this is done", file=sys.stderr)
    try:
        join(network, end)
        code = subprocess.run([command, *arguments], timeout=seconds).returncode
    finally:
        go_home(home)
    sys.exit(code)
