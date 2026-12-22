# Runs the recorder for a test as it runs on the dongle, inside namespaces of its own: its own /dev with the kernel's
# log and a pipe in place of Ottocast's log, its own /tmp, links named usb0 and wlan0, and a clock that says Linux
# started UPTIME seconds ago. Run by test_recorder.py inside unshare as:
# python3 -B -m tests.recorder.inside COMMAND STORAGE OUT UPTIME STEPS, where COMMAND is a JSON list that runs the
# recorder and STEPS a JSON list of steps. Copies the storage to OUT when the steps are done, and writes what the
# steps measured to measured.json beside it and what they saw of the light to watched.json
import ctypes
import fcntl
import json
import os
import shutil
import signal
import socket
import stat
import struct
import subprocess
import sys
import termios
import threading
import time

from pathlib import Path

from dongle.recorder import desk

# Linux's requests to stop one thread of another process and let it go again, from ptrace.h, the flag that waits
# for any thread, from wait.h, and x86-64's numbers for futex(2), poll(2) and ppoll(2), from syscall_64.tbl, since
# these tests run on this PC. Python has no ptrace(2)
FUTEX = {"202"}
LIBC = ctypes.CDLL(None, use_errno=True)
POLLS = {"7", "271"}
PTRACE_DETACH = 17
PTRACE_INTERRUPT = 0x4207
PTRACE_SEIZE = 0x4206
WALL = 0x40000000

# Linux's numbers for the kernel's log and the tunnel device, from its devices.txt, and for making a tunnel link with
# no header of its own, from if_tun.h
KMSG = (1, 11)
TUN = (10, 200)
TUNSETIFF = 0x400454ca
TUN_NO_HEADER = 0x0001 | 0x1000

# Linux's netlink family for kernel events, and their group, from netlink.h and lib/kobject_uevent.c
KERNEL_EVENTS = (15, 1)

# The light's switch, as Ottocast's driver offers it (docs/recorder.md)
LIGHT = "/sys/class/misc/ly_misc_dev/ly/blue_func"

# Each link's own address
LINKS = {
    "usb0": "10.0.0.1",
    "wlan0": "10.0.1.1",
}


def entry(pid, tid, seconds, nanoseconds, priority, tag, message):
    # Android's logger_entry from logger.h: the payload's size, padding, the process, the thread and the time, then
    # the priority, the tag and the message, each ended with a zero byte
    payload = bytes([priority]) + tag.encode() + b"\0" + message.encode() + b"\0"

    return struct.pack("<HHiiii", len(payload), 0, pid, tid, seconds, nanoseconds) + payload


def gone(tunnel):
    # Takes what goes out on a link, as the car or the iPhone would, so Linux counts it as sent: a tunnel counts a
    # packet once it's read (seen on this PC's Linux 6.18, 2026-12-21)
    while True:
        os.read(tunnel, 1 << 16)


def light():
    # What the light's switch holds, or None on a dongle without one
    try:
        return Path(LIGHT).read_text()
    except FileNotFoundError:
        return None


def numbered(message, number):
    # The message with this number in place of {count}
    return message.replace("{count}", str(number))


def packet_sockets():
    # Each packet socket's row of /proc/net/packet, split into its columns
    return [line.split() for line in Path("/proc/net/packet").read_text().splitlines()[1:]]


def ptrace(request, thread):
    if LIBC.ptrace(request, thread, None, None) != 0:
        raise OSError(ctypes.get_errno(), "ptrace")


def send(packed):
    # An entry as entry() packs it, once the recorder has read the one before, so each read gets one whole entry, as
    # from Android's logger. Into an empty pipe the write goes in whole before a read can take any of it (pipe.c). So
    # only one entry can wait for the recorder to start
    until(lambda: struct.unpack("i", fcntl.ioctl(log, termios.FIONREAD, bytes(4)))[0] == 0)
    os.write(log, packed)


def tunnel(name):
    # A tunnel link with this name, given in bytes, and no header of its own, there while this process runs
    descriptor = os.open("/dev/net/tun", os.O_RDWR)
    fcntl.ioctl(descriptor, TUNSETIFF, struct.pack("16sH", name, TUN_NO_HEADER))

    return descriptor


def until(condition):
    # Looks again every hundredth of a second
    while not condition():
        time.sleep(0.01)


def waiting(thread, calls):
    # Whether this thread of the recorder waits in one of these Linux calls, from the first field of /proc's syscall
    # file: futex(2), as its threads wait for a job and for each other, or poll(2), as its first waits on its
    # sources. One that has ended has none
    try:
        return (thread / "syscall").read_text().split()[0] in calls
    except OSError:
        return False


if __name__ == "__main__":
    command, storage, out, uptime, steps = sys.argv[1:]
    held = None
    measured = []
    recorder = None
    tunnels = {}
    watched = []

    # The recorder starts in a time namespace whose clock is moved, which unshare(1) can only do forward. This process
    # stays on the PC's clock
    offset = round(float(uptime) * 1e9) - time.monotonic_ns()
    os.unshare(os.CLONE_NEWTIME)
    Path("/proc/self/timens_offsets").write_text("monotonic {} {}\n".format(*divmod(offset, 1_000_000_000)))

    Path("/tmp").mkdir(exist_ok=True)
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", "/tmp"], check=True)
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", "/dev"], check=True)
    os.mknod("/dev/kmsg", stat.S_IFCHR | 0o600, os.makedev(*KMSG))
    os.mkdir("/dev/net")
    os.mknod("/dev/net/tun", stat.S_IFCHR | 0o600, os.makedev(*TUN))
    os.mkfifo("/dev/log_main")
    # Kept open for writing, as Ottocast's programs keep the log device, so the recorder never reads the pipe's end
    log = os.open("/dev/log_main", os.O_RDWR)
    # This network namespace's own links, with each link's counts
    subprocess.run(["mount", "-t", "sysfs", "sysfs", "/sys"], check=True)
    # The light's switch, in a folder of its own over the PC's, holding what the recorder never writes, so a change
    # shows
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", "/sys/class/misc"], check=True)
    Path(LIGHT).parent.mkdir(parents=True)
    Path(LIGHT).write_text("x")
    subprocess.run(["ip", "link", "set", "lo", "up"], check=True)

    for step, *arguments in json.loads(steps):
        if step == "align":
            # Ends this file of the storage with a line that takes it to this many bytes past a whole number of pages
            record = Path(storage, arguments[0])
            line = b"0.000000 recorder "
            with record.open("ab") as file:
                file.write(line + b"x" * ((arguments[1] - record.stat().st_size - len(line) - 1) % 4096) + b"\n")
        elif step == "appears":
            # Times how long the text takes to reach this file in the storage, up to a limit
            start = time.monotonic()
            while (arguments[1] not in Path(storage, arguments[0]).read_text()
                and time.monotonic() < start + arguments[2]):
                time.sleep(0.01)
            measured.append(time.monotonic() - start)
        elif step == "appendonly":
            # A file that can only be added to, so it can't be cut short (chattr(1))
            subprocess.run(["chattr", "+a", Path(storage, arguments[0])], check=True)
        elif step == "drain":
            # Until the recorder has read every packet waiting for it: the queued bytes in /proc/net/packet's Rmem
            # column
            until(lambda: int(packet_sockets()[0][6]) == 0)
        elif step == "ended":
            # Until the recorder has ended by itself, and how
            measured.append(recorder.wait(10))
        elif step == "entries":
            for count in range(arguments[0]):
                send(entry(*arguments[1:7], numbered(arguments[7], count)))
        elif step == "entry":
            send(entry(*arguments))
        elif step == "fifo":
            os.mkfifo(Path("/tmp", arguments[0]))
        elif step == "file":
            Path("/tmp", arguments[0]).write_bytes(bytes.fromhex(arguments[1]))
        elif step == "files":
            # More files written in /tmp than Linux queues events for, in turn under two names, since inotify merges
            # an event with the one before it when they're the same (inotify(7))
            for count in range(int(Path("/proc/sys/fs/inotify/max_queued_events").read_text()) + 100):
                Path("/tmp", "ab"[count % 2]).write_bytes(b"")
        elif step == "fill":
            # A file that takes one of the storage's files and folders
            Path(storage, arguments[0]).touch()
        elif step == "full":
            # Fills the storage with a file, to its last byte
            space = os.statvfs(storage)
            Path(storage, arguments[0]).write_bytes(bytes(space.f_bavail * space.f_frsize))
        elif step == "hold":
            # Stops the storage's thread once it waits for its next job, so it holds nothing the other thread
            # needs, and keeps it stopped while the rest of the recorder runs on
            held = next(thread for thread in Path(f"/proc/{recorder.pid}/task").iterdir()
                if thread.name != str(recorder.pid))
            until(lambda: waiting(held, FUTEX))
            ptrace(PTRACE_SEIZE, int(held.name))
            ptrace(PTRACE_INTERRUPT, int(held.name))
            # Until it has stopped
            os.waitpid(int(held.name), WALL)
        elif step == "immutable":
            # A /tmp that takes no new file, while files open in it can still be written (chattr(1)). A read-only
            # remount is refused while the recorder holds its lock file open for writing
            subprocess.run(["chattr", "+i", "/tmp"], check=True)
        elif step == "inject":
            os.write(tunnels[arguments[0]], bytes.fromhex(arguments[1]))
        elif step == "kernel":
            # Ended with a line break, as the kernel's own lines are: Linux holds back a line without one for more
            Path("/dev/kmsg").write_text(arguments[0] + "\n")
        elif step == "links":
            for name, address in LINKS.items():
                tunnels[name] = tunnel(name.encode())
                subprocess.run(["ip", "address", "add", f"{address}/24", "dev", name], check=True)
                subprocess.run(["ip", "link", "set", name, "up"], check=True)
                threading.Thread(args=(tunnels[name],), daemon=True, target=gone).start()
        elif step == "lock":
            # Whether the lock file holds the running recorder's number, and nothing else
            measured.append(Path(desk.PID_FILE).read_text() == f"{recorder.pid}\n")
        elif step == "move":
            # Written beside it, then moved in under its name
            Path("/tmp", "." + arguments[0]).write_bytes(bytes.fromhex(arguments[1]))
            Path("/tmp", "." + arguments[0]).rename(Path("/tmp", arguments[0]))
        elif step == "mutable":
            # A file or folder of the storage that can change again (chattr(1))
            subprocess.run(["chattr", "-i", Path(storage, arguments[0])], check=True)
        elif step == "nice":
            # The priority the recorder's first thread, the one whose number is the process's, runs at, then each other
            # thread's
            others = [int(thread.name) for thread in Path(f"/proc/{recorder.pid}/task").iterdir()
                if thread.name != str(recorder.pid)]
            measured.append([os.getpriority(os.PRIO_PROCESS, thread) for thread in [recorder.pid, *others]])
        elif step == "ottocast":
            # Ottocast's CarPlay program lighting the light in a round that looked for the take-over file just before
            # the recorder made it (docs/recorder.md)
            until(Path(desk.TAKE_OVER).exists)
            Path(LIGHT).write_text("1")
        elif step == "pause":
            recorder.send_signal(signal.SIGSTOP)
        elif step == "priority":
            # The priority the recorders started after this start at, whatever the test runs at: this thread's own,
            # which a process it starts takes on (sched(7))
            os.setpriority(os.PRIO_PROCESS, 0, arguments[0])
        elif step == "release":
            # The storage's thread, unless the recorder ended and took it along
            if held:
                ptrace(PTRACE_DETACH, int(held.name))
        elif step == "remove":
            Path(storage, arguments[0]).unlink()
        elif step == "resume":
            recorder.send_signal(signal.SIGCONT)
        elif step == "run":
            # A recorder that has to end by itself, as one started while another runs, and how it ended. Bounded, since
            # one that waits instead would wait for good (chosen: in the emulator, 10 runs started while another ran
            # and 10 with a pipe as their lock file each ended within 0.023 s on this PC, 2026-12-21)
            measured.append(subprocess.run([*json.loads(command), storage], timeout=10).returncode)
        elif step == "signal":
            # SIGTERM while the storage's thread is held, then until the recorder either has ended, which ends that
            # thread too, its only news while held, or waits for that thread, and whether it ended
            recorder.terminate()
            main = Path(f"/proc/{recorder.pid}/task/{recorder.pid}")
            ended = False
            while not ended and not waiting(main, FUTEX):
                ended = os.waitpid(int(held.name), WALL | os.WNOHANG)[0] != 0
                time.sleep(0.01)
            if ended:
                held = None
            measured.append(ended)
        elif step == "sleep":
            time.sleep(arguments[0])
        elif step == "small":
            # A storage of its own, with these options for tmpfs
            Path(storage).mkdir(exist_ok=True)
            subprocess.run(["mount", "-t", "tmpfs", "-o", arguments[0], "tmpfs", storage], check=True)
        elif step == "spaced":
            # Sends this many entries this far apart, each message with its number, and times when each reaches
            # this file in the storage, from the first sent, up to a limit. None for one that never did
            record, count, gap, limit, *fields = arguments
            lines = [f"{fields[5]}: {numbered(fields[6], number)}\n" for number in range(count)]
            arrived = [None] * count
            sent = 0
            start = time.monotonic()
            while None in arrived and time.monotonic() < start + limit:
                if sent < count and time.monotonic() >= start + sent * gap:
                    send(entry(*fields[:6], numbered(fields[6], sent)))
                    sent += 1
                text = Path(storage, record).read_text()
                for number in range(sent):
                    if arrived[number] is None and lines[number] in text:
                        arrived[number] = time.monotonic() - start
                time.sleep(0.005)
            measured.append(arrived)
        elif step == "start":
            recorder = subprocess.Popen([*json.loads(command), storage])
            # Ready once its packet socket, the last of its sources to start, takes every protocol, 0003 in the list's
            # Proto column (if_ether.h's ETH_P_ALL), and its first thread then waits on its sources, which the
            # emulator does for it in ppoll(2), or once it has ended
            first = Path(f"/proc/{recorder.pid}/task/{recorder.pid}")
            until(lambda: recorder.poll() is not None
                or any(row[3] == "0003" for row in packet_sockets()) and waiting(first, POLLS))
        elif step == "stop":
            recorder.kill()
            recorder.wait()
        elif step == "symlink":
            os.symlink(arguments[1], Path("/tmp", arguments[0]))
        elif step == "tcp":
            # A connection on lo, opened, sent the content and closed
            with socket.create_server(("127.0.0.1", arguments[0])) as server:
                with socket.create_connection(("127.0.0.1", arguments[0])) as client:
                    client.sendall(bytes.fromhex(arguments[1]))
                    server.accept()[0].close()
        elif step == "term":
            # As the PC's script and the dongle's shutdown end it, then until it has ended
            recorder.terminate()
            recorder.wait(10)
        elif step == "tunnel":
            # A link up with this name, given in hex, which inject names it by
            name = bytes.fromhex(arguments[0])
            tunnels[arguments[0]] = tunnel(name)
            subprocess.run([b"ip", b"link", b"set", name, b"up"], check=True)
        elif step == "tunnels":
            # Many more links at once, each with its own events
            for count in range(arguments[0]):
                tunnel(f"extra{count}".encode())
        elif step == "udp":
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
                for _ in range(arguments[3]):
                    sender.sendto(bytes.fromhex(arguments[2]), (arguments[0], arguments[1]))
        elif step == "uevent":
            # A kernel event's fields sent by a process, not the kernel
            with socket.socket(socket.AF_NETLINK, socket.SOCK_DGRAM, KERNEL_EVENTS[0]) as sender:
                sender.sendto(b"".join(field.encode() + b"\0" for field in arguments), (0, KERNEL_EVENTS[1]))
        elif step == "unlit":
            # The dongle without its light
            Path(LIGHT).unlink()
        elif step == "unlogged":
            # The dongle without Ottocast's log
            Path("/dev/log_main").unlink()
        elif step == "until":
            # Until the recorder's clock reads this many seconds
            time.sleep(max(0, arguments[0] - offset / 1e9 - time.monotonic()))
        elif step == "watch":
            # What the light's switch holds over this many seconds, each change with its time, and whether the light
            # is taken from Ottocast's CarPlay program at the end
            changes = []
            start = time.monotonic()
            now = start
            while now < start + arguments[0]:
                value = light()
                if not changes or changes[-1][1] != value:
                    changes.append([round(now - start, 3), value])
                time.sleep(0.005)
                now = time.monotonic()
            watched.append({"changes": changes, "taken": Path(desk.TAKE_OVER).exists()})
        elif step == "wipe":
            shutil.rmtree(Path(storage, arguments[0]))
        elif step == "zeros":
            # A file in /tmp of this many zero bytes, none of them written, so it takes no room
            with Path("/tmp", arguments[0]).open("wb") as file:
                file.truncate(arguments[1])

    shutil.copytree(storage, out)
    Path(out).with_name("measured.json").write_text(json.dumps(measured))
    Path(out).with_name("watched.json").write_text(json.dumps(watched))
