# Sound: playing what comes in from a buffer at the car's own speed, and the microphone

import array
import asyncio
import itertools
import math
import struct
import wave

# Bits of audioFormat that the car's /info names, as catplay and xcertplay read them: samples a second, and channels
FORMATS = {
    1 << 2: (8000, 1),
    1 << 4: (16000, 1),
    1 << 6: (24000, 1),
    1 << 10: (44100, 1),
    1 << 11: (44100, 2),
    1 << 14: (48000, 1),
    1 << 15: (48000, 2),
}

# RTP, as catplay sends it to real cars: version, type, number from 0, time in samples, source. The samples are
# big-endian, to the car and from it. For the microphone that's a guess: 2:2649 prints bytes that read better the other
# way around, though it doesn't say from where
HEADER = struct.Struct(">BBHII")

# Seconds. A guess: a user of catplay counted 55 packets of 7.5 ms in another car, and the original software starts with
# 50 (2:2492)
BUFFER = 0.4125
MICROPHONE_PACKET = 0.008  # 2:2648
SPEED = 1 + 50e-6  # Off on purpose. Fast and not slow is chosen, so an unheeded one runs dry
TONE = 440  # What the microphone hears. Chosen


class Buffer:
    def __init__(self, rate, latency):
        self.lost = 0
        self.over = 0
        self.packets = 0
        self.ran_dry = 0

        self.latency = latency
        self.speed = rate * SPEED

        self.first = None  # A packet's time in samples, and the moment that it's played
        self.start = None

    def take(self, number, samples, now):
        self.lost += (number - self.packets - self.lost) % 2**16
        self.packets += 1

        if self.first is None:
            self.first = samples
            self.start = now + self.latency

        early = (samples - self.first) % 2**32 / self.speed - (now - self.start)
        if early < 0:
            self.ran_dry += 1
            self.first = samples
            self.start = now + self.latency
        elif early > BUFFER:
            self.over += 1


async def play(end, kind, buffer, output):
    loop = asyncio.get_running_loop()

    while True:
        packet = await loop.sock_recv(end, 65536)
        if packet[:2] != bytes([0x80, kind]):
            raise ValueError(f"No sound of type {kind} starts with {packet[:2].hex()}")

        _, _, number, samples, _ = HEADER.unpack_from(packet)
        buffer.take(number, samples, loop.time())

        output.writeframes(swap(packet[HEADER.size:]))


async def speak(end, phone, kind, rate):
    loop = asyncio.get_running_loop()
    samples = int(rate * MICROPHONE_PACKET)
    start = loop.time()

    for number in itertools.count():
        first = number * samples
        await asyncio.sleep(start + first / (rate * SPEED) - loop.time())

        tone = array.array("h", (int(8000 * math.sin(2 * math.pi * TONE * sample / rate))
                                 for sample in range(first, first + samples)))
        await loop.sock_sendto(end, HEADER.pack(0x80, kind, number % 2**16, first % 2**32, 0) + swap(tone), phone)


def swap(samples):
    samples = array.array("h", samples)
    samples.byteswap()

    return samples.tobytes()


def write_wav(path, rate, channels):
    output = wave.open(path, "wb")
    output.setframerate(rate)
    output.setnchannels(channels)
    output.setsampwidth(2)

    return output
