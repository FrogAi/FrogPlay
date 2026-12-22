# Joins Wi-Fi networks and reads Windows' event log. Windows' commands are named with .exe, which WSL needs to find
# them, so a program in WSL can ask them too
import re
import socket
import subprocess
import sys
import time

from datetime import datetime, timedelta

# In Hyper-V's switch log: a network adapter restarted, and its settings were updated
ADAPTER_RESTARTED = 124
ADAPTER_UPDATED = 143
# Ottocast's lyLoadModule.sh, June 2025
DONGLE_ADDRESS = "192.168.1.101"
# Seconds to wait for a network, about three times the 3.7 that joining the dongle's took
JOINING = 10
# Seconds to wait for WSL's network adapter once home, over twice the 8.1 that its restart and update took at most
SETTLING = 20
# Run on its own, so that killing this program with everything it started leaves the way home running
START_WAY_HOME = """
import subprocess
import sys

subprocess.Popen(sys.argv[1:], creationflags=subprocess.DETACHED_PROCESS, stdin=sys.stdin)
"""
WSL_ADAPTER = "*[System[EventID={}] and EventData[Data[@Name='NicFName']='WSL']]"


def connect(profile):
    # Not checked, since Windows also refuses while it's between networks, and the callers try again
    subprocess.run(["netsh.exe", "wlan", "connect", f"name={profile}"], stdout=subprocess.DEVNULL)

    deadline = time.monotonic() + JOINING
    while connected_profile() != profile and time.monotonic() < deadline:
        time.sleep(0.5)


def connected_profile():
    status = subprocess.run(
        ["netsh.exe", "wlan", "show", "interfaces"], capture_output=True, check=True, text=True).stdout
    fields = dict(re.findall(r"^ +(\S+) +: (.*?) *$", status, re.MULTILINE))
    if fields["State"] == "connected":
        return fields["Profile"]

    return None


def go_home(home):
    if connected_profile() == home:
        return

    while connected_profile() != home:
        connect(home)

    # Windows restarts WSL's network adapter within seconds of each Wi-Fi connect, with an update within 0.1 s, and
    # after a return home updates it once more 3 s later. A USB link to WSL opened before that later update is cut at
    # it, which leaves the dongle's USB recovery answering nothing until it loses power
    restarted = last_adapter_event(ADAPTER_RESTARTED)
    deadline = time.monotonic() + SETTLING
    while time.monotonic() < deadline:
        latest = last_adapter_event(ADAPTER_RESTARTED)
        if latest != restarted and last_adapter_event(ADAPTER_UPDATED) > latest + timedelta(seconds=1):
            return

        time.sleep(0.5)


def last_adapter_event(event):
    log = subprocess.run(
        ["wevtutil.exe", "qe", "Microsoft-Windows-Hyper-V-VmSwitch-Operational", "/c:1", "/f:xml",
         f"/q:{WSL_ADAPTER.format(event)}", "/rd:true"], capture_output=True, check=True, text=True).stdout

    found = re.search(r"SystemTime='(.+?)'", log)
    if found:
        return datetime.fromisoformat(found[1])

    return None


def page_answers():
    try:
        socket.create_connection((DONGLE_ADDRESS, 80), 1).close()
    except OSError:
        return False

    return True


def run_on_dongle(dongle, seconds, command):
    deadline = time.monotonic() + seconds

    home = connected_profile()
    if home in [None, dongle]:
        raise ValueError("The PC has to be on its own Wi-Fi first, so this knows the way home")

    way_home = subprocess.Popen(
        [sys.executable, "-c", START_WAY_HOME, sys.executable, __file__, home], stdin=subprocess.PIPE)
    if way_home.wait() != 0:
        raise RuntimeError("The way home didn't start")

    try:
        while connected_profile() != dongle or not page_answers():
            if time.monotonic() > deadline:
                raise TimeoutError("The dongle's Wi-Fi didn't answer")

            if connected_profile() != dongle:
                connect(dongle)

        return subprocess.run(command, timeout=deadline - time.monotonic()).returncode
    finally:
        go_home(home)


if __name__ == "__main__":
    if len(sys.argv) == 2:
        # Reads until the program that holds the other end is gone, however that happens
        sys.stdin.read()
        go_home(sys.argv[1])
    else:
        sys.exit(run_on_dongle(sys.argv[1], int(sys.argv[2]), sys.argv[3:]))
