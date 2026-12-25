# Copies the whole flash of a dongle with Ottocast's software twice, compares the two, and has it start into USB
# recovery. The PC has to be on the dongle's own Wi-Fi, where its address is 192.168.1.101. From the project's folder:
#   python3 -B -m tools.first_access.copy_memory <address> <file of tools.first_access.build> <new folder>
# Behind that, hand the dongle on to WSL only once the PC has been back on its usual Wi-Fi for ten seconds. WSL's
# network starts anew when that changes, up to 8.1 s later (measured), and that cuts what comes to it over USB
import hashlib
import sys
import time
import urllib.request

from pathlib import Path

AGAIN = "Unplug the dongle, plug it back in, and run this again with another new folder"
BOUNDARY = "carplay-dongle"
# Seconds each step may take. The rehearsal needs under 10, and the dongle is slower than the PC
PATIENCE = 60
# first_access.sh's
PORT = 8000


def ask(address, question):
    with urllib.request.urlopen(f"http://{address}:{PORT}/cgi-bin/pc?{question}", timeout=PATIENCE) as answer:
        return answer.read()


def copy_memory(address, image, folder):
    folder.mkdir()

    upload(address, image)
    wait_for_read_only_storage(address)

    unknown_programs = ask(address, "unknown_programs").decode()

    # By number, which is their order in the flash
    slots = sorted(map(int, ask(address, "slots").split()))
    for copy in ["first", "second"]:
        print(f"Making the {copy} of two copies. Leave the dongle plugged in")
        (folder / f"{copy}.bin").write_bytes(b"".join(copy_slot(address, slot) for slot in slots))

    if (folder / "first.bin").read_bytes() != (folder / "second.bin").read_bytes():
        raise ValueError(f"The two copies differ. {AGAIN}")

    if unknown_programs:
        raise ValueError(
            "Both copies are the same, but the dongle's updater isn't one that this was tried with, so it stays in "
            f"Ottocast's update mode, also after a restart:\n{unknown_programs}")

    mark_recovery(address)
    ask(address, "restart")


def copy_slot(address, number):
    data = ask(address, f"flash={number}")
    if hashlib.md5(data).hexdigest() != ask(address, f"checksum={number}").decode().split()[0]:
        raise ValueError(f"Slot {number} arrived damaged. {AGAIN}")

    return data


def mark_recovery(address):
    answer = ask(address, "recovery_mark").decode().strip()
    if answer != "marked":
        raise ValueError(f"The dongle couldn't set the recovery mark: {answer}")


def storage_is_read_only(address):
    try:
        return " ro," in ask(address, "storage").decode()
    except OSError:
        # The script hasn't opened its page yet
        return False


def upload(address, image):
    body = (
        f'--{BOUNDARY}\r\nContent-Disposition: form-data; name="file"; filename="blob"\r\n'
        "Content-Type: application/octet-stream\r\n\r\n"
    ).encode() + image + f"\r\n--{BOUNDARY}--\r\n".encode()

    request = urllib.request.Request(f"http://{address}/cgi-bin/index.cgi?id=upload", body, {
        "Content-Type": f"multipart/form-data; boundary={BOUNDARY}",
    })
    with urllib.request.urlopen(request, timeout=PATIENCE) as answer:
        print("Upload:", answer.read().decode())


def wait_for_read_only_storage(address):
    deadline = time.monotonic() + PATIENCE
    while not storage_is_read_only(address):
        if time.monotonic() > deadline:
            raise TimeoutError("The dongle's storage never became read-only")

        time.sleep(1)


if __name__ == "__main__":
    address, image, folder = sys.argv[1:]
    copy_memory(address, Path(image).read_bytes(), Path(folder))
    print("Done. Both copies are the same, and the dongle is in USB recovery")
