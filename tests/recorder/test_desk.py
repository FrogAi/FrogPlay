import json
import os
import subprocess
import sys
import tempfile
import unittest

from pathlib import Path

from dongle.recorder import desk

REPOSITORY = Path(__file__).parents[2]


class DeskTest(unittest.TestCase):
    def test_a_fetch_saves_each_file_of_a_whole_answer(self):
        with tempfile.TemporaryDirectory(dir="/var/tmp") as out:
            desk.save(b"5 1/record\nhello0 2/carplay\nend\n", Path(out))

            self.assertEqual((Path(out, "1/record").read_bytes(), Path(out, "2/carplay").read_bytes()), (b"hello", b""))

    def test_a_fetch_saves_nothing_from_an_answer_that_isnt_whole_or_names_another_file(self):
        # Paths outside a start's folder, a file cut short, an answer cut at a file's end, and the dongle's kill line
        # after a file
        answers = [b"5 /tmp/x\nhelloend\n", b"5 1/../../x\nhelloend\n", b"-3 1/record\nhelloend\n",
            b"5 1/other\nhelloend\n", b"5 1/record.1\nhelloend\n", b"5 1/record\nhell", b"5 1/record\nhello",
            b"5 1/record\nhellokill: can't kill pid 99999: No such process\nend\n"]

        with tempfile.TemporaryDirectory(dir="/var/tmp") as out:
            for answer in answers:
                with self.assertRaises(ValueError):
                    desk.save(answer, Path(out, "out"))

            self.assertEqual(list(Path(out).rglob("*")), [])

    @unittest.skipUnless("DONGLE_FIRMWARE" in os.environ,
        "DONGLE_FIRMWARE has to name the folder with Ottocast's files")
    def test_starts_the_recorder_to_run_on_then_fetches_and_empties_its_folder(self):
        root = Path(os.environ["DONGLE_FIRMWARE"], "root")

        with tempfile.TemporaryDirectory(dir="/var/tmp") as out:
            command = ["unshare", "--kill-child", "--mount", "--mount-proc", "--pid", sys.executable, "-B", "-m",
                "tests.recorder.desk_inside", str(root), out]
            seen = json.loads(subprocess.run(command, capture_output=True, check=True, cwd=REPOSITORY,
                timeout=120).stdout)

        self.assertEqual(seen, {
            "emptied": True,
            "emptied again": "exit status: 0\n",
            "emptied while it runs": "The recorder is running: fetch it first\nexit status: 1\n",
            "empty": "exit status: 0\n",
            "ended": True,
            "fetched": {
                "1/lyHidDes.bin.1": bytes(range(256)).hex(),
                "1/record": b"a\0b\nlast\n".hex(),
            },
            "fetched with no folder": "end\nexit status: 0\n",
            "first emptied": "exit status: 0\n",
            "first ended": True,
            "first fetched": {
                "1/record": b"a\0b\nlast\n".hex(),
            },
            "left in memory": [],
            "light given back": True,
            "light given back at the start": True,
            "light kept by a start refused": True,
            "measured": ["Filesystem", "VmHWM:", "exit status: 0", "record"],
            "other kept": True,
            "other measured": "The recorder isn't running\nexit status: 1\n",
            "start": "exit status: 0\n",
            "start that can't copy its program": "exit status: 1\n",
            "start while one runs": "The recorder is running already\nexit status: 1\n",
            "switches": 2,
        })


if __name__ == "__main__":
    unittest.main()
