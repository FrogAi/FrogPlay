# The car's end of the iAP2 link over a file, against bytes that were put together by hand

import asyncio
import os
import tty
import unittest

from unittest import mock

from tests.lexus import iap2, link

ACKNOWLEDGES = bytes.fromhex("ff5a0009402a0b0029")
WHO_ARE_YOU = bytes.fromhex("ff5a0010400b2a0121 404000061d00 5d")

# Both sides' first bytes, with the settings of 3:547 to 3:558. The car starts at 42, and the phone at 10
CAR_OPENS = bytes.fromhex("ff550200ee10 ff5a001a802a0000e3 0105ffff07d00016020301000202010202")
PHONE_OPENS = bytes.fromhex("ff550200ee10 ff5a001ac00a2a0099 0105ffff07d00016020301000202010202")


class Link(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.phone, end = os.openpty()
        self.addCleanup(os.close, end)
        tty.setraw(end)

        with mock.patch("os.urandom", return_value=b"\x29"):
            self.link = link.Link(os.ttyname(end))

        os.write(self.phone, PHONE_OPENS)
        await self.link.open()
        self.opening = os.read(self.phone, 6) + os.read(self.phone, 100)  # A terminal gives each write by itself

    async def asyncTearDown(self):
        os.close(self.phone)

        with self.assertRaises(link.Unplugged):
            await self.hear()

    async def hear(self, *packets):
        for packet in packets:
            os.write(self.phone, packet)

        return await asyncio.wait_for(self.link.receive(), 1)

    async def test_acknowledges_by_itself(self):
        await self.hear(WHO_ARE_YOU)
        with self.assertRaises(TimeoutError):
            await asyncio.wait_for(self.link.keep_up(), 0.05)

        self.assertEqual(os.read(self.phone, 100), ACKNOWLEDGES)

    async def test_opens(self):
        self.assertEqual(self.opening, CAR_OPENS)
        self.assertEqual(await self.hear(WHO_ARE_YOU), (link.CONTROL, 0x1D00, b""))

    async def test_gives_up_after_two_resends(self):
        await self.hear(WHO_ARE_YOU)
        self.link.send(link.CONTROL, iap2.message(0x1D01, []))
        packet = os.read(self.phone, 100)

        with mock.patch.object(link, "RESEND_AFTER", 0), self.assertRaisesRegex(TimeoutError, "43"):
            await self.link.keep_up()

        self.assertEqual(os.read(self.phone, 100), packet * 2)

    async def test_message_across_packets(self):
        message = iap2.message(0x5001, [(0, bytes(range(200)))])

        heard = await self.hear(
            iap2.packet(iap2.ACK, 11, 42, link.CONTROL, message[:5]),
            iap2.packet(iap2.ACK, 12, 42, link.CONTROL, message[5:]))

        self.assertEqual(heard, (link.CONTROL, 0x5001, message[6:]))

    async def test_message_that_fills_its_pieces(self):
        for number, pieces in [(11, 1), (12, 2)]:
            with self.subTest(pieces=pieces):
                message = iap2.message(0x5001, [(0, bytes(pieces * link.PIECE - 20))])
                packet = iap2.packet(iap2.ACK, number, 42, link.CONTROL, message)

                self.assertEqual(len(packet), pieces * link.PIECE)
                self.assertEqual(await self.hear(packet), (link.CONTROL, 0x5001, message[6:]))

    async def test_refuses(self):
        for what, packet in [
                ("an acknowledgement of nothing", iap2.packet(iap2.ACK, 10, 43)),
                ("another session", iap2.packet(iap2.ACK, 11, 42, 3, b"1")),
                ("a reset", iap2.packet(0x10, 10, 42))]:
            with self.subTest(what), self.assertRaises(ValueError):
                await self.hear(packet)
