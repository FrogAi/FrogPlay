# Offering and finding a service, against packets that were put together by hand

import struct
import unittest

from unittest import mock

from tests.lexus import mdns, phone

FOUND = b"".join([
    bytes.fromhex("0000 8400 0000 0001 0000 0003"),
    b"\x0d_carplay-ctrl\x04_tcp\x05local\x00", struct.pack(">HHIH", 12, 1, 120, 8), b"\x05Phone\xc0\x0c",
    b"\xc0\x30", struct.pack(">HHIH3H", 33, 0x8001, 120, 14, 0, 0, 5000), b"\x05phone\xc0\x1f",
    b"\xc0\x4a", struct.pack(">HHIH", 28, 0x8001, 120, 16), b"\xfe\x80", bytes(13), b"\x01",
    b"\xc0\x30", struct.pack(">HHIH", 16, 0x8001, 120, 4), b"\x03a=1"])
OFFERED = b"".join([
    bytes.fromhex("0000 8400 0000 0004 0000 0000"),
    b"\x02_a\x04_tcp\x05local\x00", struct.pack(">HHIH", 12, 1, 120, 19), b"\x03Car\x02_a\x04_tcp\x05local\x00",
    b"\x03Car\x02_a\x04_tcp\x05local\x00", struct.pack(">HHIH3H", 33, 0x8001, 120, 18, 0, 0, 7000),
    b"\x04host\x05local\x00",
    b"\x03Car\x02_a\x04_tcp\x05local\x00", struct.pack(">HHIH", 16, 0x8001, 120, 8), b"\x03a=1\x03b=2",
    b"\x04host\x05local\x00", struct.pack(">HHIH", 28, 0x8001, 120, 16), b"\xfe\x80", bytes(13), b"\x02"])


class Names(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.addCleanup(phone.own_network())
        self.names = mdns.Names("fe80::2", 1)
        self.addCleanup(self.names.socket.close)

    async def test_finds_shortened_names(self):
        self.names.take(FOUND)

        self.assertEqual(await self.names.find(("_carplay-ctrl", "_tcp", "local")), ("fe80::1", 5000, b"\x03a=1"))

    async def test_learns_nothing_from_a_question(self):
        self.names.take(FOUND[:2] + bytes(2) + FOUND[4:])

        self.assertEqual(self.names.known, {})

    async def test_offers(self):
        with mock.patch.object(self.names, "send") as send:
            self.names.offer(("_a", "_tcp", "local"), "Car", ("host", "local"), 7000, ["a=1", "b=2"])

        send.assert_called_once_with(OFFERED)
