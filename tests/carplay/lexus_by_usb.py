# Puts the pretend Lexus of tests/lexus at the other end of the dongle's USB port, where the dongle shows a serial port
# and a network (tests/linux/usb_line.rs)
import os
import select
import subprocess
import sys
import tempfile
import time
import tty

from pathlib import Path

NETWORKS = Path("/sys/class/net")
PORT = Path("/dev/ttyACM0")
# Seconds until both are there, which took about ten until now, and then until the dongle answers (chosen)
LIMIT = 60
ANSWER_LIMIT = 5


def drive(info, folder, script):
    # Until the car leaves. What it found wrong is in the text of what's given back. It keeps everything in `folder`,
    # which it makes, and `script` is what tests/lexus/hands.py describes
    for driver in ["cdc_acm", "cdc_ncm"]:
        subprocess.run(["modprobe", driver], check=True)
    wait_for(PORT.exists)
    # Handing the dongle on to WSL hangs its port up once
    time.sleep(1)
    network = wait_for(lambda: next(NETWORKS.glob("*/cdc_ncm"), None)).parent.name

    # Otherwise the address can't be used at first
    Path(f"/proc/sys/net/ipv6/conf/{network}/accept_dad").write_text("0")
    subprocess.run(["ip", "link", "set", network, "up"], check=True)
    port = os.open(PORT, os.O_RDWR | os.O_NOCTTY)
    try:
        tty.setraw(port)
        os.write(port, b"\0")
        while not select.select([port], [], [], ANSWER_LIMIT)[0]:
            os.write(port, b"\0")
        os.read(port, 1)

        with tempfile.NamedTemporaryFile("w") as file:
            file.write(script)
            file.flush()

            return subprocess.run(
                [sys.executable, "-m", "tests.lexus", PORT, network, info, folder, "--script", file.name],
                stderr=subprocess.PIPE, text=True)
    finally:
        os.close(port)


def wait_for(find):
    end = time.monotonic() + LIMIT
    while not (found := find()):
        if time.monotonic() > end:
            raise TimeoutError(f"The dongle wasn't there after {LIMIT} s")
        time.sleep(0.2)

    return found
