import json
import re
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import unittest
import uuid

from pathlib import Path

from dongle.recorder import build

# From docs/recorder.md
HEAD = 512 << 10
KEPT_PER_FLOW = 8 << 10
SHARE = 1 << 20
TAIL = 128 << 10

# The car's /info as Ottocast saves it, a 4-byte length, low byte first, then the answer: whole, and cut short
INFO = (bytes([5, 0, 0, 0]) + b"/info").hex()
INFO_CUT = (bytes([9, 0, 0, 0]) + b"/info").hex()
LINE = re.compile(r"\d+\.\d{6} (event|file|flow|kernel|log|packet|recorder) ")
# Ottocast's process that logs as [rcpp], and its thread, as seen in the dongle's log
PROCESS = [651, 652]
REPOSITORY = Path(__file__).parents[2]
# Takes what Linux counts as sent to the car past a mebibyte, when CarPlay counts as up (docs/recorder.md): 1,050
# datagrams of 1,000 bytes, 50 at a time, each lot read by the recorder before the next is sent
TO_CARPLAY = [["udp", "10.0.0.2", 9000, "00" * 1000, 50], ["drain"]] * 21


class RecorderTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # Not in /tmp, which the recorder's own namespace replaces
        folder = tempfile.TemporaryDirectory(dir="/var/tmp")
        cls.addClassCleanup(folder.cleanup)
        cls.folder = Path(folder.name)

        for name, program in [("recorder", build.recorder()), ("recorder-for-pc", build.recorder_for_pc())]:
            (cls.folder / name).write_bytes(program)
            (cls.folder / name).chmod(0o755)

    def check_blinks(self, light):
        # Taken from Ottocast's CarPlay program, and on and off a quarter of a second apart from its first change on
        # (docs/recorder.md)
        changes = light["changes"][1:]
        times = [time for time, _ in changes]
        self.assertTrue(light["taken"])
        self.assertEqual({value for _, value in changes}, {"0", "1"})
        self.assertGreaterEqual(len(times), 6)
        # By the median gap, since one gap can be far off: in 30 runs on this PC, 250 of 254 gaps were 0.245 to
        # 0.256 s and the rest up to 0.333 s, while builds that blinked every fifth and every third of a second had
        # medians of about 0.199 and 0.334 s (2026-12-21)
        self.assertAlmostEqual(statistics.median(later - earlier for earlier, later in zip(times, times[1:])), 0.25,
            delta=0.02)

    def record(self, steps, storage=None, uptime=10, recorder=None):
        # Runs the steps with Linux up for about this many seconds at the start, and gives a copy of the storage. The
        # recorder runs in the emulator, built for the dongle, unless it's given another way to run
        if recorder is None:
            recorder = ["qemu-arm", str(self.folder / "recorder")]
        if storage is None:
            storage = Path(tempfile.mkdtemp(dir=self.folder))
        out = Path(tempfile.mkdtemp(dir=self.folder)) / "storage"

        # In namespaces of its own, processes included, so a run past its time is ended with all it started (chosen)
        command = ["unshare", "--kill-child", "--mount", "--mount-proc", "--net", "--pid", sys.executable, "-B", "-m",
            "tests.recorder.inside", json.dumps(recorder), storage, out, str(uptime), json.dumps(steps)]
        subprocess.run(command, check=True, cwd=REPOSITORY, timeout=120)

        return out

    def test_a_count_of_lost_packets_linux_wont_give_is_recorded_as_unread(self):
        # The emulator refuses Linux's count of them (PACKET_STATISTICS: error 95, qemu 11.2.0), which musl, the C
        # library the recorder's build for the dongle has in it, calls "Not supported". The minute ends 60 s after
        # Linux starts, and its records reach storage within a second
        steps = [["start"], ["udp", "127.0.0.1", 38190, "00", 1], ["until", 62], ["stop"]]

        start = self.record(steps, uptime=57) / "1"

        self.assertIn("lost unread: Not supported (os error 95)", records(start, "recorder"))

    def test_a_links_name_is_written_as_any_record_is(self):
        # A name with a byte outside printable ASCII and a backslash, which Linux allows, in its kernel event and on
        # a link where a TCP packet that opens a connection arrives
        name = b"t\xff\\n".hex()
        steps = [["start"], ["tunnel", name], ["inject", name, ipv4_tcp("10.0.2.2", "10.0.2.1", [1000, 7000], 0x02)],
            ["sleep", 2], ["stop"]]

        start = self.record(steps) / "1"

        self.assertTrue(any("INTERFACE=t\\xff\\x5cn" in event.split(" ") for event in records(start, "event")))
        self.assertIn("t\\xff\\x5cn in tcp 10.0.2.2:1000 10.0.2.1:7000 40 02", records(start, "packet"))

    def test_a_long_start_keeps_its_beginning_and_its_end(self):
        # More than a share of records, which memory holds only while the storage writes them
        steps = [["start"], ["entries", 300, *PROCESS, 5, 0, 3, "[rcpp]", "entry {count} " + "x" * 4000],
            ["sleep", 3], ["stop"]]

        start = self.record(steps) / "1"

        tails = tails_of(start)
        self.assertEqual(len(tails), 2)
        self.assertEqual(int(tails[1].name[5:]), int(tails[0].name[5:]) + 1)
        # A file goes on until the next piece won't fit, and a piece here is at most two of these entries, under 8 KiB
        self.assertTrue(HEAD - (8 << 10) < (start / "record").stat().st_size <= HEAD)
        self.assertTrue(TAIL - (8 << 10) < tails[0].stat().st_size <= TAIL)
        self.assertLessEqual(tails[1].stat().st_size, TAIL)
        self.assertIn("entry 0 ", (start / "record").read_text())
        self.assertIn("entry 299 ", tails[1].read_text())

    def test_a_record_the_full_storage_cuts_off_and_cant_take_back_is_ended_and_counted(self):
        # A record that can't be cut short, as on a full jffs2 (docs/recorder.md), with 96 bytes left in its last page:
        # room for the short entry and part of the long one. Started 3 s before, so the recorder has read the PC's
        # kernel log, which would take the room
        steps = [["small", "size=4m"], ["start"], ["sleep", 3], ["pause"], ["align", "1/record", 4000],
            ["appendonly", "1/record"], ["full", "filler"], ["resume"], rcpp(5, "short"),
            ["appears", "1/record", "[rcpp]: short", 3], rcpp(6, "x" * 5000), ["sleep", 1], ["remove", "filler"],
            rcpp(7, "after"), ["appears", "1/record", "[rcpp]: after", 3], ["stop"]]

        start = self.record(steps) / "1"

        lines = (start / "record").read_text().splitlines()
        logged = [line for line in records(start, "log") if "[rcpp]" in line]
        cut = next(index for index, line in enumerate(lines) if "[rcpp]: x" in line)
        self.assertEqual(len(logged), 3)
        self.assertEqual(logged[0::2], ["5.000000000 651 652 3 [rcpp]: short", "7.000000000 651 652 3 [rcpp]: after"])
        self.assertTrue(("6.000000000 651 652 3 [rcpp]: " + "x" * 5000).startswith(logged[1]))
        self.assertTrue(lines[cut + 1].endswith(" recorder dropped 1"))
        self.assertTrue(all(LINE.match(line) for line in lines))

    def test_a_saved_session_without_the_cars_info_darkens_the_light_until_it_comes(self):
        # Its /info cut short, beside another of Ottocast's files shaped like a whole one. Ottocast lights the light
        # once more as the recorder makes its file, and the recorder darkens it a round of Ottocast's, 1.05 s
        # (docs/recorder.md), later
        steps = [["start"], ["links"], ["file", "lyHidDes.bin", INFO_CUT], ["file", "iapinfo.bin", INFO], *TO_CARPLAY,
            ["ottocast"], ["watch", 1.5], ["file", "lyHidDes.bin", INFO], ["sleep", 0.5], ["watch", 2], ["stop"]]

        dark, blinking = watched(self.record(steps))

        self.assertEqual([value for _, value in dark["changes"]], ["1", "0"])
        # 1.041 to 1.060 s in 20 runs on this PC (2026-12-21), from a watch that starts just after the file (chosen:
        # three times the most a run was off by)
        self.assertAlmostEqual(dark["changes"][1][0], 1.05, delta=0.03)
        self.assertTrue(dark["taken"])
        self.check_blinks(blinking)

    def test_a_start_cut_short_counts_as_bad(self):
        # Ended before it wrote any record, so only the folder it made as it started shows it ran
        storage = Path(tempfile.mkdtemp(dir=self.folder))

        for _ in range(3):
            out = self.record([["start"], ["stop"]], storage)

        self.assertEqual(sorted(start.name for start in out.iterdir()), ["1", "2"])

    def test_a_start_deleted_for_room_is_moved_out_of_the_starts_first(self):
        # Its deletion stops part way, at a file of 100 KiB that can't be deleted (chattr(1)), and the start before
        # left one that had begun. What's left of it still counts, so no other start goes, and though more records
        # come than the share holds, the storage holds no more than the share
        storage = Path(tempfile.mkdtemp(dir=self.folder))
        self.addCleanup(subprocess.run, ["chattr", "-R", "-i", storage], check=True)
        (storage / "gone").mkdir()
        (storage / "gone/old").touch()
        make_starts(storage)
        (storage / "1/kept").write_bytes(bytes(100 << 10))
        subprocess.run(["chattr", "+i", storage / "1/kept"], check=True)
        steps = [["start"], ["entries", 120, *PROCESS, 5, 0, 3, "[rcpp]", "x" * 4000], ["sleep", 3], ["stop"]]

        out = self.record(steps, storage)

        self.assertFalse((out / "1").exists())
        self.assertFalse((out / "gone/old").exists())
        self.assertTrue((out / "gone/kept").exists())
        self.assertTrue((out / "2").exists() and (out / "3").exists())
        self.assertLessEqual(stored(out), SHARE)

    def test_a_start_that_cant_be_moved_out_is_tried_again_with_the_next_write(self):
        # The oldest start's folder can't be renamed (chattr(1)) until the share is full, so records are dropped and
        # no other start goes in its place. Then it can, and goes with the next write that needs room: three records
        # of 4 KB, more than the room a full share has left, which is less than the piece that didn't fit
        storage = Path(tempfile.mkdtemp(dir=self.folder))
        self.addCleanup(subprocess.run, ["chattr", "-R", "-i", storage], check=True)
        make_starts(storage)
        subprocess.run(["chattr", "+i", storage / "1"], check=True)
        steps = [["start"], ["entries", 40, *PROCESS, 5, 0, 3, "[rcpp]", "x" * 4000], ["sleep", 2], ["mutable", "1"],
            ["entries", 3, *PROCESS, 6, 0, 3, "[rcpp]", "after {count} " + "x" * 4000], ["sleep", 2], ["stop"]]

        out = self.record(steps, storage)
        start = out / "4"

        self.assertEqual([(out / name).exists() for name in ["1", "2", "3"]], [False, True, True])
        self.assertTrue(any(line.startswith("dropped ") for line in records(start, "recorder")))
        self.assertIn("6.000000000 651 652 3 [rcpp]: after 2 " + "x" * 4000, records(start, "log"))

    def test_a_start_whose_folder_goes_starts_over_and_says_so(self):
        # As when Ottocast's reset page empties the storage (docs/recorder.md), once the light is the recorder's.
        # The copy of the car's /info goes with it, so the light goes dark
        steps = [["start"], ["links"], ["file", "lyHidDes.bin", INFO], *TO_CARPLAY, ["sleep", 2.5], ["pause"],
            ["wipe", "1"], ["resume"], rcpp(5, "after"), ["sleep", 2], ["watch", 0.5], ["stop"]]

        out = self.record(steps)
        start = out / "1"

        self.assertTrue((start / "carplay").exists())
        self.assertEqual(records(start, "recorder"), ["wiped"])
        self.assertIn("5.000000000 651 652 3 [rcpp]: after", records(start, "log"))
        self.assertEqual(watched(out), [{"changes": [[0, "0"]], "taken": True}])

    def test_after_a_start_with_carplay_the_next_takes_the_number_after_the_highest(self):
        # A run of bad starts ends with one that had CarPlay. The starts kept needn't begin at 1, a file named by a
        # number is no start but takes the number, and a folder named by one not in plain decimal is neither
        storage = Path(tempfile.mkdtemp(dir=self.folder))
        for mark in ["2/record", "3/carplay"]:
            (storage / mark).parent.mkdir(exist_ok=True)
            (storage / mark).touch()
        (storage / "7").touch()
        (storage / "09").mkdir()

        out = self.record([["start"], ["sleep", 2], ["stop"]], storage)

        self.assertTrue((out / "8/record").exists())

    def test_carplay_is_marked_once_the_car_has_been_sent_a_mebibyte(self):
        # All of TO_CARPLAY but its last lot, 1,000 datagrams of 1,000 bytes, are 1,028,000 bytes with their headers,
        # short of a mebibyte. What comes from the car doesn't count, though here it would take the total past a
        # mebibyte
        received = [["inject", "usb0", ipv4_udp("10.0.0.2", "10.0.0.1", [9000, 9000], bytes(1000))]] * 30
        steps = [["start"], ["links"], *TO_CARPLAY[:-2], *received, ["sleep", 2], ["stop"]]

        start = self.record(steps) / "1"
        later = self.record([*steps[:-2], ["udp", "10.0.0.2", 9000, "00" * 1000, 21], *steps[-2:]]) / "1"

        self.assertFalse((start / "carplay").exists())
        self.assertNotIn("carplay", records(start, "recorder"))
        self.assertTrue((later / "carplay").exists())
        self.assertIn("carplay", records(later, "recorder"))

    def test_content_is_kept_on_ottocasts_command_ports_and_picture_is_counted(self):
        # The minute ends 60 s after Linux starts, and its records reach storage within a second
        steps = [["start"], ["tcp", 38185, b"hello".hex()], ["tcp", 38190, b"picture".hex()], ["until", 62],
            ["stop"]]

        start = self.record(steps, uptime=56) / "1"

        packets = records(start, "packet")
        kept = [packet.split()[-1] for packet in packets if packet.split()[4].endswith(":38185")]
        flows = flows_to(start, 38190)
        self.assertIn(b"hello".hex(), kept)
        self.assertFalse(any(b"picture".hex() in packet for packet in packets))
        self.assertTrue(any(packet.split()[4].endswith(":38190") for packet in packets))
        self.assertEqual(len(flows), 1)
        self.assertEqual(flows[0][:3], ["lo", "in", "tcp"])
        self.assertEqual(len(flows[0]), 10)
        self.assertGreaterEqual(int(flows[0][6]), 20 + 20 + len(b"picture"))

    def test_each_flow_on_the_cars_and_the_iphones_links_keeps_its_first_8_kib(self):
        # And keeps none on another link. The minute ends 60 s after Linux starts, and its records reach storage
        # within a second
        content = bytes(range(250)) * 4
        other = b"eth0".hex()
        steps = [["start"], ["links"], ["tunnel", other], ["udp", "10.0.0.2", 9000, content.hex(), 10],
            ["inject", "wlan0", ipv4_udp("10.0.1.2", "10.0.1.1", [5353, 5353], content)],
            ["inject", other, ipv4_udp("10.0.2.2", "10.0.2.1", [5353, 5353], content)], ["until", 62], ["stop"]]

        start = self.record(steps, uptime=55) / "1"

        packets = [packet.split() for packet in records(start, "packet")]
        sent = [packet for packet in packets if packet[:2] == ["usb0", "out"]]
        flows = flows_to(start, 9000)
        self.assertEqual([packet[-1] for packet in sent], [content.hex()] * (KEPT_PER_FLOW // len(content) + 1))
        self.assertEqual([flow[5] for flow in flows], ["1"])
        self.assertIn(["wlan0", "in", "udp", "10.0.1.2:5353", "10.0.1.1:5353", str(28 + len(content)), "00",
            content.hex()], packets)
        self.assertFalse(any(packet[0] == "eth0" for packet in packets))

    def test_ended_it_writes_the_count_of_lost_packets_first(self):
        # Paused while packets come, then ended before any minute ends, so only the end writes the count. Built for
        # the PC, since the emulator takes the signal itself and refuses the count (test_lost_packets_are_recorded)
        steps = [["start"], ["pause"], ["udp", "127.0.0.1", 38190, "00" * 100, 5000], ["resume"], ["term"]]

        start = self.record(steps, recorder=[str(self.folder / "recorder-for-pc")]) / "1"

        lost = [int(line.split()[1]) for line in records(start, "recorder") if line.startswith("lost ")]
        self.assertEqual(len(lost), 1)
        self.assertGreater(lost[0], 0)

    def test_ended_it_writes_what_it_holds_first(self):
        # As the PC's script and the dongle's shutdown end it, with SIGTERM, while a record and a flow wait. The
        # storage's thread is held from before the signal until the rest of the recorder waits for it, so the test
        # doesn't rest on how fast that thread writes. Built for the PC, since the emulator takes the signal itself
        # and never passes it on (QEMU 11.2.0, linux-user/signal.c)
        steps = [["start"], ["udp", "127.0.0.1", 38190, "00", 1], ["drain"], rcpp(5, "last"), ["hold"], ["signal"],
            ["release"], ["ended"]]

        out = self.record(steps, recorder=[str(self.folder / "recorder-for-pc")])
        start = out / "1"

        self.assertEqual(measured(out), [False, 0])
        self.assertIn("5.000000000 651 652 3 [rcpp]: last", records(start, "log"))
        self.assertTrue(flows_to(start, 38190))

    def test_files_are_copied_at_the_start_and_each_time_they_are_written(self):
        steps = [["file", "lyHidDes.bin", "02000000abcd"], ["start"], ["sleep", 1], ["file", "lyHidDes.bin", "00"],
            ["file", "iapinfo.bin", "01"], ["file", "other.bin", "02"], ["move", "cpphyinfo.bin", "03"], ["sleep", 2],
            ["stop"]]

        start = self.record(steps) / "1"

        self.assertEqual((start / "lyHidDes.bin.1").read_bytes().hex(), "02000000abcd")
        self.assertEqual((start / "lyHidDes.bin.2").read_bytes().hex(), "00")
        self.assertEqual((start / "iapinfo.bin.1").read_bytes().hex(), "01")
        self.assertEqual((start / "cpphyinfo.bin.1").read_bytes().hex(), "03")
        self.assertFalse(list(start.glob("other.bin*")))
        self.assertEqual(records(start, "file"), ["lyHidDes.bin 6 lyHidDes.bin.1", "lyHidDes.bin 1 lyHidDes.bin.2",
            "iapinfo.bin 1 iapinfo.bin.1", "cpphyinfo.bin 1 cpphyinfo.bin.1"])

    def test_files_past_the_copies_part_of_the_share_are_named_and_left_out(self):
        # A quarter of the share, 256 KiB (docs/recorder.md): one alone past it, which is never read, so even a
        # gibibyte the dongle's memory couldn't hold costs nothing, then two that fit alone but not together
        steps = [["zeros", "cpphyinfo.bin", 1 << 30], ["start"], ["zeros", "iapinfo.bin", 200 << 10], ["sleep", 1],
            ["zeros", "lyHidDes.bin", 100 << 10], ["sleep", 2], ["stop"]]

        start = self.record(steps) / "1"

        self.assertEqual(records(start, "file"), ["cpphyinfo.bin 1073741824 cpphyinfo.bin.1",
            "iapinfo.bin 204800 iapinfo.bin.1", "lyHidDes.bin 102400 lyHidDes.bin.1"])
        self.assertEqual([file.name for file in start.glob("*.bin.*")], ["iapinfo.bin.1"])

    def test_files_that_arent_plain_files_are_left_unread(self):
        # A link to a whole /info, and a pipe nothing writes to
        steps = [["file", "info", INFO], ["symlink", "lyHidDes.bin", "info"], ["fifo", "iapinfo.bin"], ["start"],
            ["sleep", 2], ["stop"]]

        start = self.record(steps) / "1"

        self.assertEqual(records(start, "file"), [])

    def test_files_written_while_linux_lost_their_events_are_copied(self):
        # Paused while more files are written than Linux queues events for, so the event for lyHidDes.bin is lost
        steps = [["start"], ["sleep", 1], ["pause"], ["files"], ["file", "lyHidDes.bin", INFO], ["resume"],
            ["sleep", 3], ["stop"]]

        start = self.record(steps) / "1"

        self.assertEqual((start / "lyHidDes.bin.1").read_bytes().hex(), INFO)

    def test_its_reading_thread_runs_at_the_lowest_priority_and_its_storage_thread_at_the_usual(self):
        # Started at Linux's usual priority, 0, so the test shows what the recorder set and not what it took on from
        # whatever ran the test. Built for the PC, since the emulator's own threads keep the priority they started with
        steps = [["priority", 0], ["start"], ["nice"], ["stop"]]

        out = self.record(steps, recorder=[str(self.folder / "recorder-for-pc")])

        self.assertEqual(measured(out), [[19, 0]])

    def test_kernel_events_linux_lost_are_recorded(self):
        # Paused while 200 links come, each with its events, more than Linux queues for the recorder
        steps = [["start"], ["sleep", 1], ["pause"], ["tunnels", 200], ["resume"], ["sleep", 3], ["stop"]]

        start = self.record(steps) / "1"

        self.assertIn("lost events", records(start, "recorder"))

    def test_kernel_lines_are_recorded_from_the_oldest_kept(self):
        steps = [["kernel", "recorder test before"], ["start"], ["kernel", "recorder test \\ after"], ["sleep", 2],
            ["stop"]]

        lines = records(self.record(steps) / "1", "kernel")

        self.assertTrue(any(line.endswith(";recorder test before") for line in lines))
        # The kernel writes its backslash as \x5c, and the recorder its own on top
        self.assertTrue(any(line.endswith(";recorder test \\x5cx5c after") for line in lines))

    def test_lo_is_counted_once_and_whole_though_read_only_as_far_as_its_headers(self):
        # A datagram of 50,000 bytes to a port whose content isn't kept. The minute ends 60 s after Linux starts, and
        # its records reach storage within a second
        steps = [["start"], ["udp", "127.0.0.1", 38190, "00" * 50000, 1], ["until", 62], ["stop"]]

        start = self.record(steps, uptime=56) / "1"

        self.assertEqual([flow[:3] + flow[5:7] for flow in flows_to(start, 38190)], [["lo", "in", "udp", "1", "50028"]])

    def test_log_entries_are_recorded_from_the_oldest_with_their_fields(self):
        steps = [["entry", *PROCESS, 5, 150000002, 3, "[rcpp]", ""], ["start"],
            ["entry", *PROCESS, 6, 7, 4, "linkapp", "a\nb\\\u00e9"], ["sleep", 2], ["stop"]]

        lines = records(self.record(steps) / "1", "log")

        self.assertEqual(lines,
            ["5.150000002 651 652 3 [rcpp]: ", "6.000000007 651 652 4 linkapp: a\\x0ab\\x5c\\xc3\\xa9"])

    def test_lost_packets_are_recorded(self):
        # The receive queue holds a few hundred of these, so a paused recorder loses most of 5,000. Built for the PC,
        # since the emulator refuses Linux's count of them (PACKET_STATISTICS: error 95, qemu 11.2.0)
        steps = [["start"], ["sleep", 1], ["pause"], ["udp", "127.0.0.1", 38190, "00" * 100, 5000], ["resume"],
            ["until", 62], ["stop"]]

        start = self.record(steps, recorder=[str(self.folder / "recorder-for-pc")], uptime=52) / "1"

        lost = [int(line.split()[1]) for line in records(start, "recorder") if line.startswith("lost ")]
        self.assertEqual(len(lost), 1)
        self.assertGreater(lost[0], 0)

    def test_names_no_folder_of_this_pc(self):
        for name in ["recorder", "recorder-for-pc"]:
            for folder in [build.CRATE, Path.home()]:
                self.assertNotIn(str(folder).encode(), (self.folder / name).read_bytes())

    def test_new_links_events_are_recorded_and_events_a_process_sends_are_not(self):
        steps = [["start"], ["links"],
            ["uevent", "add@/devices/recorder-test", "ACTION=add", "DEVPATH=/devices/recorder-test"], ["sleep", 2],
            ["stop"]]

        lines = records(self.record(steps) / "1", "event")

        self.assertTrue(any({"ACTION=add", "INTERFACE=usb0"} <= set(line.split(" ")) for line in lines))
        self.assertFalse(any("recorder-test" in line for line in lines))

    def test_once_a_session_with_the_cars_info_is_saved_the_light_blinks(self):
        # The mark comes up to a second after the last of what's sent to the car, and the blinking a round of
        # Ottocast's after that
        steps = [["start"], ["links"], ["file", "lyHidDes.bin", INFO], *TO_CARPLAY, ["sleep", 1.5], ["watch", 3],
            ["stop"]]

        self.check_blinks(watched(self.record(steps))[0])

    def test_one_recorder_runs_at_a_time_and_its_lock_file_names_it(self):
        # A lock file a longer number was left in
        steps = [["file", "recorder.pid", b"99999999999\n".hex()], ["start"], ["run"], ["lock"], ["stop"]]

        out = self.record(steps)

        self.assertEqual(measured(out), [1, True])
        self.assertEqual([start.name for start in out.iterdir()], ["1"])

    def test_records_reach_storage_once_4_kib_wait(self):
        steps = [["start"], ["sleep", 1.5], rcpp(5, "x" * 4100), ["appears", "1/record", "x" * 4100, 3], ["stop"]]

        out = self.record(steps)

        # 0.011 s in 20 runs on this PC (2026-12-21), about how often the step looks, where a piece that waited for
        # its second would take up to one (chosen: about ten times what was measured)
        self.assertLess(measured(out)[0], 0.1)
        self.assertIn("5.000000000 651 652 3 [rcpp]: " + "x" * 4100, records(out / "1", "log"))

    def test_records_reach_storage_once_the_oldest_is_a_second_old(self):
        steps = [["start"], ["sleep", 1.5], rcpp(5, "now"), ["appears", "1/record", "[rcpp]: now", 5], ["stop"]]

        out = self.record(steps)

        # 1.006 to 1.016 s in 20 runs on this PC (2026-12-21), and less when an earlier record, such as a line of
        # this PC's own kernel log, which the recorder reads too, starts the second sooner
        self.assertLess(measured(out)[0], 1.1)
        start = out / "1"
        lines = (start / "record").read_text().splitlines()
        self.assertIn("5.000000000 651 652 3 [rcpp]: now", records(start, "log"))
        self.assertEqual(records(start, "recorder"), ["start"])
        self.assertTrue(all(LINE.match(line) for line in lines))
        # Linux's clock, which said 10 s when the steps began
        self.assertTrue(10 < float(lines[0].split()[0]) < 30)

    def test_records_waiting_reach_storage_together(self):
        # Five entries a tenth of a second apart, which a recorder that wrote each record as it came would hand over
        # one at a time. Records wait until the oldest is a second old, so these arrive together, or in two lots
        # when an earlier record, such as a line of this PC's own kernel log, starts the second sooner
        steps = [["start"], ["sleep", 1.5], ["spaced", "1/record", 5, 0.1, 5, *PROCESS, 5, 0, 3, "[rcpp]",
            "together {count}"], ["stop"]]

        arrived = measured(self.record(steps))[0]

        self.assertNotIn(None, arrived)
        # A new lot is one that arrived more than 50 ms after the one before
        arrived.sort()
        self.assertLessEqual(1 + sum(later - earlier > 0.05 for earlier, later in zip(arrived, arrived[1:])), 2)

    def test_sources_with_something_waiting_are_read_in_turn(self):
        # Two kernel lines and twenty packets to Ottocast's port for commands, whose content is kept so each is a
        # record, wait together once the recorder has read every older kernel line. Read in turn, the second line
        # comes before the last packet, where a recorder that read packets until none were left would read it
        # after all of them (docs/recorder.md). Each line holds this run's own name, since the kernel's log keeps
        # the lines of runs before. The record is there once the start's record is, within a second
        name = uuid.uuid4().hex
        steps = [["start"], ["sleep", 1.5], ["kernel", f"{name} caught up"],
            ["appears", "1/record", f"{name} caught up", 30], ["pause"], ["kernel", f"{name} first"],
            ["kernel", f"{name} second"], ["udp", "127.0.0.1", 38185, "00", 20], ["resume"],
            ["appears", "1/record", f"{name} second", 30], ["term"]]

        lines = (self.record(steps) / "1/record").read_text().splitlines()

        second = lines.index(next(line for line in lines if line.endswith(f";{name} second")))
        packets = [index for index, line in enumerate(lines) if line.split()[1] == "packet"]
        self.assertEqual(len(packets), 20)
        self.assertLess(second, packets[-1])

    def test_storage_full_drops_records_and_carries_on(self):
        # Once the start's first records are in, only the rest of the record's last page is left, so the next piece,
        # past 4 KiB, is written in part before the storage runs out
        steps = [["small", "size=4m"], ["start"], ["sleep", 1.5], ["full", "filler"],
            ["entries", 3, *PROCESS, 5, 0, 3, "[rcpp]", "lost {count} " + "x" * 5000], ["sleep", 2],
            ["remove", "filler"], rcpp(6, "kept"), ["sleep", 1.5], rcpp(7, "kept again"), ["sleep", 2], ["stop"]]

        start = self.record(steps) / "1"

        dropped = [int(line.split()[1]) for line in records(start, "recorder") if line.startswith("dropped ")]
        self.assertEqual(len(dropped), 1)
        self.assertGreaterEqual(dropped[0], 3)
        self.assertEqual([line for line in records(start, "log") if "lost" in line or "kept" in line],
            ["6.000000000 651 652 3 [rcpp]: kept", "7.000000000 651 652 3 [rcpp]: kept again"])
        self.assertTrue(all(LINE.match(line) for line in (start / "record").read_text().splitlines()))

    def test_the_carplay_mark_waits_for_room(self):
        # Room for four files and folders: the storage's own, the filler, the start's folder and its record (tmpfs
        # counted so on this PC, 2026-12-20). So the mark finds none until the filler goes, and the light stays
        # Ottocast's until then
        steps = [["small", "size=4m,nr_inodes=4"], ["fill", "filler"], ["start"], ["links"], *TO_CARPLAY,
            ["sleep", 2], ["watch", 0.5], ["remove", "filler"], rcpp(5, "room"), ["sleep", 3], ["watch", 0.5],
            ["stop"]]

        out = self.record(steps)
        start = out / "1"

        self.assertIn("carplay", records(start, "recorder"))
        self.assertTrue((start / "carplay").exists())
        self.assertEqual(watched(out), [{"changes": [[0, "x"]], "taken": False},
            {"changes": [[0, "0"]], "taken": True}])

    def test_the_light_is_left_to_ottocast_until_a_session_is_saved(self):
        steps = [["start"], ["links"], ["file", "lyHidDes.bin", INFO], ["sleep", 1.5], ["watch", 1], ["stop"]]

        self.assertEqual(watched(self.record(steps)), [{"changes": [[0, "x"]], "taken": False}])

    def test_the_oldest_start_goes_first_to_stay_in_the_share(self):
        storage = Path(tempfile.mkdtemp(dir=self.folder))
        make_starts(storage)
        # With a copy of one of Ottocast's files that takes most of the copies' part of the share
        steps = [["zeros", "iapinfo.bin", 250 << 10], ["start"],
            ["entries", 50, *PROCESS, 5, 0, 3, "[rcpp]", "x" * 4000], ["sleep", 3], ["stop"]]

        out = self.record(steps, storage)

        # 1 goes, and 2 too when the start's copy of this PC's kernel log needs the room as well
        self.assertIn(sorted(start.name for start in out.iterdir()), [["2", "3", "4"], ["3", "4"]])
        self.assertLessEqual(stored(out), SHARE)

    def test_two_starts_without_carplay_in_a_row_turn_it_off(self):
        # After a start that had it, so only the two newest count. The start that turns it off finds a start part way
        # through being deleted, and leaves it as it is
        storage = Path(tempfile.mkdtemp(dir=self.folder))
        (storage / "1").mkdir()
        (storage / "1/carplay").touch()
        steps = [["start"], ["sleep", 2], ["stop"]]
        for _ in range(2):
            self.record(steps, storage)
        (storage / "gone").mkdir()
        (storage / "gone/record").write_bytes(b"left")

        out = self.record(steps, storage)

        self.assertEqual(sorted(path.name for path in out.iterdir()), ["1", "2", "3", "gone"])
        self.assertEqual([path.name for path in (out / "gone").iterdir()], ["record"])
        self.assertEqual((out / "gone/record").read_bytes(), b"left")

    def test_unit_tests_pass(self):
        # A cold build and run took 7.2 s on this PC and a warm run under 1 s (2026-12-21), so a unit test that never
        # ends fails here instead of holding the run up (chosen: about eight times the cold run)
        subprocess.run(["cargo", "test", "--locked", "--quiet"], check=True, cwd=build.CRATE, timeout=60)

    def test_what_the_storage_couldnt_delete_of_a_start_still_counts_at_the_next(self):
        # A start part way through being deleted, stopped at a file of 100 KiB that can't be deleted (chattr(1)),
        # beside three starts, so the share has room for 24 KiB, and more records come than that
        storage = Path(tempfile.mkdtemp(dir=self.folder))
        self.addCleanup(subprocess.run, ["chattr", "-R", "-i", storage], check=True)
        (storage / "gone").mkdir()
        (storage / "gone/kept").write_bytes(bytes(100 << 10))
        subprocess.run(["chattr", "+i", storage / "gone/kept"], check=True)
        make_starts(storage)
        steps = [["start"], ["entries", 40, *PROCESS, 5, 0, 3, "[rcpp]", "x" * 4000], ["sleep", 3], ["stop"]]

        out = self.record(steps, storage)

        self.assertTrue(all((out / start).exists() for start in ["1", "2", "3"]))
        self.assertLessEqual(stored(out), SHARE)

    def test_when_tmp_cant_take_its_file_the_light_is_left_to_ottocast(self):
        steps = [["start"], ["links"], ["file", "lyHidDes.bin", INFO], ["immutable"], *TO_CARPLAY, ["sleep", 1.5],
            ["watch", 1], ["stop"]]

        self.assertEqual(watched(self.record(steps)), [{"changes": [[0, "x"]], "taken": False}])

    def test_while_packets_go_to_the_car_its_count_is_read_a_second_after_the_first(self):
        # One every 0.3 s for 4.5 s after the count passes a mebibyte, so a read put off by each packet would come
        # only after the last
        trickle = [["udp", "10.0.0.2", 9000, "00", 1], ["sleep", 0.3]] * 15
        steps = [["start"], ["links"], *TO_CARPLAY, *trickle, rcpp(5, "after"), ["sleep", 2], ["stop"]]

        lines = (self.record(steps) / "1/record").read_text().splitlines()

        sources = [line.split(" ", 1)[1] for line in lines]
        self.assertLess(sources.index("recorder carplay"), sources.index("log 5.000000000 651 652 3 [rcpp]: after"))
        self.assertEqual(sources.count("recorder carplay"), 1)

    def test_with_a_pipe_in_place_of_its_lock_file_it_ends_with_an_error_and_records_nothing(self):
        # A pipe nothing reads, which an open that waits for a reader would wait on for good
        out = self.record([["fifo", "recorder.pid"], ["run"]])

        self.assertEqual(measured(out), [1])
        self.assertEqual(list(out.iterdir()), [])

    def test_without_a_light_it_records_on_and_leaves_the_light_to_ottocast(self):
        # Watched once the mark is in: the count is read a second after the first packet to the car, and the record
        # that CarPlay is up reaches storage within a second of that (docs/recorder.md)
        steps = [["unlit"], ["start"], ["links"], ["file", "lyHidDes.bin", INFO], *TO_CARPLAY, ["sleep", 2],
            ["watch", 0.5], ["stop"]]

        out = self.record(steps)

        self.assertEqual(records(out / "1", "recorder"),
            ["start", "no light: No such file or directory (os error 2)", "carplay"])
        self.assertEqual(watched(out), [{"changes": [[0, None]], "taken": False}])

    def test_without_one_of_its_sources_it_ends_with_an_error_and_records_nothing(self):
        out = self.record([["unlogged"], ["start"], ["ended"]])

        self.assertEqual(measured(out), [1])
        self.assertEqual(list(out.iterdir()), [])

    def test_without_room_for_its_starts_folder_it_ends_with_an_error_and_records_nothing(self):
        # A storage with room for no file or folder but its own (tmpfs counted so on this PC, 2026-12-20)
        out = self.record([["small", "nr_inodes=1"], ["start"], ["ended"]])

        self.assertEqual(measured(out), [1])
        self.assertEqual(list(out.iterdir()), [])


def flows_to(start, port):
    # The start's flows to this port, each split into its fields
    return [flow.split() for flow in records(start, "flow") if flow.split()[4].endswith(f":{port}")]


def ipv4(source, destination, protocol, payload):
    # RFC 791's header with no options, then the payload, in hex. Nothing checks the sums before the recorder sees it
    header = struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(payload), 0, 0, 64, protocol, 0,
        socket.inet_aton(source), socket.inet_aton(destination))

    return (header + payload).hex()


def ipv4_tcp(source, destination, ports, flags):
    # RFC 9293's header, with no content
    return ipv4(source, destination, 6, struct.pack("!HHIIBBHHH", *ports, 0, 0, 0x50, flags, 0, 0, 0))


def ipv4_udp(source, destination, ports, content):
    # RFC 768's header, then the content
    return ipv4(source, destination, 17, struct.pack("!HHHH", *ports, 8 + len(content), 0) + content)


def make_starts(storage):
    # Starts 1, 2 and 3, each with CarPlay and a record of 300 KiB, so together they take most of the share
    for start in ["1", "2", "3"]:
        (storage / start).mkdir()
        (storage / start / "carplay").touch()
        (storage / start / "record").write_bytes(bytes(300 << 10))


def measured(out):
    # What the run's steps measured, in order: how long each "appears" step waited, in seconds, how each "ended" and
    # "run" step's recorder ended, whether each "lock" step found the running recorder named, what each "nice" step
    # read, whether each "signal" step found the recorder ended, and when each "spaced" step's entries arrived
    return json.loads(out.with_name("measured.json").read_text())


def rcpp(seconds, message):
    # An entry of Ottocast's process that logs as [rcpp], at priority 3, from this many seconds on its clock
    return ["entry", *PROCESS, seconds, 0, 3, "[rcpp]", message]


def records(start, source):
    # The start's records from one source, from record and then its tails in order
    lines = [line for file in [start / "record", *tails_of(start)] for line in file.read_text().splitlines()]

    return [line.split(" ", 2)[2] for line in lines if line.split(" ", 2)[1] == source]


def stored(out):
    # What the files in the storage take
    return sum(path.stat().st_size for path in out.rglob("*") if path.is_file())


def tails_of(start):
    # The start's tails, in order
    return sorted(start.glob("tail-*"), key=lambda tail: int(tail.name[5:]))


def watched(out):
    # What each of the run's "watch" steps saw of the light
    return json.loads(out.with_name("watched.json").read_text())


if __name__ == "__main__":
    unittest.main()
