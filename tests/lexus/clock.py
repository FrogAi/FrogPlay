# The clock: the car keeps asking the phone for its time

import asyncio
import contextlib
import itertools
import struct
import time

# As catplay and UxPlay do it, both tried with real iPhones: a kind, 7 for the length, and three times of 64 bits
PACKET = struct.Struct(">BBHI3Q")

ANSWER = 211
QUESTION = 210

SECONDS_TO_1970 = 2208988800  # RFC 5905

# Seconds, but for the first. A guess, from catplay's receiving side
FIRST_QUESTIONS = 5
ASKS_FIRST_EVERY = 0.05
ASKS_THEN_EVERY = 1
GIVES_UP_AFTER = 10

# The one that nobody sets. WSL sets its wall clock back by up to 0.7 s, twice a minute at times, and lets the usual
# steady one run up to 1.5% too fast, as if the car's speakers did
STEADY = time.CLOCK_MONOTONIC_RAW
# The wall clock as this one was 0
BEGAN = time.time() - time.clock_gettime(STEADY)


class Clock:
    def __init__(self, end, phone, kept):
        self.ahead = None  # The phone's clock before the car's, in seconds

        self.asked = set()

        self.end = end
        self.kept = kept
        self.phone = phone

    async def ask(self):
        loop = asyncio.get_running_loop()
        heard = loop.time()

        with self.end:
            for number in itertools.count(1):
                question = stamp()
                self.asked.add(question)
                await loop.sock_sendto(self.end, PACKET.pack(0x80, QUESTION, 7, 0, 0, 0, question), self.phone)

                if number < FIRST_QUESTIONS:
                    wait = ASKS_FIRST_EVERY
                else:
                    wait = ASKS_THEN_EVERY

                with contextlib.suppress(TimeoutError):
                    async with asyncio.timeout(wait):
                        while True:
                            self.take(await loop.sock_recv(self.end, 1500))
                            heard = loop.time()

                if loop.time() > heard + GIVES_UP_AFTER:
                    raise TimeoutError("The phone doesn't answer the clock")

    def take(self, packet):
        arrived = stamp()
        version, kind, length, _, asked, received, answered = PACKET.unpack(packet)

        # The phone counts from 1900 here, though not in the times of its pictures, as UxPlay reads real iPhones
        if (version, kind, length) != (0x80, ANSWER, 7) or asked not in self.asked or not (
                SECONDS_TO_1970 << 32 <= received <= answered):
            raise ValueError(f"No answer to the clock: {packet.hex()}")
        self.asked.remove(asked)

        self.ahead = (received - asked + answered - arrived) / 2 / 2**32
        self.kept.note("phone", "time", ahead=self.ahead)


def now():
    return BEGAN + time.clock_gettime(STEADY)


def stamp():
    return int((now() + SECONDS_TO_1970) * 2**32)
