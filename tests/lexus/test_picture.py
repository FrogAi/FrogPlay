# The picture's packets: their key, and what a phone can get wrong in them

import asyncio
import io
import struct
import types
import unittest

from tests.lexus import picture

FRAME = bytes.fromhex("00000002 6588")
SETTINGS = bytes.fromhex("0164001fffe1 0004 6764001f 01 0004 68ee3cb0")

SHOWN = bytes.fromhex("00000001 6764001f 00000001 68ee3cb0 00000001 6588")


class Film(unittest.TestCase):
    def check(self, data, *mistakes, **info):
        async def keep():
            reader = asyncio.StreamReader()
            reader.feed_data(data)
            reader.feed_eof()

            await film.keep(reader)
            film.end()

        clear = types.SimpleNamespace(update=bytes)
        output = io.BytesIO()
        reported = []

        film = picture.Film(clear, types.SimpleNamespace(ahead=None), [output], info, reported.append)
        asyncio.run(keep())

        self.assertEqual(reported, list(mistakes))
        return output.getvalue()

    def test_key(self):
        # The numbers were made with OpenSSL from the description alone, away from this program
        key = bytes(range(0xA0, 0xB0))
        cipher = picture.cipher(key, -7911603569559876113)

        self.assertEqual(cipher.update(bytes(range(21))).hex(), "118bcce535ec1b7105c0431752aa27214e8a84f2d2")
        self.assertEqual(cipher.update(bytes(range(0x80, 0x93))).hex(), "6342942b32bd14f5ac3aab0bb1e9f3e84e7a36")

    def test_phone_does_it_right(self):
        self.assertEqual(self.check(settings() + frame() + packet(2)), SHOWN)
        self.check(settings() + frame() + packet(5, b"1"), keepAliveSendStatsAsBody=True)

    def test_phone_does_it_wrong(self):
        for data, mistake in [
                (b"", "The phone opened the picture and showed nothing"),
                (settings() + frame() + b"1", "The picture's last packet was cut off after 1 bytes"),
                (settings() + b"\0\0\0\6" + frame()[4:], "The picture's last packet was cut off after 134 bytes"),
                (settings() + frame() + settings(),
                 "The picture's settings came a second time, which some cars ignore"),
                (packet(1, SETTINGS) + frame(), "The picture's settings have flags 0x0 and a size of 0.0 x 0.0"),
                (frame(), "A picture came before its settings"),
                (settings() + packet(0, b"\0\0\0\1\x41"), "The first picture isn't a whole one"),
                (settings() + frame() + packet(5), "The picture's sign of life is of kind 5, and /info asks for 2")]:
            with self.subTest(mistake):
                self.check(data, mistake)


def frame():
    return packet(0, FRAME)


def packet(kind, body=b"", flags=0, size=(0, 0)):
    return struct.pack("<IBxBx8xff104x", len(body), kind, flags, *size) + body


def settings():
    return packet(1, SETTINGS, 4, (1280, 480))
