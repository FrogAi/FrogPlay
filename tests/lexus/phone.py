# A small made-up iPhone for the tests, and a network of its own for it and the car

import asyncio
import contextlib
import hashlib
import os
import socket
import struct
import subprocess
import time

from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

from tests.lexus import iap2, mdns, web

ADDRESS = "fe80::1"
PORT = 5000

# What it says about itself in its first SETUP
ABOUT = {
    "deviceID": "02:00:00:00:00:02",
    "features": [],
    "macAddress": "02:00:00:00:00:02",
    "model": "Phone0,0",
    "name": "Phone",
    "osBuildVersion": "0A0",
    "sessionUUID": "session",
    "sourceVersion": "6.5.4",
}

VISIT_LIMIT = 30  # Seconds. Chosen


class Phone:
    def __init__(self, end):
        self.end = end
        self.received = 0
        self.sent = 100

        self.key = bytes(16)

        self.asked = asyncio.Queue()
        self.commands = asyncio.Queue()
        self.files = asyncio.Queue()
        self.messages = asyncio.Queue()

        self.car = None
        self.control = None
        self.owners = {
            1: 2,
            2: 2,
        }
        self.interface = socket.if_nametoindex("phone")
        self.names = mdns.Names(ADDRESS, self.interface)
        self.plugged_in = asyncio.Event()

        self.jobs = []
        self.start(self.listen())
        self.start(self.names.run())

    async def answer_commands(self, port):
        reader, writer = await asyncio.open_connection(self.car, port)

        with contextlib.closing(writer):
            while True:
                _, _, body = await web.read(reader)
                self.commands.put_nowait(body)

                headers = {}
                answer = b""
                if body["type"] == "changeModes":
                    headers["Content-Type"] = web.PROPERTIES
                    answer = web.properties(self.settle(body["params"]["resources"]))
                web.write(writer, "RTSP/1.0 200 OK", headers, answer)

    async def answer_connect(self, reader, writer):
        first, headers, _ = await web.read(reader)
        self.asked.put_nowait((first, headers))

        web.write(writer, "HTTP/1.1 200 OK", {"Server": "AirTunes/6.5.4"})
        writer.close()

    async def answer_time(self, end):
        loop = asyncio.get_running_loop()

        with end:
            await loop.sock_recvfrom(end, 100)  # As if lost, which the car has to put up with

            while True:
                question, car = await loop.sock_recvfrom(end, 100)
                now = struct.pack(">Q", int((time.time() + 2208988800) * 2**32))
                await loop.sock_sendto(end, bytes.fromhex("80d3000700000000") + question[24:] + now + now, car)

    async def ask(self, method, path, body=b""):
        reader, writer = self.control
        headers = {"CSeq": 1}
        if path == "/command" and "params" in body:
            self.owners = {resource["resourceID"]: resource["entity"] for resource in body["params"]["resources"]}
        if isinstance(body, dict):
            headers["Content-Type"] = web.PROPERTIES
            body = web.properties(body)

        web.write(writer, f"{method} {path} RTSP/1.0", headers, body)
        first, _, answer = await web.read(reader)
        if first != "RTSP/1.0 200 OK":
            raise ValueError(f"The car answered {method} {path} with {first}")

        return answer

    async def be_asked(self):
        self.names.offer(("_carplay-ctrl", "_tcp", "local"), "Phone", ("phone", "local"), PORT,
                         ["id=02:00:00:00:00:02", "srcvers=6.5.4"])

        return await self.asked.get()

    def close(self):
        for job in self.jobs:
            job.cancel()

        if self.control:
            self.control[1].close()
        self.end.close()

    async def connect(self):
        address, port, _ = await self.names.find(("_airplay", "_tcp", "local"))
        self.car = f"{address}%phone"
        self.control = await asyncio.open_connection(self.car, port)

    async def listen(self):
        buffer = bytearray()

        while piece := await asyncio.get_running_loop().sock_recv(self.end, 65536):
            buffer += piece

            if buffer.startswith(iap2.GREETING):
                del buffer[:len(iap2.GREETING)]
                self.end.sendall(iap2.GREETING)

            while packet := iap2.take_packet(buffer):
                self.take(*packet)

    async def listen_for_connect(self):
        server = await asyncio.start_server(self.answer_connect, f"{ADDRESS}%phone", PORT)
        self.start(server.serve_forever())

    def open_udp(self):
        end = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
        end.bind((ADDRESS, 0, 0, self.interface))
        end.setblocking(False)

        return end, end.getsockname()[1]

    def say(self, number, length=6):
        # Zeros, in one part that makes the message as long as asked for
        parts = []
        if length > 6:
            parts.append((0, bytes(length - 10)))

        self.send(1, iap2.message(number, parts))

    def send(self, session, payload):
        self.sent = (self.sent + 1) % 256
        self.end.sendall(iap2.packet(iap2.ACK, self.sent, self.received, session, payload))

    async def send_picture(self, port, connection, parameters, picture):
        key, start = (hashlib.sha512(f"AirPlayStream{kind}{connection % 2**64}".encode() + self.key).digest()[:16]
                      for kind in ("Key", "IV"))
        cipher = Cipher(algorithms.AES(key), modes.CTR(start)).encryptor()

        body = b"\1" + parameters[0][1:4] + b"\xff\xe1" + b"\1".join(
            struct.pack(">H", len(unit)) + unit for unit in parameters)
        packets = [struct.pack("<IBxBx8xff104x", len(body), 1, 4, 320, 120) + body]
        for unit in picture:
            body = cipher.update(struct.pack(">I", len(unit)) + unit)
            packets.append(struct.pack("<IB3xQ112x", len(body), 0, int(time.time() * 2**32)) + body)
        body = web.properties({"sentFramesAvg": len(picture)})
        packets.append(struct.pack("<IB123x", len(body), 5) + body)

        _, writer = await asyncio.open_connection(self.car, port)
        writer.write(b"".join(packets))
        writer.close()
        await writer.wait_closed()

    def send_sound(self, end, port, samples, channels):
        frames = 180  # 7.5 ms of Siri, as the original software sends it (2:2492)

        for number, first in enumerate(range(0, len(samples) // channels, frames)):
            piece = samples[first * channels:(first + frames) * channels]
            end.sendto(struct.pack(f">BBHII{len(piece)}h", 0x80, 100, number, first, 0, *piece),
                       (self.car.split("%")[0], port, 0, self.interface))

    async def set_up(self, protected, about):
        key = X25519PrivateKey.generate()
        answer = await self.ask("POST", "/auth-setup", b"\1" + key.public_key().public_bytes_raw())

        if protected:
            shared = key.exchange(X25519PublicKey.from_public_bytes(answer[:32]))
            cipher = Cipher(algorithms.AES(hashlib.sha1(b"AES-KEY" + shared).digest()[:16]),
                            modes.CTR(hashlib.sha1(b"AES-IV" + shared).digest()[:16])).encryptor()
            cipher.update(answer[40 + int.from_bytes(answer[32:36]):])  # The signature went first

            self.key = os.urandom(16)
            protection = {
                "eiv": os.urandom(16),
                "ekey": cipher.update(self.key),
                "et": 16,
            }
        else:
            protection = {"et": 1}

        end, port = self.open_udp()
        self.start(self.answer_time(end))

        ports = await self.ask("SETUP", "/1", {
            **about,
            **protection,
            "timingPort": port,
        })
        self.start(self.answer_commands(ports["eventPort"]))

        return ports

    # Grants what the car takes, and has what it gives. Before the first modesChanged the car has both
    def settle(self, resources):
        for resource in resources:
            if resource["transferType"] in (1, 3):
                self.owners[resource["resourceID"]] = 2
            else:
                self.owners[resource["resourceID"]] = 1

        screen, sound = self.owners[1], self.owners[2]
        return {
            "params": modes_changed(screen, screen, sound, sound, 0, 0, 0)["params"],
            "status": 0,
        }

    async def sign_in(self, challenge_length):
        await self.plugged_in.wait()

        self.say(0x1D00)
        answers = [await self.messages.get()]

        self.say(0x1D02)
        self.say(0xAA00)
        answers.append(await self.messages.get())

        self.say(0xAA02, 10 + challenge_length)
        answers.append(await self.messages.get())

        self.say(0xAA05)
        self.say(0x4E0C, 47)

        return answers

    def start(self, job):
        self.jobs.append(asyncio.create_task(job))

    def take(self, control, number, _, session, payload):
        if not payload:
            return
        self.received = number

        if control == iap2.SYN:
            self.end.sendall(iap2.packet(iap2.ACK | iap2.SYN, self.sent, number, 0, payload))
            self.plugged_in.set()
            return

        self.end.sendall(iap2.packet(iap2.ACK, self.sent, number))
        if session == 1:
            self.messages.put_nowait(iap2.take_message(bytearray(payload)))
        else:
            self.files.put_nowait(payload)


async def meet(folder, drive, visit):
    with socket.socket(socket.AF_UNIX) as door:
        door.bind(f"{folder}/iap2")
        door.listen()
        door.setblocking(False)

        driving = asyncio.create_task(drive(f"{folder}/iap2", f"{folder}/kept"))
        try:
            async with asyncio.timeout(VISIT_LIMIT):
                end, _ = await asyncio.get_running_loop().sock_accept(door)
                with contextlib.closing(Phone(end)) as phone:
                    await visit(phone)
        finally:
            await driving  # Which shows the car's own error, where it had one


def modes_changed(screen, permanent_screen, sound, permanent_sound, call, speech, directions):
    return {
        "params": {
            "appStates": [{
                "appStateID": number,
                "entity": entity,
            } for number, entity in [(1, speech), (2, call), (3, directions)]],
            "resources": [{
                "entity": entity,
                "permanentEntity": permanent,
                "resourceID": number,
            } for number, entity, permanent in [(1, screen, permanent_screen), (2, sound, permanent_sound)]],
        },
        "type": "modesChanged",
    }


# The process gets an empty network, as root or under "unshare -rn", and what's returned gives the old one back
def own_network():
    old = os.open("/proc/self/ns/net", os.O_RDONLY)
    os.unshare(os.CLONE_NEWNET)

    for command in [
            "link add car type veth peer name phone", "link set car addrgenmode none up",
            "link set phone addrgenmode none up", "address add fe80::2/64 dev car nodad",
            f"address add {ADDRESS}/64 dev phone nodad"]:
        subprocess.run(["ip", *command.split()], check=True)

    def leave():
        os.setns(old)
        os.close(old)

    return leave
