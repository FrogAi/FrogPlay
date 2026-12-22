# Runs the desk scripts of dongle/recorder/desk.py as the launcher would, in the shell and with the commands of the
# dongle's own busybox under QEMU, in mount and process namespaces of their own with /tmp and /mnt in memory, and prints
# what it saw as JSON. Run by test_desk.py inside unshare as: python3 -B -m tests.recorder.desk_inside ROOT OUT, where
# ROOT is Ottocast's root file system
import json
import os
import shutil
import subprocess
import sys
import tempfile

from pathlib import Path

from dongle.recorder import desk
from tests.recorder import inside
from tools.launcher import send

# Where the dongle keeps its commands, each a link to busybox
COMMAND_FOLDERS = ["bin", "sbin", "usr/bin", "usr/sbin"]
# Stands in for the recorder: keeps its number in its file, locked while it runs, makes a start's record in its folder
# and runs on under the recorder's name. Ended, it takes a moment to write a last record, as the recorder can be part
# way through a write, then ends what it started
PROGRAM = f"""#!/bin/sh
exec 9>>{desk.PID_FILE}
flock -n 9 || exit 1
echo $$ > {desk.PID_FILE}
mkdir -p "$1/1"
printf 'a\\000b\\n' > "$1/1/record"
trap 'sleep 0.5; echo last >> "$1/1/record"; kill $!' TERM
sleep 60 &
wait
""".encode()


def fetch(out):
    desk.save(launch(desk.FETCH.encode()).removesuffix(send.SUCCESS), out)

    return {str(file.relative_to(out)): file.read_bytes().hex() for file in out.rglob("*") if file.is_file()}


def launch(script):
    # As the launcher runs a program: from a file in its folder, with its output and how it ended in the answer
    with tempfile.NamedTemporaryFile(delete=False, dir="/tmp") as program:
        program.write(script)
    answer = subprocess.run(["sh", program.name], cwd="/tmp", env={"PATH": "/mnt/bin"}, stderr=subprocess.STDOUT,
        stdout=subprocess.PIPE, timeout=10)
    os.unlink(program.name)

    return answer.stdout + f"exit status: {answer.returncode}\n".encode()


def wait_for_record():
    inside.until(Path(desk.FOLDER, "1/record").exists)


if __name__ == "__main__":
    root = Path(sys.argv[1])
    out = Path(sys.argv[2])
    for folder in ["/tmp", "/mnt"]:
        subprocess.run(["mount", "-t", "tmpfs", "tmpfs", folder], check=True)
    Path(desk.FOLDER).parent.mkdir()

    # Each of the dongle's commands as a program that runs it with Ottocast's busybox
    Path("/mnt/bin").mkdir()
    for folder in COMMAND_FOLDERS:
        for link in (root / folder).iterdir():
            if link.is_symlink() and Path(os.readlink(link)).name == "busybox":
                command = Path("/mnt/bin", link.name)
                command.write_text(f'#!/bin/sh\nexec {shutil.which("qemu-arm")} -L {root} {root}/bin/busybox '
                    f'{link.name} "$@"\n')
                command.chmod(0o700)

    # A recorder that START didn't start, as the start line in customer will, with the light it has taken
    Path("/mnt/boot").mkdir()
    Path("/mnt/boot/recorder").write_bytes(PROGRAM)
    Path("/mnt/boot/recorder").chmod(0o700)
    first = subprocess.Popen(["/mnt/boot/recorder", desk.FOLDER], env={"PATH": "/mnt/bin"})
    wait_for_record()
    Path(desk.TAKE_OVER).touch()
    seen = {"start while one runs": launch(desk.start(PROGRAM)).decode()}
    seen["light kept by a start refused"] = Path(desk.TAKE_OVER).exists()
    seen["emptied while it runs"] = launch(desk.EMPTY.encode()).decode()

    seen["first fetched"] = fetch(out / "first")
    seen["first ended"] = first.poll() is not None
    seen["light given back"] = not Path(desk.TAKE_OVER).exists()
    seen["first emptied"] = launch(desk.EMPTY.encode()).decode()

    # The light as a recorder that ended without FETCH leaves it
    Path(desk.TAKE_OVER).touch()
    seen["start"] = launch(desk.start(PROGRAM)).decode()
    seen["light given back at the start"] = not Path(desk.TAKE_OVER).exists()
    wait_for_record()
    pid = int(Path(desk.PID_FILE).read_text())
    # Something from each of its commands: the process's memory, the storage and the start's files, and its switches
    # twice, from the process's status and from its one thread's
    measured = launch(desk.MEASURE.encode()).decode()
    seen["measured"] = [mark for mark in ["Filesystem", "VmHWM:", "exit status: 0", "record"] if mark in measured]
    seen["switches"] = measured.count("nonvoluntary_ctxt_switches:")

    # Beside a start part way through being deleted
    Path(desk.FOLDER, "1/lyHidDes.bin.1").write_bytes(bytes(range(256)))
    Path(desk.FOLDER, "gone").mkdir()
    Path(desk.FOLDER, "gone/record").write_bytes(b"deleted")
    seen["fetched"] = fetch(out / "second")
    # Its parent, which ended long before, left it to this namespace's first process, this one, to clear away
    seen["ended"] = os.waitpid(pid, os.WNOHANG)[0] == pid
    seen["left in memory"] = sorted(path.name for path in Path("/tmp").iterdir())

    # A process Linux gave the recorder's number to once it ended
    other = subprocess.Popen(["sleep", "60"])
    Path(desk.PID_FILE).write_text(f"{other.pid}\n")
    seen["other measured"] = launch(desk.MEASURE.encode()).decode()
    launch(desk.FETCH.encode())
    seen["other kept"] = other.poll() is None
    other.kill()
    other.wait()

    seen["empty"] = launch(desk.EMPTY.encode()).decode()
    seen["emptied"] = not Path(desk.FOLDER).exists()
    seen["emptied again"] = launch(desk.EMPTY.encode()).decode()
    seen["fetched with no folder"] = launch(desk.FETCH.encode()).decode()

    # A program /tmp can't take
    Path(desk.PROGRAM).mkdir()
    seen["start that can't copy its program"] = launch(desk.start(PROGRAM)).decode()

    print(json.dumps(seen))
