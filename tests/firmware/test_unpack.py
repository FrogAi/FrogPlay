import struct
import tempfile
import unittest

from pathlib import Path

from tools.firmware import unpack


class UnpackTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def test_a_cut_image_is_refused(self):
        start = 2 * unpack.ENTRY_SIZE
        image = bytearray(start)
        struct.pack_into("<I", image, unpack.COUNT_POSITION, 1)
        name = unpack.ENTRY_SIZE + unpack.NAME_POSITION
        struct.pack_into(f"<{unpack.NAME_SIZE}s5I", image, name, b"C:\\out\\boot.fex", 0, 0, 4, 0, start)
        path = self.folder / "factory.img"

        path.write_bytes(image + b"boot")
        self.assertEqual(list(unpack.factory_files(path).values()), [b"boot"])

        path.write_bytes(image + b"boo")
        with self.assertRaises(ValueError):
            unpack.factory_files(path)

    def test_every_file_stays_in_the_folder(self):
        names = ["../above", "C:\\out\\boot.fex", "plain"]
        unpack.save(self.folder / "new", dict.fromkeys(names, b""))

        self.assertEqual(
            sorted(str(file.relative_to(self.folder)) for file in self.folder.rglob("*") if file.is_file()),
            [str(Path("new", name)) for name in ["above", "boot.fex", "plain"]])
