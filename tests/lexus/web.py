# Requests and answers as text and property lists, the way HTTP and RTSP share them

import plistlib

PROPERTIES = "application/x-apple-binary-plist"


def properties(value):
    return plistlib.dumps(value, fmt=plistlib.FMT_BINARY)


async def read(reader):
    head = await reader.readuntil(b"\r\n\r\n")
    first, *lines = head.decode().split("\r\n")[:-2]

    headers = {}
    for line in lines:
        name, value = line.split(":", 1)
        headers[name.lower()] = value.strip()

    body = await reader.readexactly(int(headers.get("content-length", 0)))
    if headers.get("content-type") == PROPERTIES:
        body = plistlib.loads(body)

    return first, headers, body


def write(writer, first, headers, body=b""):
    if body:
        headers = {**headers, "Content-Length": len(body)}

    lines = [first, *(f"{name}: {value}" for name, value in headers.items())]
    writer.write("\r\n".join(lines).encode() + b"\r\n\r\n" + body)
