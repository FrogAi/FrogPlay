# Has the PC ask the dongle to swap USB roles, as a car does. It needs what dongle.py says, and DONGLE_SETTINGS has to
# name a folder with `serial`, the 40 digits that usbipd-win on this PC shares an iPhone under. The PC is a host itself,
# so no car ever comes, and the dongle has to be an iPhone again by itself each time
import os
import time
import unittest

from pathlib import Path

from tests.linux import dongle, emulator
from tools.recovery import ask

# Seconds the PC gets to have the dongle, and to see it leave (chosen)
LIMIT = 30
# Seconds for a swap with no car, 3 of them for the dongle's wait. The others are for the PC to have it again, which
# took up to 5.3 s on Windows' side alone
SWAP = 15
STARTS = 20
SWAPS = 100


class DongleSwapTest(unittest.TestCase):
    def swapped(self, times):
        linux = Path(os.environ["DONGLE_LINUX"])
        serial = (Path(os.environ["DONGLE_SETTINGS"]) / "serial").read_text()

        failures = []

        def beside():
            try:
                for number in range(times):
                    # Every second one asks for more power first, as some hosts do
                    swap(serial, number % 2)
                wait_for(lambda: ask.iphones().get(serial))
            # The log says why, and the next start has to wait until this one is over
            except (OSError, ValueError) as failure:
                failures.append(failure)

        seconds = SWAP * times
        log = emulator.log(dongle.start(
            linux, "start_cable.rs", f"{seconds} {serial}", emulator.modules(linux), seconds, beside))
        print(log.replace(serial, "<serial>"))

        self.assertEqual(failures, [])
        self.assertEqual([log.count(line) for line in ["the car swaps", "no car came"]], [times, times])
        self.assertRegex(log, r"(?s)the role changed while the drivers load.*the drivers are loaded")
        self.assertNotRegex(
            log, r"(?im)^(ehci|musb|ohci|phy|sun4i-usb|usb)\S* .*(babble|bogus|error|fail|unhandled)")

    def test_every_swap(self):
        self.swapped(SWAPS)

    def test_swap_in_every_start(self):
        for number in range(STARTS):
            with self.subTest(number):
                self.swapped(1)


def swap(serial, power):
    file = wait_for(lambda: ask.iphones().get(serial))
    with file.open("rb+", buffering=0) as device:
        abilities = ask.request(device, 0xC0, 0x53, 0, 4)
        if power:
            ask.request(device, 0x40, 0x40, 500)
        ask.request(device, 0x40, 0x51, 1)
    if abilities != bytes([1, 0, 0, 0]):
        raise ValueError(f"The dongle can {abilities.hex()}")
    wait_for(lambda: not file.exists())


def wait_for(happened):
    end = time.monotonic() + LIMIT
    while not (result := happened()):
        if time.monotonic() > end:
            raise TimeoutError(f"Waited {LIMIT} s for the dongle")
        time.sleep(0.01)

    return result


if __name__ == "__main__":
    unittest.main()
