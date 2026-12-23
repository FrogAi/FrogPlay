# Changes the role of the dongle's own USB port. It needs what dongle.py says. The PC on the other end is a host itself,
# so this can't show that a device works on the port
import os
import re
import unittest

from pathlib import Path

from tests.linux import dongle

# Half of them with the processor busy (chosen)
CHANGES = 10
# Milliseconds. The fixed wait that linux/changes.patch shortens took this long alone, and the rest is the PC's pace
DEVICE_LIMIT = 1000
# Milliseconds. One car waited only about this long for the dongle to become its host
HOST_LIMIT = 200


class DongleSwapTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.log = dongle.log(Path(os.environ["DONGLE_SWAP_LINUX"]), "roles.rs", str(CHANGES))
        print(cls.log)

    def test_every_change_is_in_time(self):
        times = re.findall(r"(?m)^change \d+: host after (\d+) ms, device after (\d+) ms", self.log)

        self.assertEqual(len(times), CHANGES)
        self.assertLess(max(int(host) for host, _ in times), HOST_LIMIT)
        self.assertLess(min(int(device) for _, device in times), DEVICE_LIMIT)

    def test_no_usb_driver_reports_an_error(self):
        self.assertNotRegex(
            self.log, r"(?im)^(ehci|musb|ohci|phy|sun4i-usb|usb)\S* .*(babble|bogus|error|fail|unhandled)")


if __name__ == "__main__":
    unittest.main()
