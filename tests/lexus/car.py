# The pretend Lexus: its parts, in the order and with the times of the recorded starts

import asyncio
import contextlib
import socket

from tests.lexus import accessory, airplay, chip, kept, link, mdns, picture, web

PORT = 7000  # 3:770

# Seconds, from 3:646 to 3:730, 3:742 and 3:752
ASKS_AFTER = 1.11
OFFERS_AFTER = 0.31
SONG_AFTER = 0.02


class Car:
    def __init__(self, end, interface, info, folder, at_once=False, chip_kind="older", early=None,
                 first_sound=None, script=(), wants_proof=None, window=False):
        self.at_once = at_once
        self.unfinished = True  # Until the phone has ended a session by itself, or the car leaves or refuses it
        self.window = window

        self.address = None
        self.host = None
        self.info = info
        self.interface = interface

        self.early = early
        self.first_sound = first_sound
        self.mistakes = []
        self.screens = []
        self.script = script
        self.wants_proof = wants_proof

        self.chip = chip.Chip(chip_kind)
        self.kept = kept.Kept(folder)
        self.link = link.Link(end)
        self.tasks = None

        self.accessory = accessory.Accessory(self.link, self.chip, info, self.kept, self.report)

    async def ask(self, address, port, **more):
        # 3:743 to 3:746
        headers = {
            "Host": "None.local.",
            "User-Agent": f"AirPlay/{self.info['sourceVersion']}",
            "AirPlay-Receiver-Device-ID": int(self.info["deviceID"].replace(":", ""), 16),
        }

        self.kept.note("car", "GET /ctrl-int/1/connect", headers=headers, **more)
        answer = await request(f"{address}%{self.interface}", port, headers)
        self.kept.note("phone", answer)

        return answer.split()[1] == "200"

    # Before it can find the service, it has to be told where to ask. What it does after anything but a 200 is chosen
    async def ask_early(self):
        address, port = self.early

        try:
            return await self.ask(address, port, early=True)
        except ConnectionRefusedError:
            self.kept.note("phone", "refused")
            return False

    async def drive(self):
        loop = asyncio.get_running_loop()

        self.tasks.create_task(self.accessory.run())
        self.tasks.create_task(self.link.keep_up())
        await self.accessory.signed_in.wait()

        await asyncio.sleep(OFFERS_AFTER)
        self.address = link_local(self.interface)
        self.host = f"{self.address}%{self.interface}"
        server = await asyncio.start_server(
            lambda *streams: self.tasks.create_task(airplay.Session(self).serve(*streams)), self.host, PORT)
        self.tasks.create_task(server.serve_forever())

        names = mdns.Names(self.address, socket.if_nametoindex(self.interface))
        self.tasks.create_task(names.run())
        # The host's name is as 3:773 has it. That the service has the name from /info is a guess, since it was hidden
        names.offer(("_airplay", "_tcp", "local"), self.info["name"], ("(none)", "local"), PORT, describe(self.info))
        offered = loop.time()

        if not (self.early and await self.ask_early()):
            await asyncio.sleep(offered + ASKS_AFTER - loop.time())
            address, port, text = await names.find(("_carplay-ctrl", "_tcp", "local"))

            # From catplay, which goes by an iPhone. What the car reads there isn't known
            if not (b"\x14id=" in text and b"srcvers=" in text):
                self.report(f"The phone's service says {text}")
            if not await self.ask(address, port):
                raise ValueError("The phone doesn't want CarPlay")

        await asyncio.sleep(SONG_AFTER)
        self.accessory.ask_for_song()

    def open_udp(self):
        end = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
        end.bind(self.place(self.address, 0))
        end.setblocking(False)

        return end

    def place(self, address, port):
        return address, port, 0, socket.if_nametoindex(self.interface)

    # For what the phone does wrong and the car puts up with, so the session goes on and the run fails at its end
    def report(self, mistake):
        self.mistakes.append(mistake)
        self.kept.note("car", "mistake", mistake=mistake)

    async def run(self):
        with contextlib.closing(self.kept.lines):
            if self.window:
                async with picture.open_window() as window:
                    self.screens.append(window)
                    await self.run_until_unplugged()
            else:
                await self.run_until_unplugged()

            if self.unfinished:
                self.report("It ended before the phone had ended a session")

        if self.mistakes:
            raise ValueError("\n".join(self.mistakes))

    async def run_until_unplugged(self):
        try:
            async with asyncio.TaskGroup() as self.tasks:
                await self.drive()
        except* link.Unplugged:
            pass


def describe(info):
    features = info["features"]

    return [
        f"deviceid={info['deviceID']}", f"features={features % 2**32:#x},{features >> 32:#x}",
        f"fv={info['firmwareRevision']}", f"flags={info['statusFlags']:#x}", f"model={info['model']}",
        f"pi={info['pi']}", f"srcvers={info['sourceVersion']}"]


def link_local(interface):
    with open("/proc/net/if_inet6") as addresses:
        for address, _, _, scope, _, name in map(str.split, addresses):
            if (name, scope) == (interface, "20"):
                return socket.inet_ntop(socket.AF_INET6, bytes.fromhex(address))

    raise ValueError(f"{interface} has no link-local address")


async def request(host, port, headers):
    reader, writer = await asyncio.open_connection(host, port)
    with contextlib.closing(writer):
        web.write(writer, "GET /ctrl-int/1/connect HTTP/1.1", headers)
        answer, _, _ = await web.read(reader)

    return answer
