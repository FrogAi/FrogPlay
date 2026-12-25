# Prints the log of a dongle's last starts, the oldest first. The dongle has to be in USB recovery
# (tools/recovery/ask.py). In WSL as root, from the project's folder, with the folder of xfel 1.4.0 on the PATH:
#   python3 -B -m tools.recovery.log
from tools.recovery import flash, records


if __name__ == "__main__":
    print(records.log(flash.read(*flash.LAYOUT["log"])), end="")
