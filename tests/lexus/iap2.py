# iAP2 as bytes: the packets of its link, and the messages inside them

import struct

# How a packet and a message are built is as LIVI and xcertplay do it with real iPhones. Every length in the logs fits
ACK = 0x40
SYN = 0x80

# A guess, as LIVI has it: the logs give only its length, and a last byte of 16 as they read it (3:539)
GREETING = bytes.fromhex("ff550200ee10")


def checksum(data):
    return -sum(data) & 0xFF


def message(number, parts):
    body = b"".join(part(identifier, value) for identifier, value in parts)

    return struct.pack(">HHH", 0x4040, 6 + len(body), number) + body


def packet(control, number, acknowledged, session=0, payload=b""):
    length = 9

    if payload:
        length += len(payload) + 1
        payload += bytes([checksum(payload)])

    header = struct.pack(">HHBBBB", 0xFF5A, length, control, number, acknowledged, session)

    return header + bytes([checksum(header)]) + payload


def part(identifier, value=b""):
    return struct.pack(">HH", 4 + len(value), identifier) + value


def split_parts(body):
    parts = []

    while body:
        length, identifier = struct.unpack_from(">HH", body)
        if not 4 <= length <= len(body):
            raise ValueError(f"A part says it's {length} bytes long, with {len(body)} left")

        parts.append((identifier, body[4:length]))
        body = body[length:]

    return parts


def take_message(buffer):
    if len(buffer) < 6:
        return None

    start, length, number = struct.unpack_from(">HHH", buffer)
    if start != 0x4040 or length < 6:
        raise ValueError(f"No message starts with {buffer[:6].hex()}")
    if len(buffer) < length:
        return None

    body = bytes(buffer[6:length])
    del buffer[:length]

    return number, body


def take_packet(buffer):
    if len(buffer) < 9:
        return None

    start, length, *fields = struct.unpack_from(">HHBBBB", buffer)
    if start != 0xFF5A or checksum(buffer[:9]):
        raise ValueError(f"No packet starts with {buffer[:9].hex()}")
    if len(buffer) < length:
        return None

    payload = bytes(buffer[9:length])
    del buffer[:length]
    if checksum(payload):
        raise ValueError(f"The checksum of packet {fields[1]} is wrong")

    return *fields, payload[:-1]
