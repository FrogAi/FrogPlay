# Adds the recorder to a customer slot that holds the recovery helper and the launcher, with the line in Ottocast's
# start script that starts it (docs/recorder.md)
from dongle.recorder import build
from tools.recovery import helper

# Ottocast's line that mounts the storage if it isn't mounted yet, in its start script, and the line that follows it
MOUNTED = b"check_udisk.sh"
START = b"/mnt/customer/recorder/recorder /mnt/UDISK/recorder &"


def add(customer):
    return helper.repack(customer, install)


def install(files):
    (files / "recorder").mkdir()
    (files / "recorder/recorder").write_bytes(build.recorder())
    (files / "recorder/recorder").chmod(0o755)

    # As bytes, so the rest of the script stays as it was
    script = files / "app/lyLink.sh"
    lines = script.read_bytes().split(b"\n")
    lines.insert(lines.index(MOUNTED) + 1, START)
    script.write_bytes(b"\n".join(lines))
