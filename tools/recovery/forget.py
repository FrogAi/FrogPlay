# Has a dongle with our software forget its iPhone, so that the next one may pair. The dongle has to be in USB recovery
# (tools/recovery/ask.py). In WSL as root, from the project's folder, with the folder of xfel 1.4.0 on the PATH:
#   python3 -B -m tools.recovery.forget
from tools.recovery import flash, records

# From carplay/src/main.rs: its keys for Bluetooth and for CarPlay
IPHONE = {"carplay", "iphone"}


def forget():
    start, size = flash.LAYOUT["settings"]
    settings = records.settings(flash.read(start, size))
    if "country" not in settings:
        raise ValueError("This dongle doesn't have our software's settings. The install puts them in")

    kept = {name: value for name, value in settings.items() if name not in IPHONE}
    flash.write(start, records.write_settings(kept).ljust(size, b"\xff"))


if __name__ == "__main__":
    forget()
    print("Done. The dongle can be unplugged")
