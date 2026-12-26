# The car against the recorded starts: a made-up iPhone asks what the original software asked, and gets the same answers

import asyncio
import json
import os
import pathlib
import plistlib
import tempfile
import unittest

from tests.lexus import airplay, car, phone, recording

FOLDER = os.environ.get("LEXUS_RECORDING")

NEW_EACH_TIME = {"dataPort", "eventPort", "streamConnectionID", "timingPort"}

# The settings of a picture, and a whole one, which the logs don't show
PICTURE = [bytes.fromhex("6764001f"), bytes.fromhex("68ee3cb0")], [bytes.fromhex("6588")]

# What the original software sends on the files' session: the offer of a picture, and 2 bytes that no log shows
FILES = {
    2: bytes(2),
    12: b"\x80\x04" + bytes(10),
}


@unittest.skipUnless(FOLDER, "LEXUS_RECORDING doesn't name the folder with the recorded starts")
class Recording(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.addClassCleanup(phone.own_network())

    def follow(self, start, at_once, script):
        async def visit(guest):
            await guest.listen_for_connect()
            await guest.plugged_in.wait()
            await asyncio.gather(self.follow_packets(guest, packets), self.follow_steps(guest, info, steps))

        info = plistlib.loads(pathlib.Path(FOLDER, "info.plist").read_bytes())
        packets, steps = recording.read(pathlib.Path(FOLDER, f"start-{start}.txt"))
        info["displays"][0]["uuid"] = "11"  # As it reads in the log, where it's hidden

        with tempfile.TemporaryDirectory() as folder:
            asyncio.run(phone.meet(folder, lambda end, kept: car.Car(
                end, "car", info, kept, at_once=at_once, script=script).run(), visit))
            kept = pathlib.Path(folder, "kept", "session.jsonl").read_text()

        asked = [f"{step[1]} {step[2]}" for step in steps if step[0] == "ask"] + ["TEARDOWN /1"]
        lines = [json.loads(line) for line in kept.splitlines()]
        self.assertEqual([line["what"] for line in lines if line["what"] in asked and line["from"] == "phone"], asked)

    async def follow_packets(self, guest, packets):
        for side, what, length in packets:
            if side == "send":
                if what == "file":
                    guest.send(2, FILES[length])
                else:
                    guest.say(int(what, 16), length)
            elif what == "file":
                self.assertEqual(len(await guest.files.get()), length)
            else:
                number, body = await guest.messages.get()
                self.assertEqual(f"{number:04X}", what)
                # The made-up car asks for less about a song, as tests/lexus/accessory.py says
                if number != 0x5000:
                    self.assertEqual(6 + len(body), length)

        self.assertTrue(guest.files.empty())
        self.assertTrue(guest.messages.empty())

    async def follow_steps(self, guest, info, steps):
        for step in steps:
            match step:
                case "answer", logged:
                    self.assertEqual(hide(opened), hide(logged))
                case "ask", "GET", "/info", _:
                    self.assertEqual(await guest.ask("GET", "/info"), info)
                case "ask", "POST", "/auth-setup", _:
                    pass  # Goes out with the first SETUP, which needs what it's answered
                case "ask", "POST", "/feedback", _:
                    speeds = await guest.ask("POST", "/feedback")
                case "ask", "SETUP", path, body:
                    if "streams" in body:
                        opened = await guest.ask("SETUP", path, body)

                        if body["streams"][0]["type"] == airplay.PICTURE:
                            await guest.send_picture(
                                opened["streams"][0]["dataPort"], body["streams"][0]["streamConnectionID"], *PICTURE)
                    else:
                        opened = await guest.set_up(True, body)
                case "ask", method, path, body:
                    self.assertEqual(await guest.ask(method, path, body), b"")
                case "changeModes", logged:
                    command = await guest.commands.get()
                    self.assertEqual({
                        resource["resourceID"]: resource["transferType"] for resource in command["params"]["resources"]
                    }, logged)
                case "connect", [request, *logged]:
                    first, headers = await guest.be_asked()
                    self.assertEqual(first, request)
                    self.assertEqual([f"Host: {headers['host']}", f"User-Agent: {headers['user-agent']}"], logged)
                    await guest.connect()
                case ("requestUI",):
                    self.assertEqual(await guest.commands.get(), {"type": "requestUI"})
                case "speed", logged:
                    [stream] = speeds["streams"]
                    self.assertAlmostEqual(stream["sr"], logged, delta=logged * 0.0001)

        self.assertTrue(guest.commands.empty())
        await guest.ask("TEARDOWN", "/1")

    def test_start_1(self):
        self.follow(1, False, [("1.3", "picture")])

    def test_start_2(self):
        self.follow(2, True, [])

    def test_start_3(self):
        self.follow(3, False, [("1.3", "picture")])


def hide(answer):
    if "streams" in answer:
        return {"streams": [hide(stream) for stream in answer["streams"]]}

    return answer | {name: type(answer[name]) for name in NEW_EACH_TIME & answer.keys()}
