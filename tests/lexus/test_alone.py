# The car, started from its command line, through whole sessions with a made-up iPhone

import asyncio
import json
import os
import pathlib
import plistlib
import re
import struct
import subprocess
import sys
import tempfile
import unittest
import wave

from unittest import mock

from tests.lexus import car, mdns, phone

INFO = pathlib.Path(__file__).with_name("info.plist")

MUSIC = [number * 37 % 20000 - 10000 for number in range(14400)]
SPEECH = [number * 91 % 16000 - 8000 for number in range(7200)]


class Alone(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.addClassCleanup(phone.own_network())

        cls.film = pathlib.Path(cls.enterClassContext(tempfile.TemporaryDirectory()), "film.h264")
        subprocess.run([
            "ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=0.5:rate=60:size=320x120", "-c:v",
            "libx264", "-pix_fmt", "yuv420p", "-bsf:v", "filter_units=remove_types=6", cls.film], check=True)

    def setUp(self):
        self.folder = pathlib.Path(self.enterContext(tempfile.TemporaryDirectory()))

    def ask_early(self, visit):
        self.drive(visit, early=(phone.ADDRESS, phone.PORT))

    def check_early(self):
        async def visit(guest):
            nonlocal asked

            await guest.listen_for_connect()
            await guest.sign_in(20)
            await asyncio.sleep(0.6)  # The car offers itself after 0.31, and asks in the usual way 1.11 later
            asked = guest.asked.qsize()

        asked = None
        with self.assertRaisesRegex(ValueError, "ended before"):
            self.ask_early(visit)

        self.assertEqual([line["early"] for line in self.kept() if "early" in line], [True])
        self.assertEqual(asked, 1)

    def check_media(self):
        self.assertEqual(pictures(self.folder / "kept" / "picture-1.h264"), pictures(self.film))

        for name, rate, channels, samples in [("sound-1.wav", 48000, 2, MUSIC), ("sound-2.wav", 24000, 1, SPEECH)]:
            with wave.open(str(self.folder / "kept" / name)) as sound:
                self.assertEqual((sound.getframerate(), sound.getnchannels()), (rate, channels))
                self.assertEqual(sound.readframes(sound.getnframes()), struct.pack(f"<{len(samples)}h", *samples))

    def check_record(self):
        lines = self.kept()
        times = [line["time"] for line in lines]
        # Whether it ran dry is up to this PC here, since the phone sends it all at once. test_sound.py has that
        sounds = [(line["packets"], line["lost"], line["over"]) for line in lines if line["what"] == "sound ended"]
        [film] = [line for line in lines if line["what"] == "picture ended"]
        said = [line["what"] for line in lines if line["from"] == "phone"]

        self.assertEqual(times, sorted(times))
        self.assertEqual(sounds, [(40, 0, 0), (40, 0, 0)])
        self.assertEqual((film["alive"], film["pictures"]), (1, 30))
        self.assertLess(abs(film["late"]), 0.5)
        # Pictures have a connection of their own, so the first one may come before or after the question behind it
        self.assertEqual([what for what in said if what not in ("RTSP/1.0 200 OK", "picture", "time")], [
            "1D00", "1D02", "AA00", "AA02", "AA05", "4E0C", "file", "file", "HTTP/1.1 200 OK", "POST /auth-setup",
            "SETUP /1", "GET /info", "RECORD /1", "POST /command", "POST /command", "SETUP /1", "POST /feedback",
            "TEARDOWN /1", "POST /command", "POST /command", "SETUP /1", "POST /feedback", "TEARDOWN /1",
            "POST /command", "SETUP /1", "POST /feedback", "TEARDOWN /1", "TEARDOWN /1"])

    def check_session(self, commands, lengths, protected, script, *options):
        async def drive(end, kept):
            program = await asyncio.create_subprocess_exec(
                sys.executable, "-m", "tests.lexus", end, "car", INFO, kept, "--script", self.folder / "script",
                *options, env={
                    **os.environ,
                    "PATH": f"{self.folder}:{os.environ['PATH']}",
                })
            self.assertEqual(await program.wait(), 0)

        async def visit(guest):
            await self.greet(guest, lengths)
            await self.set_up(guest, protected)

            seen = []
            while "requestUI" not in [command["type"] for command in seen]:
                seen.append(await guest.commands.get())

            await self.show(guest)
            while len(seen) < len(commands):
                seen.append(await guest.commands.get())

            await self.play(guest)
            await self.talk(guest)
            await guest.ask("TEARDOWN", "/1")

            self.assertEqual(seen, commands)

        (self.folder / "script").write_text(script)
        asyncio.run(phone.meet(self.folder, drive, visit))

        self.check_media()
        self.check_record()

    def drive(self, visit, **options):
        asyncio.run(phone.meet(self.folder, lambda end, kept: car.Car(
            end, "car", plistlib.loads(INFO.read_bytes()), kept, **options).run(), visit))

    async def greet(self, guest, lengths):
        challenge, signature = lengths

        messages = await guest.sign_in(challenge)
        messages += [await guest.messages.get() for _ in range(3)]
        self.assertEqual([(f"{number:04X}", 6 + len(body)) for number, body in messages], [
            ("1D01", 336), ("AA01", 918), ("AA03", 10 + signature), ("AE03", 17), ("6800", 75), ("AE00", 26)])

        # Two songs' pictures, of which the car answers the second
        guest.send(2, bytes.fromhex("800400000000000010000002"))
        guest.send(2, bytes.fromhex("810400000000000010000002"))
        self.assertEqual(await guest.files.get(), bytes.fromhex("8101"))

    async def hand_over(self, guest, screen, sound, speech=0):
        await guest.ask("POST", "/command", phone.modes_changed(screen, screen, sound, sound, 0, speech, 0))

    def kept(self):
        return [json.loads(line) for line in (self.folder / "kept" / "session.jsonl").read_text().splitlines()]

    async def play(self, guest):
        await self.hand_over(guest, 1, 1)
        answer = await guest.ask("SETUP", "/1", {
            "streams": [{
                "audioFormat": 32768,
                "audioLatencyMs": 32,
                "audioType": "media",
                "type": 100,
            }],
        })
        [stream] = answer["streams"]

        end, _ = guest.open_udp()
        with end:
            guest.send_sound(end, stream["dataPort"], MUSIC, 2)

        self.assertEqual(await guest.ask("POST", "/feedback"), {
            "streams": [{
                "sr": 48000 * 1.00005,
                "streamConnectionID": stream["streamConnectionID"],
                "type": 100,
            }],
        })
        await guest.ask("TEARDOWN", "/1", {"streams": [{"type": 100}]})

    async def set_up(self, guest, protected):
        await guest.listen_for_connect()
        self.assertEqual(await guest.be_asked(), ("GET /ctrl-int/1/connect HTTP/1.1", {
            "airplay-receiver-device-id": "2199023255553",
            "host": "None.local.",
            "user-agent": "AirPlay/9.8.7",
        }))

        await guest.connect()
        self.assertEqual(guest.names.known[("Pretend car", "_airplay", "_tcp", "local"), mdns.TEXT], b"".join(
            bytes([len(entry)]) + entry for entry in [
                b"deviceid=02:00:00:00:00:01", b"features=0x22334455,0x11", b"fv=1.2.3", b"flags=0xa",
                b"model=MADE-UP", b"pi=00000000-0000-4000-8000-000000000001", b"srcvers=9.8.7"]))

        self.assertEqual(sorted(await guest.set_up(protected, phone.ABOUT)), ["eventPort", "timingPort"])
        self.assertEqual(await guest.ask("GET", "/info"), plistlib.loads(INFO.read_bytes()))
        await guest.ask("RECORD", "/1")
        await self.hand_over(guest, 2, 2)

    async def show(self, guest):
        stream = {
            "type": 110,
            "uuid": "screen",
        }

        await self.hand_over(guest, 1, 2)
        answer = await guest.ask("SETUP", "/1", {
            "streams": [{
                **stream,
                "latencyMs": 25,
                "streamConnectionID": -5,
            }],
        })
        _, *units = re.split(b"\0\0\0?\1", self.film.read_bytes())
        await guest.send_picture(answer["streams"][0]["dataPort"], -5, units[:2], units[2:])

        self.assertEqual(await guest.ask("POST", "/feedback"), b"")
        await guest.ask("TEARDOWN", "/1", {"streams": [stream]})
        await self.hand_over(guest, 2, 2)

    async def talk(self, guest):
        await self.hand_over(guest, 1, 1, 1)

        end, port = guest.open_udp()
        with end:
            answer = await guest.ask("SETUP", "/1", {
                "streams": [{
                    "audioFormat": 64,
                    "audioLatencyMs": 32,
                    "audioType": "speechRecognition",
                    "dataPort": port,
                    "input": True,
                    "type": 100,
                }],
            })
            guest.send_sound(end, answer["streams"][0]["dataPort"], SPEECH, 1)

            packets = [await asyncio.get_running_loop().sock_recv(end, 2000) for _ in range(5)]
            await guest.ask("POST", "/feedback")
            await guest.ask("TEARDOWN", "/1", {"streams": [{"type": 100}]})

        headers = [struct.unpack_from(">BBHII", packet) for packet in packets]
        heard = struct.unpack(">960h", b"".join(packet[12:] for packet in packets))
        self.assertEqual(headers, [(0x80, 100, number, number * 192, 0) for number in range(5)])
        # A tone that swings far without a jump, so its bytes and packets are in order
        self.assertGreater(max(heard), 7000)
        self.assertLess(max(abs(later - sooner) for sooner, later in zip(heard, heard[1:])), 1000)

    def test_early_ask(self):
        self.check_early()

    def test_early_ask_only_claimed(self):
        with mock.patch.object(car, "request", mock.AsyncMock(return_value="HTTP/1.1 503 Nobody")):
            with self.assertRaisesRegex(AssertionError, "0 != 1"):
                self.check_early()

    def test_early_ask_refused(self):
        async def visit(guest):
            await guest.sign_in(20)
            await asyncio.sleep(0.6)

            await guest.listen_for_connect()
            await guest.be_asked()

            number = None
            while number != 0x5000:
                number, _ = await guest.messages.get()

        with self.assertRaisesRegex(ValueError, "ended before"):
            self.ask_early(visit)

        self.assertEqual([line["what"] for line in self.kept()][-6:], [
            "GET /ctrl-int/1/connect", "refused", "GET /ctrl-int/1/connect", "HTTP/1.1 200 OK", "5000", "mistake"])

    def test_session(self):
        self.check_session([
            change({
                "borrowConstraint": 5,
                "resourceID": 1,
                "takeConstraint": 6,
                "transferPriority": 4,
                "transferType": 1,
            }),
            {"type": "requestUI"},
            change({
                "borrowConstraint": 5,
                "resourceID": 2,
                "takeConstraint": 6,
                "transferPriority": 4,
                "transferType": 1,
            }),
            change({
                "resourceID": 2,
                "transferType": 2,
            }),
            *button("button", 2), *button("media", 2), *button("media", 4), *button("media", 8)], (32, 64), False, """\
1.3 picture
1.32 take sound
1.34 give sound
1.36 back
1.47 previous
1.58 play
1.69 pause
""", "--chip", "newer")

    def test_session_at_once(self):
        window = self.folder / "ffplay"
        window.write_text(f"#!/bin/sh\nexec cat > {self.folder}/window.h264\n")
        window.chmod(0o755)

        self.check_session([
            change({
                "resourceID": 1,
                "transferType": 4,
            }, {
                "resourceID": 2,
                "transferPriority": 7,
                "transferType": 3,
                "unborrowConstraint": 8,
            }),
            {"type": "requestUI"}, report("touchpad", b"\x01\x0a\x00\xc8\x00"),
            report("touchpad", b"\x00\x0a\x00\xc8\x00"), *button("button", 1), *button("media", 1), siri(2), siri(3)],
            (20, 128), True, """\
0.3 touch 10 200
0.35 lift
0.4 press
0.51 next
0.62 siri
""", "--at-once", "--window")

        self.assertEqual(pictures(self.folder / "window.h264"), pictures(self.film))

    def test_streams_before_modes_changed(self):
        async def visit(guest):
            await self.greet(guest, (20, 128))
            await self.set_up(guest, True)
            await self.show(guest)
            await self.play(guest)
            await self.talk(guest)

            await guest.commands.get()
            await guest.ask("TEARDOWN", "/1")

        with mock.patch.object(self, "hand_over"):
            with self.assertRaises(ValueError) as raised:
                self.drive(visit)

        self.assertEqual(str(raised.exception).splitlines(), [
            "The phone opened a stream of type 110 while the car still had the screen",
            "The phone opened a stream of type 100 while the car still had the main sound",
            "The phone opened a stream of type 100 while the car still had the main sound",
            "The phone opened Siri's sound without saying that it speaks"])
        self.check_media()

    def test_unplugged_too_soon(self):
        async def visit(guest):
            await self.greet(guest, (20, 128))
            await self.set_up(guest, True)

        with self.assertRaises(ValueError) as raised:
            self.drive(visit)

        self.assertEqual(str(raised.exception).splitlines(), [
            "The session ended before the car had said all that it wanted",
            "It ended before the phone had ended a session"])


def button(uuid, bit):
    return [report(uuid, bytes([bit])), report(uuid, b"\0")]


def change(*resources):
    return {
        "params": {"resources": list(resources)},
        "type": "changeModes",
    }


def pictures(film):
    return subprocess.run([
        "ffmpeg", "-loglevel", "error", "-i", film, "-f", "framemd5", "-"], capture_output=True, check=True).stdout


def report(uuid, data):
    return {
        "hidReport": data,
        "type": "hidSendReport",
        "uuid": uuid,
    }


def siri(action):
    return {
        "params": {"siriAction": action},
        "type": "requestSiri",
    }
