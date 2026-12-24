import unittest

from tools.recovery import home


class HomeTest(unittest.TestCase):
    def test_the_standards_own_example(self):
        # IEEE 802.11-2020, J.4.2
        self.assertEqual(
            home.home("IEEE", "password").hex(),
            "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e" + b"IEEE".hex())

    def test_what_no_wifi_has_is_refused(self):
        for name, password in [("IEEE", "seven c"), ("IEEE", "p" * 64), ("", "password"), ("é" * 17, "password")]:
            with self.subTest(name=name, password=password), self.assertRaisesRegex(ValueError, "A Wi-Fi's name has"):
                home.home(name, password)


if __name__ == "__main__":
    unittest.main()
