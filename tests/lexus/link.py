# The car's end of the iAP2 link: the greeting, acknowledging, sending again, and messages out of packets

import asyncio
import collections
import os
import socket
import stat
import struct
import threading

from tests.lexus import iap2

CONTROL = 1
FILES = 2

PIECE = 512  # The most that one packet of fast USB holds, so what a car gets at once

ACKNOWLEDGE_AFTER = 0.01  # Seconds, as the logs show it (3:705), though the car offers 22 ms
OWES_AT_MOST = 3  # Packets, 3:550
RESEND_AFTER = 2  # 3:552
RESENDS = 2  # 3:549


class Unplugged(Exception):
    pass


# Each session's ID, kind and version (3:557 and 3:558)
SESSIONS = bytes([CONTROL, 0, 2, FILES, 1, 2])


class Link:
    def __init__(self, path):
        self.end = open_end(path)
        self.owed = 0
        self.received = 0
        self.sent = os.urandom(1)[0]

        self.arrived = collections.deque()
        self.pieces = asyncio.Queue()
        self.unacknowledged = {}

        self.buffer = bytearray()
        self.messages = bytearray()

    def acknowledge(self):
        self.owed = 0
        self.write(iap2.packet(iap2.ACK, self.sent, self.received))

    async def keep_up(self):
        loop = asyncio.get_running_loop()

        while True:
            await asyncio.sleep(ACKNOWLEDGE_AFTER)

            if self.owed:
                self.acknowledge()

            for number, (packet, sent_at, resends) in self.unacknowledged.items():
                if loop.time() < sent_at + RESEND_AFTER:
                    continue
                if resends == RESENDS:
                    raise TimeoutError(f"The phone never acknowledged packet {number}")

                self.unacknowledged[number] = packet, loop.time(), resends + 1
                self.write(packet)

    async def next_piece(self):
        piece = await self.pieces.get()
        if not piece:
            raise Unplugged

        self.buffer += piece

    async def open(self):
        threading.Thread(args=[asyncio.get_running_loop()], daemon=True, target=self.read).start()

        self.write(iap2.GREETING)
        while len(self.buffer) < len(iap2.GREETING):
            await self.next_piece()

        if not self.buffer.startswith(iap2.GREETING):
            raise ValueError(f"The phone greets with {self.buffer.hex()}")
        del self.buffer[:len(iap2.GREETING)]

        # Version, packets on the way, longest packet, sends again after, acknowledges after, resends, and packets until
        # it acknowledges (3:547 to 3:556)
        self.send_packet(
            iap2.SYN, 0, struct.pack(">BBHHHBB", 1, 5, 65535, 2000, 22, RESENDS, OWES_AT_MOST) + SESSIONS)

    def read(self, loop):
        piece = None
        while piece != b"":
            try:
                piece = os.read(self.end, PIECE)
            except OSError:
                piece = b""  # What a pulled cable looks like on a device

            try:
                loop.call_soon_threadsafe(self.pieces.put_nowait, piece)
            except RuntimeError:
                return  # The car is done, and the phone still had something to say

    async def receive(self):
        while not self.arrived:
            while packet := iap2.take_packet(self.buffer):
                self.take(*packet)

            if not self.arrived:
                await self.next_piece()

        return self.arrived.popleft()

    def send(self, session, payload):
        self.send_packet(iap2.ACK, session, payload)

    def send_packet(self, control, session, payload):
        self.owed = 0
        self.sent = (self.sent + 1) % 256

        packet = iap2.packet(control, self.sent, self.received, session, payload)
        self.unacknowledged[self.sent] = packet, asyncio.get_running_loop().time(), 0
        self.write(packet)

    # That the car refuses each of these is a guess, but for the number: LIVI's end of the link does
    def take(self, control, number, acknowledged, session, payload):
        if (self.sent - acknowledged) % 256 >= 128:
            raise ValueError(f"The phone acknowledges packet {acknowledged}, and {self.sent} was the last")
        for sent in list(self.unacknowledged):
            if (acknowledged - sent) % 256 < 128:
                del self.unacknowledged[sent]

        if control == iap2.ACK | iap2.SYN and payload.endswith(SESSIONS):
            self.owed += 1
            self.received = number
            return
        if control != iap2.ACK or bool(payload) != (session in (CONTROL, FILES)):
            raise ValueError(f"Packet {number} has control {control:#x}, session {session} and {payload.hex()}")

        if not payload:
            return
        self.owed += 1

        if number == self.received:
            return  # Sent again

        if number != (self.received + 1) % 256:
            raise ValueError(f"Packet {number} came after packet {self.received}")
        self.received = number

        if self.owed == OWES_AT_MOST:
            self.acknowledge()

        if session == FILES:
            self.arrived.append((FILES, None, payload))
            return

        self.messages += payload
        while message := iap2.take_message(self.messages):
            self.arrived.append((CONTROL, *message))

    def write(self, data):
        try:
            os.write(self.end, data)
        except OSError as error:
            raise Unplugged from error


def open_end(path):
    if stat.S_ISSOCK(os.stat(path).st_mode):
        end = socket.socket(socket.AF_UNIX)
        end.connect(path)
        return end.detach()

    return os.open(path, os.O_RDWR)
