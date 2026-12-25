# Tells a dongle with our software the home Wi-Fi, where it looks for updates from then on, or has it forget that one.
# It asks for the Wi-Fi's name and password, and that has to be one with WPA2 that shows its name. The dongle has to be
# in USB recovery (tools/recovery/ask.py). In WSL as root, from the project's folder, with the folder of xfel 1.4.0 on
# the PATH:
#   python3 -B -m tools.recovery.home [forget]
import getpass
import hashlib
import sys

from tools.recovery import settings


def home(name, password):
    # As carplay/src/home.rs has it: the key that WPA2 makes of both (IEEE 802.11-2020, J.4.1), and the name. So the
    # dongle never has the password itself
    if not 1 <= len(name.encode()) <= 32 or not 8 <= len(password) <= 63:
        raise ValueError("A Wi-Fi's name has 1 to 32 bytes, and its password 8 to 63 characters")

    return hashlib.pbkdf2_hmac("sha1", password.encode("ascii"), name.encode(), 4096, 32) + name.encode()


if __name__ == "__main__":
    new = {}
    if sys.argv[1:] != ["forget"]:
        new["home"] = home(input("The Wi-Fi's name: "), getpass.getpass("Its password, which doesn't show: "))

    # Whoever tells it a Wi-Fi wants updates, also when they were switched off
    settings.change({"home", "updates"}, new)
    print("Done. The dongle can be unplugged")
