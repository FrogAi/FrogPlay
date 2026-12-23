# Multicast DNS, as much of it as the car needs: offering its service, and finding the phone's (RFC 6762)

import asyncio
import contextlib
import socket
import struct

GROUP = "ff02::fb"
PORT = 5353

# Kinds of records
ADDRESS = 28
POINTER = 12
SERVICE = 33
TEXT = 16

# The class of a record, and with it that the record replaces older ones
INTERNET = 1
REPLACES = 0x8001

ANSWER = 0x8400  # The flags of one that comes from the name's owner
HEADER = struct.Struct(">6H")
LIFETIME = 120  # Seconds, as RFC 6762 has it for a host


class Names:
    def __init__(self, address, interface):
        self.interface = interface

        self.address = address

        self.known = {}
        self.offered = []

        self.news = asyncio.Event()

        self.socket = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
        self.socket.setblocking(False)
        self.socket.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.socket.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEPORT, 1)
        self.socket.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_MULTICAST_HOPS, 255)
        self.socket.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_MULTICAST_IF, interface)
        self.socket.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_JOIN_GROUP,
                               socket.inet_pton(socket.AF_INET6, GROUP) + struct.pack("@I", interface))
        self.socket.bind(("::", PORT))

    async def find(self, service):
        instance = await self.learn(service, POINTER)
        host, port = await self.learn(instance, SERVICE)

        return await self.learn(host, ADDRESS), port, await self.learn(instance, TEXT)

    async def learn(self, name, kind):
        wait = 1

        while (name, kind) not in self.known:
            self.send(HEADER.pack(0, 0, 1, 0, 0, 0) + write_name(name) + struct.pack(">HH", kind, INTERNET))

            with contextlib.suppress(TimeoutError):
                async with asyncio.timeout(wait):
                    while (name, kind) not in self.known:
                        await self.news.wait()
            wait *= 2

        return self.known[name, kind]

    def offer(self, service, name, host, port, text):
        instance = name, *service

        self.offered = [
            (service, POINTER, INTERNET, write_name(instance)),
            (instance, SERVICE, REPLACES, struct.pack(">3H", 0, 0, port) + write_name(host)),
            (instance, TEXT, REPLACES, b"".join(bytes([len(entry)]) + entry.encode() for entry in text)),
            (host, ADDRESS, REPLACES, socket.inet_pton(socket.AF_INET6, self.address))]
        self.tell()

    async def run(self):
        with self.socket:
            while True:
                # The longest packet that RFC 6762 allows, and the port it has all of them come from
                packet, (_, port, _, interface) = await asyncio.get_running_loop().sock_recvfrom(self.socket, 9000)
                if (port, interface) == (PORT, self.interface):
                    self.take(packet)

    def send(self, packet):
        self.socket.sendto(packet, (GROUP, PORT, 0, self.interface))

    def take(self, packet):
        _, flags, questions, *records = HEADER.unpack_from(packet)
        at = HEADER.size

        for _ in range(questions):
            name, at = read_name(packet, at)
            at += 4

            if any(name == offered for offered, *_ in self.offered):
                self.tell()

        # A question may carry what its sender knows already, which nobody is to learn from it
        if not flags & 0x8000:
            return

        for _ in range(sum(records)):
            name, at = read_name(packet, at)
            kind, group, lifetime, length = struct.unpack_from(">HHIH", packet, at)
            at += 10

            if group not in (INTERNET, REPLACES):
                raise ValueError(f"A record of {name} has class {group:#x}")
            if lifetime:
                self.known[name, kind] = read_record(packet, kind, at, length)
            else:
                self.known.pop((name, kind), None)
            at += length

        self.news.set()
        self.news.clear()

    def tell(self):
        self.send(HEADER.pack(0, ANSWER, 0, len(self.offered), 0, 0) + b"".join(
            write_name(name) + struct.pack(">HHIH", kind, group, LIFETIME, len(data)) + data
            for name, kind, group, data in self.offered))


def read_name(packet, at):
    end = None
    labels = []

    while size := packet[at]:
        if size >= 0xC0:  # The name goes on elsewhere in the packet
            end = end or at + 2
            at = int.from_bytes(packet[at:at + 2]) & 0x3FFF
        else:
            labels.append(packet[at + 1:at + 1 + size].decode())
            at += 1 + size

    return tuple(labels), end or at + 1


def read_record(packet, kind, at, length):
    if kind == ADDRESS:
        return socket.inet_ntop(socket.AF_INET6, packet[at:at + length])

    if kind == POINTER:
        name, _ = read_name(packet, at)
        return name

    if kind == SERVICE:
        host, _ = read_name(packet, at + 6)
        return host, int.from_bytes(packet[at + 4:at + 6])

    return packet[at:at + length]


def write_name(labels):
    return b"".join(bytes([len(label.encode())]) + label.encode() for label in labels) + b"\0"
