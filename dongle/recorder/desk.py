# Runs the recorder on the dongle through the launcher, at the desk, and fetches what it saved (docs/recorder.md). Runs
# on Windows with the PC on the dongle's Wi-Fi, as python -B -m dongle.recorder.desk SIGN PRIVATE COMMAND, where SIGN
# and PRIVATE are the launcher's signing program and private key as paths in WSL, and COMMAND one of:
# - start PROGRAM: starts PROGRAM, the recorder built for the dongle, unless one is running
# - measure: prints what the running recorder has used, and the storage
# - fetch OUT: ends the recorder, gives the light back to Ottocast, takes the program out of memory and saves its folder
#   in OUT
# - empty: deletes its folder, unless the recorder is running
import re
import sys

from pathlib import Path

from tools.dongle import wifi
from tools.launcher import send

# The size of the blocks dd copies the program in with, which START fits in (chosen)
BLOCK = 4096
# The line FETCH's answer ends with, after its files, so an answer cut short at a file's end shows. The page sends no
# length (tools/launcher/page), so a connection that closes early looks like the end
END = "end"
# A file's line in FETCH's answer: its size, and its path, a start's number and one of the files a start's folder holds
# (docs/recorder.md)
HEADER = re.compile(r"(\d+) (\d+/(?:carplay|record|tail-\d+|(?:cpphyinfo|iapinfo|lyHidDes)\.bin\.\d+))", re.ASCII)
# The dongle's storage and the recorder's folder in it, and where the recorder runs from, in memory, under its name
STORAGE = "/mnt/UDISK"
FOLDER = f"{STORAGE}/recorder"
NAME = "recorder"
PROGRAM = f"/tmp/{NAME}"
# The file the recorder keeps its process number in, locked while it runs (docs/recorder.md)
PID_FILE = f"{PROGRAM}.pid"
# Whether the process that number is for is still the recorder, which leaves the number in pid. Linux gives the number
# to another process once it ends, and a process runs under its file's name (proc(5), /proc/pid/comm)
RUNNING = f'pid=$(cat {PID_FILE} 2>/dev/null) && [ "$(cat /proc/$pid/comm 2>/dev/null)" = {NAME} ]'
# The file the recorder takes the light from Ottocast with (docs/recorder.md)
TAKE_OVER = "/tmp/lyp2pmode"

# Padded to one block, so dd copies the program that follows it whole, and ends before the shell reads on into the
# program. Its output goes nowhere, so the launcher's answer ends and the recorder runs on (docs/launcher.md). The light
# goes back to Ottocast from a recorder that ended without FETCH
START = f"""#!/bin/sh
set -e
if {RUNNING}; then
    echo "The recorder is running already"
    exit 1
fi
rm -f {TAKE_OVER}
dd if="$0" of={PROGRAM} bs={BLOCK} skip=1 2>/dev/null
chmod 700 {PROGRAM}
{PROGRAM} {FOLDER} </dev/null >/dev/null 2>&1 &
exit
"""
# The process and each of its threads, its memory and the storage
MEASURE = f"""#!/bin/sh
if ! {{ {RUNNING}; }}; then
    echo "The recorder isn't running"
    exit 1
fi
cd /proc/$pid
cat /proc/uptime status task/*/stat
grep ctxt task/*/status
df {STORAGE}
ls -l {FOLDER}/*
"""
# Ends the recorder and waits until it has, which its lock going shows, so it can't write on while its files are read.
# kill's error when the recorder ended after the check would come ahead of the files, so it's left out. Then gives the
# light back, takes the program out of memory, and sends each start's file as a line with its size and path, then the
# file, and last END. A start part way through being deleted is left out
FETCH = f"""#!/bin/sh
{RUNNING} && kill $pid 2>/dev/null
flock {PID_FILE} true
rm -f {TAKE_OVER} {PROGRAM} {PID_FILE}
if [ -d {FOLDER} ]; then
    cd {FOLDER}
    for file in [0-9]*/*; do
        [ -f "$file" ] || continue
        echo "$(wc -c < "$file") $file"
        cat "$file"
    done
fi
echo {END}
"""
# A running recorder would carry on writing into the folder
EMPTY = f"""#!/bin/sh
if {RUNNING}; then
    echo "The recorder is running: fetch it first"
    exit 1
fi
rm -rf {FOLDER}
"""


def run(sign, private, script):
    answer = send.send(["wsl", "-u", "root", "-e", sign], private, wifi.DONGLE_ADDRESS, script)
    if not answer.endswith(send.SUCCESS):
        sys.exit(answer.decode(errors="replace"))

    return answer.removesuffix(send.SUCCESS)


def save(answer, out, header=HEADER):
    # An answer as FETCH's, under OUT: only the files whose lines match the header, a start's unless it says otherwise,
    # since the answer comes over the Wi-Fi unsigned, and only from a whole answer. Nothing is saved from one that's
    # refused
    files = []
    while answer != f"{END}\n".encode():
        line, _, answer = answer.partition(b"\n")
        fields = header.fullmatch(line.decode())
        if fields is None:
            raise ValueError(f"Neither a file's line nor the end: {line!r}")
        size = int(fields[1])
        if len(answer) < size:
            raise ValueError(f"Cut short in {fields[2]}")

        files.append((out / fields[2], answer[:size]))
        answer = answer[size:]

    for path, content in files:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)


def start(program):
    # START, then the program in the blocks after it
    return START.encode().ljust(BLOCK - 1, b"#") + b"\n" + program


if __name__ == "__main__":
    sign, private, command, *arguments = sys.argv[1:]
    if command == "start":
        script = start(Path(arguments[0]).read_bytes())
    elif command == "measure":
        script = MEASURE.encode()
    elif command == "fetch":
        script = FETCH.encode()
    elif command == "empty":
        script = EMPTY.encode()
    else:
        sys.exit(f"Unknown command {command}: start, measure, fetch or empty")

    answer = run(sign, private, script)
    if command == "fetch":
        save(answer, Path(arguments[0]))
    else:
        print(answer.decode(), end="")
