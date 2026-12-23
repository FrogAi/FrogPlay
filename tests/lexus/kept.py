# What's kept of a session: a line for everything said, and the names of its films and sounds

import collections
import json
import pathlib
import time


class Kept:
    def __init__(self, folder):
        self.start = time.monotonic()

        self.folder = pathlib.Path(folder)
        self.folder.mkdir()

        self.counts = collections.Counter()
        self.lines = open(self.folder / "session.jsonl", "w", buffering=1)

    def name(self, kind, ending):
        self.counts[kind] += 1

        return str(self.folder / f"{kind}-{self.counts[kind]}.{ending}")

    def note(self, who, what, **more):
        self.lines.write(json.dumps({
            "time": round(time.monotonic() - self.start, 4),
            "from": who,
            "what": what,
            **more,
        }, default=bytes.hex) + "\n")
