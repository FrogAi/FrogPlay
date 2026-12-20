import hashlib
import sys
import time
import urllib.request

from pathlib import Path

BOUNDARY = "carplay-dongle"
# Seconds each step may take. The rehearsal needs under 10, and the dongle is slower than the PC
PATIENCE = 60
# The port and the mark are first_access.sh's
PORT = 8000
RECOVERY_MARK = 0x5AA5A55A


def ask(address, question):
    with urllib.request.urlopen(f"http://{address}:{PORT}/cgi-bin/pc?{question}", timeout=PATIENCE) as answer:
        return answer.read()


def copy_slot(address, number):
    data = ask(address, f"flash={number}")
    if hashlib.md5(data).hexdigest() != ask(address, f"checksum={number}").decode().split()[0]:
        raise ValueError(f"Slot {number} arrived damaged")

    return data


def mark_recovery(address):
    if int(ask(address, "recovery_mark").split()[-1], 16) != RECOVERY_MARK:
        raise ValueError("The dongle didn't keep the recovery mark")


def slots(layout):
    found = {}
    for line in layout.splitlines():
        path, value = line.split(":", 1)
        _, device, field = path.rsplit("/", 2)
        found.setdefault(int(device.removeprefix("mtd")), {})[field] = value

    return dict(sorted(found.items()))


def upload(address, image):
    body = (
        f'--{BOUNDARY}\r\nContent-Disposition: form-data; name="file"; filename="blob"\r\n'
        "Content-Type: application/octet-stream\r\n\r\n"
    ).encode() + image + f"\r\n--{BOUNDARY}--\r\n".encode()

    headers = {"Content-Type": f"multipart/form-data; boundary={BOUNDARY}"}

    request = urllib.request.Request(f"http://{address}/cgi-bin/index.cgi?id=upload", body, headers)
    with urllib.request.urlopen(request, timeout=PATIENCE) as answer:
        print("Upload:", answer.read().decode())


def wait_for_script(address):
    deadline = time.monotonic() + PATIENCE
    while True:
        try:
            return ask(address, "unknown_programs").decode()
        except OSError:
            if time.monotonic() > deadline:
                raise

            time.sleep(1)


def copy_memory(address, image, folder):
    for copy in ["first", "second"]:
        (folder / copy).mkdir()

    upload(address, image)
    unknown_programs = wait_for_script(address)

    layout = ask(address, "layout").decode()
    (folder / "layout.txt").write_text(layout)

    for copy in ["first", "second"]:
        for number, slot in slots(layout).items():
            (folder / copy / f"{number}-{slot['name']}.bin").write_bytes(copy_slot(address, number))

    for path in sorted((folder / "first").iterdir()):
        if path.read_bytes() != (folder / "second" / path.name).read_bytes():
            raise ValueError(f"The two copies of {path.name} differ")

    if unknown_programs:
        raise ValueError(f"Not going on, since the dongle's updater isn't the one rehearsed with:\n{unknown_programs}")

    mark_recovery(address)
    ask(address, "restart")


if __name__ == "__main__":
    address, image, folder = sys.argv[1:]
    copy_memory(address, Path(image).read_bytes(), Path(folder))
