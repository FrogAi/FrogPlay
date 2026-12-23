# How the car's buffer fares over twenty minutes of music that's sent at different speeds

import unittest

from tests.lexus import sound


class Buffer(unittest.TestCase):
    def play(self, rate):
        buffer = sound.Buffer(48000, 0.032)
        for number in range(160000):
            samples = number * 360
            buffer.take(number % 2**16, (2**32 - 1000 + samples) % 2**32, samples / rate)

        return buffer

    def test_at_the_speed_it_reports(self):
        buffer = self.play(48002.4)

        self.assertEqual((buffer.lost, buffer.over, buffer.ran_dry), (0, 0, 0))

    def test_at_the_speed_it_should_have(self):
        buffer = self.play(48000)

        # 50 millionths empty the first 32 ms after 640 s, and the next 32 ms after 1280
        self.assertEqual((buffer.over, buffer.ran_dry), (0, 1))

    def test_too_fast(self):
        buffer = self.play(48100)

        self.assertGreater(buffer.over, 0)
        self.assertEqual(buffer.ran_dry, 0)
