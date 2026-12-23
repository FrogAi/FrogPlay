# Reads a recorded start, as the dongle's original software wrote it down: what was said over iAP2, and over CarPlay

import json
import re

from tests.lexus import phone

FIELD = re.compile(r'"(\w+)" : ?("[^"]*"|\[[^{\]]*\]|-?\d+(?=["}])|true)')
LINE = re.compile(r"[\d-]+ [\d:.]+ +(\d+ +\d+) \w \[rcpp\]  : (?:Error\??:|Info:)?(.*)")

ANSWER = re.compile(r"\[void Setup(MainAudio)?Response\(.*\{$")
DONE = re.compile(r"(\w+) \d+:.*response:200$")
MODES = re.compile(r"changeMode srceen = (\d), mMainAudio = (\d)")
MODES_CHANGED = re.compile(r"CallModeChanged \d+:screen:(\d)\(permScreen:(\d)\),main audio:(\d)\(permAudio:(\d)\),"
                           r"phonecall:(\d),speech:(\d),turnbyturn:(\d)")
PACKET = re.compile(r"(recv|send) (?:packet|ack) len:(\d+),seq:\d+,ack:\d+(?:,sessionid:(\w+),msgid:(\w+))?")
PICTURE = re.compile(r"the stream type is:(\d+),dataport:(\d+)")
REQUEST = re.compile(r"\[void Call(Setup|Teardown)(MainAudio|Screen)?\(.*\{$")
SPEED = re.compile(r"_HUSampleRateCB, samplerate = ([\d.]+)")

# What the software only says is done
ASKS = {
    "AuthSetupResponse": ("POST", "/auth-setup", b""),
    "DisableBluetoothResponse": ("POST", "/command", {"type": "disableBluetooth"}),
    "GetInfoResponse": ("GET", "/info", b""),
    "RecordResponse": ("RECORD", "/1", b""),
}


def read(path):
    lines = [match.groups() for match in map(LINE.match, path.read_text().splitlines()) if match]

    return read_packets(lines), read_steps(lines)


def read_fields(lines):
    thread, _ = lines[0]
    text = ""

    for other, line in lines[1:]:
        if other == thread:
            text += line.strip().replace("<id>", "1")
            if line == "}":
                break

    fields = {name: json.loads(value) for name, value in FIELD.findall(text)}
    if '"streams"' in text:
        return {"streams": [fields]}

    return fields


def read_packets(lines):
    packets = []

    for _, line in lines:
        if match := PACKET.search(line):
            side, length, start, number = match.groups()
            length = int(length) - 10

            if start == "4040":
                packets.append((side, number, length))
            elif start in (None, "8004", "8104") and length > 0:
                packets.append((side, "file", length))

    return packets


def read_steps(lines):
    steps = []

    for index, (_, line) in enumerate(lines):
        if ANSWER.search(line):
            steps.append(("answer", read_fields(lines[index:])))
        elif match := DONE.match(line):
            if match[1] in ASKS:
                steps.append(("ask", *ASKS[match[1]]))
        elif match := MODES.match(line):
            screen, sound = map(int, match.groups())
            steps.append(("changeModes", {number: kind for number, kind in [(1, screen), (2, sound)] if kind}))
        elif match := MODES_CHANGED.match(line):
            steps.append(("ask", "POST", "/command", phone.modes_changed(*map(int, match.groups()))))
        elif match := PICTURE.search(line):
            steps.append(("answer", {
                "streams": [{
                    "dataPort": int(match[2]),
                    "type": int(match[1]),
                }],
            }))
        elif match := REQUEST.search(line):
            steps.append(("ask", match[1].upper(), "/1", read_fields(lines[index:])))
        elif match := SPEED.match(line):
            steps += [("ask", "POST", "/feedback", b""), ("speed", float(match[1]))]
        elif "HTTP REQUEST" in line:
            steps.append(("connect", [text for _, text in lines[index + 1:index + 4]]))
        elif line.startswith("_DeviceRequestUICB"):
            steps.append(("requestUI",))

    return steps
