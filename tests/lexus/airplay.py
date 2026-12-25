# CarPlay: the car's answers on port 7000, and what it asks for over the connection to its eventPort

import asyncio
import contextlib
import itertools
import math
import os

from tests.lexus import clock, hands, link, modes, picture, sound, web

HUNG_UP = contextlib.suppress(asyncio.IncompleteReadError, ConnectionError)
PICTURE = 110  # 3:1452

# What the phone says about itself in its first SETUP (3:777 to 3:797), and what only a protected session needs
ABOUT = {"deviceID", "et", "features", "macAddress", "model", "name", "osBuildVersion", "sessionUUID", "sourceVersion",
         "timingPort"}
PROTECTED = {"eiv", "ekey"}

# The commands of a phone, from catplay, and `updateVocoderInfo`, which a real iPhone sent in a call
COMMANDS = {
    "disableBluetooth", "duckAudio", "hidSetInputMode", "modesChanged", "performHapticFeedback", "requestUI",
    "suggestUI", "unduckAudio", "updateVocoderInfo"}

# What a car that wants the chip's proof doesn't answer without it: the phone's first request, or the one behind that
REFUSES = {
    "at-once": "SETUP",
    "later": "GET",
}

ENDS_AFTER = 0.05  # Seconds a stream goes on after its TEARDOWN, so what was on its way still counts. Chosen
HANGS_UP_AFTER = 30  # Seconds without a request. A guess, from three other cars in catplay's issues 64, 75 and 78

# Seconds until an answer, from 3:771 to 3:1104, 2:1150 to 2:1165 and 2:2446 to 2:2489. For a sound with the microphone
# it's the longest of the 14 in start 2
AUTH_SETUP_AFTER = 0.5
CALLS_BEFORE = 0.01
COMMANDS_AFTER = 0.11
INFO_AFTER = 0.02
LATE_AFTER = 11  # Longer than the 10 s that CatPlay gives an answer
MICROPHONE_AFTER = 0.28
PICTURE_AFTER = 0.02
RECORD_AFTER = 0.07
REFUSES_AFTER = 0.5  # Chosen: nothing else comes from the car by then, so the phone has to go on by itself
SETUP_AFTER = 0.01
SOUND_AFTER = 0.49


class Session:
    def __init__(self, car):
        self.connected = asyncio.get_running_loop().time()
        self.recorded = -math.inf

        # Without protection the picture is scrambled all the same, from a key of zeros: catplay does so with real cars
        self.key = bytes(16)

        self.car = car
        self.caller = asyncio.get_running_loop().create_future()
        self.asks = asyncio.Lock()
        self.changes = asyncio.Lock()
        self.clock = None
        self.does = None
        self.hands = None
        self.modes = modes.Modes(car.info, car.report)
        self.numbers = itertools.count(1)
        self.phone = None
        self.unlock = None

        self.films = {}
        self.jobs = []
        self.speeds = {}
        self.streams = {}

    async def answer(self, method, path, body):
        loop = asyncio.get_running_loop()

        match method, path:
            case "GET", "/info":
                await asyncio.sleep(INFO_AFTER)
                return self.car.info
            case "POST", "/auth-setup":
                answer, self.unlock = self.car.chip.answer_auth_setup(body)

                await asyncio.sleep(self.connected + AUTH_SETUP_AFTER - loop.time())
                return answer
            case "POST", "/command":
                if body["type"] not in COMMANDS:
                    self.car.report(f"No phone sends the command {body['type']}")
                elif body["type"] == "modesChanged":
                    self.modes.hear(body["params"])
                # That the car then shows its own screen is a guess, from what the icon is for
                elif body["type"] == "requestUI":
                    self.start(self.jobs, self.does.act("take", "screen"))

                await asyncio.sleep(self.recorded + COMMANDS_AFTER - loop.time())
                # Chosen, the hardest case for a phone: in the logs its answer to changeModes never waits for ours
                async with self.changes:
                    pass
            case "POST", "/feedback":
                # That the speeds go out here is a guess, from catplay and xcertplay
                if self.speeds:
                    return {"streams": list(self.speeds.values())}
            case "RECORD", _:
                if self.hands:
                    raise ValueError("The phone sent RECORD twice")
                self.car.unfinished = True

                await asyncio.sleep(RECORD_AFTER)
                self.car.accessory.ask_for_calls()

                await asyncio.sleep(CALLS_BEFORE)
                self.recorded = loop.time()
                self.does = hands.Hands(self.changes, self.command, self.car.info, self.leave, self.modes)
                self.hands = self.start(self.jobs, self.does.run(self.recorded, self.car.at_once, self.car.script))
            case "SETUP", _:
                if "streams" in body:
                    return {"streams": [await self.open(stream) for stream in body["streams"]]}

                return await self.set_up(body)
            # That one without streams ends the session is a guess, from catplay and xcertplay: the logs have none
            case "TEARDOWN", _:
                await asyncio.sleep(ENDS_AFTER)

                if body and "streams" in body:
                    for stream in body["streams"]:
                        self.check_screen(stream)
                        self.close(stream["type"])
                else:
                    self.car.unfinished = False
                    self.end()
            case _:
                raise ValueError(f"The car doesn't know {method} {path}")

        return b""

    def check_screen(self, stream):
        screens = [display["uuid"] for display in self.car.info["displays"]]
        if stream["type"] == PICTURE and stream["uuid"] not in screens:
            self.car.report(f"The car has no screen {stream['uuid']}")

    def close(self, kind):
        self.speeds.pop(kind, None)

        if film := self.films.pop(kind, None):
            film.end()
            self.car.kept.note("car", "picture ended", alive=film.alive, late=film.late, pictures=film.frames)

        for task in self.streams.pop(kind):
            task.cancel()

    # That it goes this way, over the connection to eventPort, is a guess, from catplay: the logs don't say
    async def command(self, kind, **more):
        reader, writer = await self.caller
        body = {
            "type": kind,
            **more,
        }

        # What its own screen wants can come while a button is still down
        async with self.asks:
            self.car.kept.note("car", "POST /command", body=body)
            web.write(writer, "POST /command RTSP/1.0", {
                "Content-Type": web.PROPERTIES,
                "CSeq": next(self.numbers),
            }, web.properties(body))

            first, _, answer = await web.read(reader)
        self.car.kept.note("phone", first, body=answer)
        if first.split()[1] != "200":
            raise ValueError(f"The phone answered {kind} with {first}")

        return answer

    def end(self):
        for kind in list(self.streams):
            self.close(kind)

        # Without its cable the car stops everything at once, and the hands may be the first
        if self.hands and (self.hands.cancelled() or not self.hands.done()):
            self.car.report("The session ended before the car had said all that it wanted")
        self.hands = None

        for job in self.jobs:
            job.cancel()

    async def hold_caller(self, reader, writer):
        with contextlib.closing(writer), HUNG_UP:
            self.caller.set_result((reader, writer))
            await writer.wait_closed()

    # The engine's off, which no phone hears about
    def leave(self):
        for kind in list(self.streams):
            self.close(kind)

        self.car.unfinished = False
        raise link.Unplugged

    async def listen(self, tasks, serve):
        server = await asyncio.start_server(lambda *streams: self.start(tasks, serve(*streams)), self.car.host, 0)
        self.start(tasks, server.serve_forever())

        return server.sockets[0].getsockname()[1]

    async def open(self, stream):
        kind = stream["type"]
        if kind in self.streams:
            raise ValueError(f"The stream of type {kind} is open already")
        self.streams[kind] = []

        # That the car takes a stream that comes too soon is a guess: the logs have none
        if not self.hands:
            self.car.report(f"The phone opened a stream of type {kind} before RECORD")
        self.check_screen(stream)
        self.modes.need(stream)

        if kind == PICTURE:
            return {
                "dataPort": await self.open_picture(stream),
                "type": kind,
            }

        # The original software names no connection for a sound, and the car's answer does (2:2446 to 2:2486)
        connection = stream.get("streamConnectionID", int.from_bytes(os.urandom(8), signed=True))

        return {
            "dataPort": await self.open_sound(stream, connection),
            "streamConnectionID": connection,
            "type": kind,
        }

    async def open_picture(self, stream):
        if not stream["latencyMs"]:
            self.car.report("The phone gives the picture no latency")
        await asyncio.sleep(PICTURE_AFTER)

        self.films[PICTURE] = picture.Film(
            picture.cipher(self.key, stream["streamConnectionID"]), self.clock, list(self.car.screens), self.car.info,
            self.car.report)
        return await self.listen(self.streams[PICTURE], self.show)

    async def open_sound(self, stream, connection):
        kind = stream["type"]
        layout = stream["audioFormat"]
        rate, channels = sound.FORMATS[layout]

        [offered] = [entry for entry in self.car.info["audioFormats"]
                     if (entry["audioType"], entry["type"]) == (stream["audioType"], kind)]
        if not layout & offered["audioOutputFormats"]:
            raise ValueError(f"The car has no format {layout} for {stream['audioType']}")
        if stream.get("input") and not layout & offered.get("audioInputFormats", 0):
            raise ValueError(f"The car has no microphone in format {layout} for {stream['audioType']}")

        end = self.car.open_udp()
        # That it plays the first packet after audioLatencyMs is a guess, from the name
        buffer = sound.Buffer(rate, stream["audioLatencyMs"] / 1000)

        if stream.get("input"):
            await asyncio.sleep(MICROPHONE_AFTER)
            # That the microphone starts right away is a guess, since the log prints one packet a second (2:2648)
            self.start(self.streams[kind], sound.speak(end, self.car.place(self.phone, stream["dataPort"]), kind, rate))
        else:
            await asyncio.sleep(SOUND_AFTER)

        self.speeds[kind] = {
            "sr": buffer.speed,
            "streamConnectionID": connection,
            "type": kind,
        }
        self.start(self.streams[kind], self.play(end, kind, buffer, rate, channels))

        return end.getsockname()[1]

    def opens_sound(self, body):
        return any(stream["type"] != PICTURE for stream in body.get("streams", []))

    # Types 100 and 101 come without protection, whatever SETUP says: a guess that rests on catplay alone
    async def play(self, end, kind, buffer, rate, channels):
        path = self.car.kept.name("sound", "wav")

        with end, sound.write_wav(path, rate, channels) as output:
            try:
                await sound.play(end, kind, buffer, output)
            finally:
                self.car.kept.note("car", "sound ended", file=path, lost=buffer.lost, over=buffer.over,
                                   packets=buffer.packets, ran_dry=buffer.ran_dry)

    async def serve(self, reader, writer):
        self.phone, *_ = writer.get_extra_info("peername")

        try:
            with contextlib.closing(writer), HUNG_UP:
                skips_proof = False
                while True:
                    async with asyncio.timeout(HANGS_UP_AFTER):
                        first, headers, body = await web.read(reader)
                    method, path, version = first.split()
                    self.car.kept.note("phone", f"{method} {path}", headers=headers, body=body)

                    if version != "RTSP/1.0":
                        raise ValueError(f"The phone asks for {method} {path} by {version}")
                    if method == "SETUP" and "et" in body:
                        skips_proof = body["et"] == 1
                    # As catplay's issues have it from cars that want to pair or to sign. That it hangs up then is
                    # chosen
                    if skips_proof and method == REFUSES.get(self.car.wants_proof):
                        self.car.unfinished = False
                        await asyncio.sleep(REFUSES_AFTER)
                        self.car.kept.note("car", "refused")
                        web.write(writer, "RTSP/1.0 403 Forbidden", {"CSeq": headers["cseq"]})
                        break
                    if self.car.first_sound and method == "SETUP" and self.opens_sound(body):
                        first_sound, self.car.first_sound = self.car.first_sound, None
                        if first_sound == "never":
                            self.car.unfinished = False
                            await reader.read()
                            break
                        if first_sound == "refused":
                            await asyncio.sleep(REFUSES_AFTER)
                            self.car.kept.note("car", "refused")
                            # Chosen, from RTSP's own list
                            web.write(writer, "RTSP/1.0 453 Not Enough Bandwidth", {"CSeq": headers["cseq"]})
                            continue
                        await asyncio.sleep(LATE_AFTER)

                    answer = await self.answer(method, path, body)
                    self.car.kept.note("car", f"answer to {method} {path}", body=answer)

                    # The server's name, and no Content-Length without a body, is a guess, from catplay
                    headers = {
                        "CSeq": headers["cseq"],
                        "Server": f"AirTunes/{self.car.info['sourceVersion']}",
                    }
                    if isinstance(answer, dict):
                        headers["Content-Type"] = web.PROPERTIES
                        answer = web.properties(answer)
                    elif answer:
                        headers["Content-Type"] = "application/octet-stream"
                    web.write(writer, "RTSP/1.0 200 OK", headers, answer)
        finally:
            self.end()

    async def set_up(self, body):
        if self.clock:
            raise ValueError("The phone sent a second SETUP without streams")

        needs = ABOUT
        if body["et"] == 16:
            needs = ABOUT | PROTECTED
        if missing := needs - body.keys():
            self.car.report(f"The phone's SETUP lacks {', '.join(sorted(missing))}")

        if body["et"] == 16:
            self.key = self.unlock.update(body["ekey"])  # As catplay does it

        await asyncio.sleep(SETUP_AFTER)

        end = self.car.open_udp()
        self.clock = clock.Clock(end, self.car.place(self.phone, body["timingPort"]), self.car.kept)
        self.start(self.jobs, self.clock.ask())

        return {
            "eventPort": await self.listen(self.jobs, self.hold_caller),
            "timingPort": end.getsockname()[1],
        }

    async def show(self, reader, writer):
        path = self.car.kept.name("picture", "h264")
        self.car.kept.note("phone", "picture", file=path)

        film = self.films[PICTURE]
        with contextlib.closing(writer), HUNG_UP, open(path, "wb", 0) as output:
            film.outputs.append(output)
            await film.keep(reader)

    def start(self, tasks, job):
        tasks.append(self.car.tasks.create_task(job))

        return tasks[-1]
