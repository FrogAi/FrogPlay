# Has a dongle with our software forget its iPhone, so that the next one may pair. The dongle has to be in USB recovery
# (tools/recovery/ask.py). In WSL as root, from the project's folder, with the folder of xfel 1.4.0 on the PATH:
#   python3 -B -m tools.recovery.forget
from tools.recovery import settings

# From carplay/src/settings.rs: its keys for Bluetooth and for CarPlay
IPHONE = {"carplay", "iphone"}


if __name__ == "__main__":
    settings.change(IPHONE, {})
    print("Done. The dongle can be unplugged")
