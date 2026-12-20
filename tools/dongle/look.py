import gzip
import sys
import urllib.request

from pathlib import Path

from tools.dongle import wifi

BLOCK_SIZE = 1024
# How Ottocast's index.cgi scrambles its log, June 2025: each block is mixed with this key, its
# closing zero included, and the first block holds the log's size between these two places
KEY = b"liaoyuan.tech\0"
SIZE_END = 823
SIZE_START = 819


def ask(question):
    with urllib.request.urlopen(f"http://{wifi.DONGLE_ADDRESS}/cgi-bin/index.cgi?id={question}") as answer:
        return answer.read()


def unscramble(log):
    packed = bytes(byte ^ KEY[position % BLOCK_SIZE % len(KEY)] for position, byte in enumerate(log))

    return gzip.decompress(packed[:SIZE_START] + packed[SIZE_END:])


if __name__ == "__main__":
    folder = Path(sys.argv[1])
    (folder / "details.json").write_bytes(ask("host"))
    (folder / "log.txt").write_bytes(unscramble(ask("logcat")))
