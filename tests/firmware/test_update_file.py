import tempfile
import unittest

from pathlib import Path

from tools.firmware import update_file

FILES = {
    "sw-description": b"software = {}",
    "script.sh": b"#!/bin/sh\n",
}


class UpdateFileTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name) / "update.img"

        update_file.write(self.path, FILES)

    def test_altered_file_is_refused(self):
        self.path.write_bytes(self.path.read_bytes().replace(b"#!/bin/sh", b"#!/bin/no"))

        with self.assertRaises(ValueError):
            update_file.read(self.path)

    def test_files_come_back_in_order(self):
        self.assertEqual(list(update_file.read(self.path).items()), list(FILES.items()))


if __name__ == "__main__":
    unittest.main()
