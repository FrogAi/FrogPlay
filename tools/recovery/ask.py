# Has a dongle with our software go into USB recovery, which nothing but its own software can do with the case closed.
# It has to be attached to WSL, as the iPhone that it poses as. One that's there already stays. In WSL as root, from the
# project's folder:
#   python3 -B -m tools.recovery.ask
import ctypes
import fcntl
import struct
import sys

from pathlib import Path

from tools.recovery import memory

# USBDEVFS_CONTROL, from Linux's include/uapi/linux/usbdevice_fs.h
ASK = 0xC0185500
IPHONE = ["05ac", "12a8"]
# From carplay/src/pose.rs
RECOVER = (0x40, 0xEE)


def request(file, direction, what, value=0, size=0):
    data = ctypes.create_string_buffer(size)
    # Python gives back how much came only when it can write to the request
    got = fcntl.ioctl(file, ASK, bytearray(struct.pack(
        "<BBHHHI4xQ", direction, what, value, 0, size, 1000, ctypes.addressof(data))))

    return data.raw[:got]


def iphones():
    # By their serial numbers, the files for their requests, once Linux has set them up
    found = {}
    for device in Path("/sys/bus/usb/devices").glob("*-*"):
        try:
            *kind, serial, configuration, bus, number = [(device / name).read_text().strip() for name in [
                "idVendor", "idProduct", "serial", "bConfigurationValue", "busnum", "devnum"]]
        # A part of a device has none of these, and one can go while it's read
        except OSError:
            continue
        if kind == IPHONE and configuration:
            found[serial] = Path(f"/dev/bus/usb/{int(bus):03}/{int(number):03}")

    return found


if __name__ == "__main__":
    for file in iphones().values():
        try:
            with file.open("rb+", buffering=0) as device:
                request(device, *RECOVER)
            break
        # A real iPhone refuses it
        except BrokenPipeError:
            continue
    else:
        if not memory.in_recovery():
            sys.exit("No dongle with our software is attached to WSL")

    memory.wait_until_recovery(True)
    print("The dongle is in USB recovery")
