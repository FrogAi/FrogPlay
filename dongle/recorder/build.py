# Builds the recorder, for the dongle or for this PC
from pathlib import Path

from tools.launcher import build

CRATE = Path(__file__).parent


def recorder():
    return (build.cargo(CRATE, "--target", build.DONGLE) / build.DONGLE / "release/recorder").read_bytes()


def recorder_for_pc():
    return (build.cargo(CRATE) / "release/recorder").read_bytes()
