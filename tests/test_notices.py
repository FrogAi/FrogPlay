import tempfile
import unittest

from pathlib import Path

from tools import notices


class NoticesTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.library = Path(folder.name)

        (self.library / "lib.rs").write_text("// Copyright 2015 Brian Smith.\n")

    def test_copyright_lines_in_the_code_come_along(self):
        (self.library / "LICENSE").write_text("ISC License")

        self.assertEqual(notices.texts(self.library), ["ISC License", "Copyright 2015 Brian Smith."])

    def test_library_without_a_license_text_is_refused(self):
        with self.assertRaises(SystemExit):
            notices.texts(self.library)
