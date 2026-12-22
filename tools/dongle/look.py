# Saves the dongle's details and log. Join the dongle's Wi-Fi first, then run: python -B -m tools.dongle.look FOLDER
import sys
import urllib.request
import zlib

from pathlib import Path

from tools.dongle import wifi

# The bytes each block of the log is mixed with (Ottocast's index.cgi, June 2025)
KEY = b"liaoyuan.tech\0"


def ask(question):
    with urllib.request.urlopen(f"http://{wifi.DONGLE_ADDRESS}/cgi-bin/index.cgi?id={question}") as answer:
        return answer.read()


def unscramble(log):
    # Each block of 1,024 bytes is mixed on its own, and the four bytes taken out hold the packed log's size
    packed = bytearray(byte ^ KEY[place % 1024 % len(KEY)] for place, byte in enumerate(log))
    del packed[819:823]

    # 31 has zlib expect a gzip file, and refuse one that's damaged, cut short or empty
    return zlib.decompress(packed, wbits=31)


if __name__ == "__main__":
    folder = Path(sys.argv[1])
    (folder / "details.json").write_bytes(ask("host"))
    (folder / "log.txt").write_bytes(unscramble(ask("logcat")))
