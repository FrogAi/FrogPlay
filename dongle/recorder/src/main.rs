//! The recorder on the dongle, run as `recorder FOLDER`. It saves what the dongle, the car and the iPhone say to each
//! other in FOLDER, a folder for each start. `docs/recorder.md` has the rest.

use std::borrow::Cow;
use std::collections::HashMap;
use std::error::Error;
use std::ffi::{CStr, OsStr};
use std::fs::{self, File, OpenOptions, ReadDir};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use std::{env, mem, process, ptr, thread};

use recorder::{CAR, Flows, SECOND, escape, event, file_events, lo_filter, log_entry, packet, record, whole_info};

// From docs/recorder.md: what Linux counts as sent to the car before CarPlay counts as up, and how long after something
// goes to the car that count is read (chosen: so while picture flows, the mark comes about a second late at most)
const CARPLAY: u64 = 1 << 20;
const CAR_COUNT_AGE: u64 = SECOND;
// The file Ottocast writes that's the car's /info, then the three files it writes and where (docs/recorder.md)
const INFO: &str = "lyHidDes.bin";
const FILES: [&str; 3] = ["cpphyinfo.bin", "iapinfo.bin", INFO];
const FILES_FOLDER: &CStr = c"/tmp";
// Where a start goes while it's deleted, a name no start has
const GONE: &str = "gone";
// Linux's uevent group for the kernel's own events (lib/kobject_uevent.c)
const KERNEL_EVENTS: u32 = 1;
// The largest packet of any link here, lo's, 64 KiB (drivers/net/loopback.c), which is more than any other source gives
// in one read
const LARGEST_READ: usize = 64 << 10;
// The file whose lock a running recorder holds, which names its process for the PC's scripts (desk.py)
const LOCK: &str = "/tmp/recorder.pid";
// The start's mark that CarPlay came up in it (docs/recorder.md)
const MARK: &str = "carplay";
// The lowest priority Linux gives a thread (setpriority(2)), for the thread that reads, so Ottocast's programs get the
// processor first. The storage's thread stays at 0, Ottocast's ordinary priority: it holds the storage's and the flash
// chip's locks while it writes, which Ottocast's programs wait on too, and Linux lends a lock's holder none of a
// waiter's priority (on the PC, a writer at 19 held a waiter up for as long as 159 ms, one at 0 for
// 17 ms)
const NICE: i32 = 19;
// A packet socket's address with nothing in it, for one to set or for recvfrom to fill in
const NO_LINK: libc::sockaddr_ll = libc::sockaddr_ll {sll_addr: [0; 8], sll_family: 0, sll_halen: 0, sll_hatype: 0,
    sll_ifindex: 0, sll_pkttype: 0, sll_protocol: 0};
// The size that sends a piece, which is a page, and the most a piece waits (docs/recorder.md)
const PIECE: usize = 4 << 10;
const PIECE_AGE: u64 = SECOND;
// The recorder's share of the storage, the most one start's record and each of its tails take, and what's left beside
// the record and two tails for the copies of the files (docs/recorder.md; chosen: half the share keeps a long start's
// beginning, and two tails of an eighth each its end)
const SHARE: u64 = 1 << 20;
const HEAD: u64 = SHARE / 2;
const TAIL: u64 = SHARE / 8;
const COPIES: u64 = SHARE - HEAD - 2 * TAIL;
// What Linux may hold of packets for the recorder before it reads them. Linux counts each packet at the memory it took
// before lo_filter cut it short (net/packet/af_packet.c's packet_rcv), so one of lo's 64 KiB packets counts in full
// though only its headers wait, and Linux's usual limit for a socket, 163,840 bytes on the dongle (net/core/sock.c),
// holds two of them. A share, as for the records waiting (chosen)
const PACKET_QUEUE: u64 = SHARE;
// The light (docs/recorder.md): each half of its blink, its switch in Ottocast's driver, how long a round of
// Ottocast's CarPlay program takes to set it again, and the file that has that program leave it alone. Its rounds are
// 1 s apart (its own log, 2026-12-20), and the twentieth more is a margin (chosen). A blink about twice a second is
// chosen, and so is the quarter
const BLINK: u64 = SECOND / 4;
const LIGHT: &str = "/sys/class/misc/ly_misc_dev/ly/blue_func";
const ROUND: u64 = SECOND + SECOND / 20;
const TAKE_OVER: &str = "/tmp/lyp2pmode";

/// One of libc's socket addresses, which Linux reads and fills in as plain bytes
///
/// # Safety
///
/// Only for one that any bytes are a value of, since recvfrom may leave it so
unsafe trait Address {}

// Made of integers alone
unsafe impl Address for libc::sockaddr_ll {}
unsafe impl Address for libc::sockaddr_nl {}

enum Job {
    Copy {bytes: Vec<u8>, info: bool, name: String},
    Mark,
    Piece {dropped: usize, text: Vec<u8>},
}

struct Recorder {
    carplay: bool,

    dropped: usize,

    // When Linux's count of what's been sent to the car is next read, and when the records waiting are next handed to
    // the storage
    car_due: Option<u64>,
    piece_due: Option<u64>,

    buffer: Vec<u8>,

    copies: HashMap<&'static str, u32>,
    links: HashMap<i32, String>,

    flows: Flows,

    jobs: Sender<Job>,

    waiting: Arc<AtomicUsize>,
}

impl Recorder {
    // Holds the record for storage, or counts it as dropped when memory already holds a share
    fn add(&mut self, time: u64, source: &str, text: &str) -> bool {
        let line = record(time, source, text);
        if !self.hold(line.len()) {
            self.dropped += 1;
            return false;
        }

        self.buffer.extend_from_slice(line.as_bytes());
        self.piece_due.get_or_insert(time + PIECE_AGE);
        if self.buffer.len() >= PIECE {
            self.send();
        }

        true
    }

    // Reads Linux's count of what's been sent to the car, which there is none of before its link appears, and marks
    // the start once CarPlay counts as up
    fn check_car(&mut self, time: u64) {
        self.car_due = None;
        if let Ok(sent) = fs::read_to_string(format!("/sys/class/net/{CAR}/statistics/tx_bytes"))
            && sent.trim().parse::<u64>().is_ok_and(|sent| sent >= CARPLAY) {
            self.carplay = true;
            self.add(time, "recorder", MARK);
            self.jobs.send(Job::Mark).unwrap();
        }
    }

    // Hands the storage a copy of one of Ottocast's files to keep, with a `file` record that names the copy whether the
    // storage keeps it or not. Ottocast writes plain files there, so anything else in its place is left unread
    fn copy(&mut self, name: &'static str) {
        // Gone again before it could be read: the next write brings it back
        let Ok(file) = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(ottocast_file(name)) else {
            return;
        };
        let Ok(metadata) = file.metadata() else {
            return;
        };
        if !metadata.is_file() {
            return;
        }
        // One too big for the copies' part of the share is named by its size and not read. One that grows past it
        // while it's read is read only a byte past it
        let mut bytes = Vec::new();
        let size;
        if metadata.len() > COPIES {
            size = metadata.len();
        } else {
            // Room for it as it is, so one that hasn't grown holds no more memory than it takes
            bytes.reserve_exact(metadata.len() as usize);
            if file.take(COPIES + 1).read_to_end(&mut bytes).is_err() {
                return;
            }
            size = bytes.len() as u64;
        }

        let count = self.copies.entry(name).or_default();
        *count += 1;
        let copy = format!("{name}.{count}");
        if self.add(now(), "file", &format!("{name} {size} {copy}")) && size <= COPIES && self.hold(bytes.capacity()) {
            let info = name == INFO && whole_info(&bytes);
            self.jobs.send(Job::Copy {bytes, info, name: copy}).unwrap();
        }
    }

    // Writes the flows whose minute has ended by this time, and the kernel's count of the packets lost since it last
    // said. Reading the count starts it again (packet(7))
    fn count(&mut self, until: u64, packets: &File) {
        // Every link a flow is on was named as its first packet came
        let links = &self.links;
        let flows = self.flows.due(until, |link| links[&link].clone());
        for text in flows {
            self.add(now(), "flow", &text);
        }

        let mut counts_size = size_of::<libc::tpacket_stats>() as u32;
        let mut counts = libc::tpacket_stats {tp_drops: 0, tp_packets: 0};
        // Rust's library has no packet sockets
        if let Err(error) = checked(unsafe { libc::getsockopt(packets.as_raw_fd(), libc::SOL_PACKET,
            libc::PACKET_STATISTICS, (&raw mut counts).cast(), &mut counts_size) }) {
            self.add(now(), "recorder", &format!("lost unread: {error}"));
        } else if counts.tp_drops > 0 {
            self.add(now(), "recorder", &format!("lost {}", counts.tp_drops));
        }
    }

    // Hands the storage the records waiting, and the count of those dropped since a piece last went, which a record
    // dropped doesn't make due
    fn hand_over(&mut self) {
        if self.piece_due.is_some() || self.dropped > 0 {
            self.send();
        }
    }

    // Holds what's for storage when memory doesn't already hold a share
    fn hold(&self, bytes: usize) -> bool {
        if self.waiting.load(Ordering::Relaxed) + bytes > SHARE as usize {
            return false;
        }
        self.waiting.fetch_add(bytes, Ordering::Relaxed);

        true
    }

    fn new(jobs: Sender<Job>, waiting: Arc<AtomicUsize>) -> Self {
        Self {carplay: false, dropped: 0, car_due: None, piece_due: None, buffer: Vec::new(), copies: HashMap::new(),
            links: HashMap::new(), flows: Flows::default(), jobs, waiting}
    }

    fn packet(&mut self, time: u64, link: i32, out: bool, kind: u16, bytes: &[u8]) {
        let packet = packet(link, out, kind, bytes);
        let name = link_name(&mut self.links, link);
        // Something going to the car has the count read a while later, by when Linux has counted it, unless a read
        // is due already
        if name == CAR && out && !self.carplay && self.car_due.is_none() {
            self.car_due = Some(time + CAR_COUNT_AGE);
        }
        if let Some(text) = self.flows.add(time, name, &packet) {
            self.add(time, "packet", &text);
        }
    }

    fn send(&mut self) {
        let mut text = mem::replace(&mut self.buffer, Vec::with_capacity(PIECE));
        // What the buffer grew past its records goes, so the memory that waits is what's counted
        text.shrink_to_fit();
        self.jobs.send(Job::Piece {dropped: self.dropped, text}).unwrap();
        self.dropped = 0;
        self.piece_due = None;
    }
}

struct Start {
    bad: bool,

    number: u32,
    size: u64,
}

struct Storage {
    carplay: bool,
    cut: bool,
    info: bool,
    lit: bool,
    marked: bool,
    taken: bool,
    wiped: bool,

    copied: u64,
    dropped: usize,
    file_size: u64,
    previous_tail: u64,
    tail: u32,
    used: u64,

    // When the light is next set, a round of Ottocast's after it's taken and then each half of its blink, and what's
    // counted of a start moved to `gone`, while the storage hasn't finished deleting it
    blink: Option<u64>,
    gone: Option<u64>,

    file: Option<File>,
    light: Option<File>,

    older: Vec<Start>,

    folder: PathBuf,
    start: PathBuf,

    waiting: Arc<AtomicUsize>,
}

impl Storage {
    // Deletes the start moved to `gone`, and gives whether it's all gone, as it is too when something else deleted it
    // first. What the storage couldn't delete of it still counts, all it was counted at when even what's left can't be
    // read
    fn clear(&mut self) -> bool {
        let gone = self.folder.join(GONE);
        let counted = self.gone.unwrap_or_default();
        match fs::remove_dir_all(&gone) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {}
            _ => {
                self.used -= counted;
                self.gone = None;
                return true;
            }
        }

        if let Ok(left) = fs::read_dir(&gone).and_then(files_size) {
            self.used = self.used - counted + left;
            self.gone = Some(left);
        }

        false
    }

    fn copy(&mut self, name: &str, bytes: &[u8], info: bool) {
        let size = bytes.len() as u64;
        // Left out past its part of the share, or when it doesn't fit. Its record names it all the same
        if self.copied + size > COPIES || !self.fit(size) {
            return;
        }
        let path = self.start.join(name);
        // What a write the storage couldn't finish left goes too
        if fs::write(&path, bytes).is_err() {
            fs::remove_file(path).ok();
            return;
        }

        self.copied += size;
        self.used += size;
        // A dark light starts blinking with the car's whole /info, and one not yet set starts by itself
        if info && self.blink.is_none() && self.taken {
            self.blink = Some(now());
        }
        self.info |= info;
    }

    fn fit(&mut self, bytes: u64) -> bool {
        while self.used + bytes > SHARE && (self.gone.is_some() || !self.older.is_empty()) {
            // A start the storage couldn't finish deleting is deleted first, and while it can't be, no other goes,
            // since none can be moved to its place
            if self.gone.is_none() {
                let start = self.older.remove(0);
                // Moved out of the starts before it's deleted, so a start cut short part way through can't leave it
                // looking like a start without CarPlay. One that's gone already is deleted
                match fs::rename(self.folder.join(start.number.to_string()), self.folder.join(GONE)) {
                    Ok(()) => self.gone = Some(start.size),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        self.used -= start.size;
                        continue;
                    }
                    // Too full even for that, since a rename takes the storage's ordinary space and a delete only its
                    // reserve (fs/jffs2/write.c), so it's deleted where it is. One cut short part way through is then
                    // the oldest start, and goes first next time
                    Err(error) if error.raw_os_error() == Some(libc::ENOSPC) => {
                        let path = self.folder.join(start.number.to_string());
                        if fs::remove_dir_all(&path).is_ok() {
                            self.used -= start.size;
                            continue;
                        }
                        // What the storage couldn't delete still counts, all of it when what's left can't be read
                        let left = fs::read_dir(&path).and_then(files_size).unwrap_or(start.size);
                        self.used = self.used - start.size + left;
                        self.older.insert(0, Start {size: left, ..start});
                        break;
                    }
                    // Tried again with the next write
                    Err(_) => {
                        self.older.insert(0, start);
                        break;
                    }
                }
            }
            if !self.clear() {
                break;
            }
        }

        self.used + bytes <= SHARE
    }

    // The start's mark, an empty file, owed until the storage has room for it. Once it's in, the light is the
    // recorder's, while Ottocast's CarPlay program finds the file that has it leave the light alone
    fn mark(&mut self) {
        if File::create(self.start.join(MARK)).is_err() {
            return;
        }
        self.marked = true;
        // A round of Ottocast's that looked for the file just before it was made still sets the light after it
        if self.light.is_some() && !self.taken && OpenOptions::new().create(true).write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(TAKE_OVER).is_ok() {
            self.blink = Some(now() + ROUND);
            self.taken = true;
        }
    }

    fn new(folder: PathBuf, start: PathBuf, older: Vec<Start>, gone: Option<u64>, light: Option<File>,
        waiting: Arc<AtomicUsize>) -> Self {
        Self {carplay: false, cut: false, info: false, lit: false, marked: false, taken: false, wiped: false, copied: 0,
            dropped: 0, file_size: 0, previous_tail: 0, tail: 0, used: counted(&older, gone), blink: None, gone,
            file: None, light, older, folder, start, waiting}
    }

    fn piece(&mut self, piece: &[u8]) {
        // The recorder's own news first: the start's folder gone, and the records dropped since a piece last fit
        let mut news = String::new();
        if self.wiped {
            news.push_str(&record(now(), "recorder", "wiped"));
        }
        if self.dropped > 0 {
            news.push_str(&record(now(), "recorder", &format!("dropped {}", self.dropped)));
        }

        let most;
        if self.tail == 0 {
            most = HEAD;
        } else {
            most = TAIL;
        }
        // An empty file takes the piece whatever its size, so a write that failed doesn't start a tail that deletes
        // the last one with records in it
        if self.file_size > 0 && self.file_size + u64::from(self.cut) + (news.len() + piece.len()) as u64 > most {
            // A record that a write the storage couldn't take back cut off is ended in its own file, unless the storage
            // can't take even that
            if self.cut && self.fit(1) && self.write(b"\n") == 1 {
                self.file_size += 1;
                self.used += 1;
            }
            // The tail before the one ending now goes, so the newest two are kept
            if self.tail > 1 && fs::remove_file(self.start.join(file_name(self.tail - 1))).is_ok() {
                self.used -= self.previous_tail;
            }
            self.cut = false;
            self.previous_tail = self.file_size;
            self.tail += 1;
            self.file = None;
            self.file_size = 0;
        }
        // Ends the record that a write the storage couldn't take back cut off
        if self.cut {
            news.insert(0, '\n');
        }

        let text;
        if news.is_empty() {
            text = Cow::Borrowed(piece);
        } else {
            text = Cow::Owned([news.as_bytes(), piece].concat());
        }
        if !self.fit(text.len() as u64) {
            self.dropped += lines(piece);
            return;
        }

        let written = self.write(&text);
        self.file_size += written as u64;
        self.used += written as u64;
        if written > 0 {
            self.cut = text[written - 1] != b'\n';
        }
        // The news is in once all of it is, and of the piece's records, those whose line ends. The rest count as
        // dropped
        match written.checked_sub(news.len()) {
            Some(in_piece) => {
                self.dropped = lines(&piece[in_piece..]);
                self.wiped = false;
            }
            None => self.dropped += lines(piece),
        }
        if self.carplay && !self.marked {
            self.mark();
        }
    }

    fn run(mut self, jobs: Receiver<Job>) {
        loop {
            // The next job, or while the light blinks, until the blink's next half is due
            let job;
            match self.blink {
                Some(due) => job = jobs.recv_timeout(Duration::from_micros(due.saturating_sub(now()))),
                None => job = jobs.recv().map_err(RecvTimeoutError::from),
            }

            self.start_over();
            let size;
            match job {
                Ok(Job::Copy {bytes, info, name}) => {
                    self.copy(&name, &bytes, info);
                    size = bytes.capacity();
                }
                Ok(Job::Mark) => {
                    self.carplay = true;
                    self.mark();
                    size = 0;
                }
                Ok(Job::Piece {dropped, text}) => {
                    self.dropped += dropped;
                    self.piece(&text);
                    size = text.len();
                }
                Err(RecvTimeoutError::Timeout) => size = 0,
                // The recorder has ended
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.waiting.fetch_sub(size, Ordering::Relaxed);

            // The light blinks once the car's whole /info is in the start's folder, and is dark until then. Each half
            // is timed from when it began, so a slow write can make it late but never early. This runs after every
            // job too, since a job that's waiting is taken before the wait can end (std's mpmc/list.rs)
            let time = now();
            if self.blink.is_some_and(|due| due <= time) {
                self.lit = self.info && !self.lit;
                self.switch();
                if self.info {
                    self.blink = Some(time + BLINK);
                } else {
                    self.blink = None;
                }
            }
        }
    }

    // Starts over when the start's folder has gone while the recorder ran, as when Ottocast's reset page empties the
    // storage (docs/recorder.md): what was counted of its files goes with them, and the next piece says so. The folder
    // is made again for what comes next, and when the storage has no room, the next job tries again
    fn start_over(&mut self) {
        if self.start.is_dir() {
            return;
        }

        // A folder of starts that's gone too holds none
        self.older = starts(&self.folder).map(|(starts, _)| starts).unwrap_or_default();
        self.gone = gone_size(&self.folder);
        self.used = counted(&self.older, self.gone);
        self.copied = 0;
        self.cut = false;
        self.file = None;
        self.file_size = 0;
        self.info = false;
        self.marked = false;
        self.previous_tail = 0;
        self.tail = 0;
        self.wiped = true;
        fs::create_dir_all(&self.start).ok();
    }

    // Sets the light as `lit` says. A light that won't switch stays as it was
    fn switch(&self) {
        let Some(light) = &self.light else {
            return;
        };
        // 1 lights it and 0 darkens it (docs/recorder.md)
        let state;
        if self.lit {
            state = b"1";
        } else {
            state = b"0";
        }
        light.write_at(state, 0).ok();
    }

    // Writes the text to the start's current file, and gives how much of it stays there: all of it, or after a write
    // that failed, nothing once what got in is taken back, or what got in when even that fails, as on a full jffs2,
    // where cutting a file short takes free space too (fs/jffs2/fs.c)
    fn write(&mut self, text: &[u8]) -> usize {
        if self.file.is_none() {
            self.file = OpenOptions::new().append(true).create(true).open(self.start.join(file_name(self.tail))).ok();
        }
        let Some(mut file) = self.file.take() else {
            return 0;
        };

        let mut written = 0;
        while written < text.len() && let Ok(size @ 1..) = file.write(&text[written..]) {
            written += size;
        }
        if written < text.len() && file.set_len(self.file_size).is_ok() {
            written = 0;
        }
        self.file = Some(file);

        written
    }
}

fn bind<T: Address>(socket: &File, address: &T) -> io::Result<()> {
    // Rust's library has no netlink or packet sockets. Linux reads no more than the address's size of it
    checked(unsafe { libc::bind(socket.as_raw_fd(), (address as *const T).cast(), size_of::<T>() as u32) })?;

    Ok(())
}

// A Linux call's result, or its error when it gives less than 0
fn checked(result: i32) -> io::Result<i32> {
    if result < 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(result)
}

// What the storage holds of these starts and of one it hasn't finished deleting
fn counted(starts: &[Start], gone: Option<u64>) -> u64 {
    starts.iter().map(|start| start.size).sum::<u64>() + gone.unwrap_or_default()
}

// The start's record, and after it, each of its tails
fn file_name(tail: u32) -> String {
    if tail == 0 {
        return String::from("record");
    }

    format!("tail-{tail}")
}

fn files_size(files: ReadDir) -> io::Result<u64> {
    let mut size = 0;
    for file in files {
        size += file?.metadata()?.len();
    }

    Ok(size)
}

// What a start moved to `gone` holds, none when there's no such start, and a whole share when the storage can't read
// it, so the share is never passed
fn gone_size(folder: &Path) -> Option<u64> {
    let gone = folder.join(GONE);
    fs::symlink_metadata(&gone).ok()?;

    Some(fs::read_dir(gone).and_then(files_size).unwrap_or(SHARE))
}

// A piece's records, one a line
fn lines(text: &[u8]) -> usize {
    text.iter().filter(|&&byte| byte == b'\n').count()
}

fn link_name(links: &mut HashMap<i32, String>, index: i32) -> &str {
    links.entry(index).or_insert_with(|| {
        let mut name = [0; libc::IF_NAMESIZE];
        // Rust's library can't name a network link
        let found = unsafe { libc::if_indextoname(index as u32, name.as_mut_ptr()) };
        if found.is_null() {
            return index.to_string();
        }
        // Filled in by if_indextoname, which ends the name with a zero byte. Root can give a link any other byte
        escape(unsafe { CStr::from_ptr(found) }.to_bytes())
    })
}

// A file for the descriptor a Linux call made, which nothing else holds, or the call's error
unsafe fn made(descriptor: i32) -> io::Result<File> {
    let descriptor = checked(descriptor)?;

    Ok(File::from(unsafe { OwnedFd::from_raw_fd(descriptor) }))
}

// Microseconds since Linux started, by its monotonic clock, which Rust's Instant doesn't name
fn now() -> u64 {
    let mut time = libc::timespec {tv_nsec: 0, tv_sec: 0};
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };

    time.tv_sec as u64 * SECOND + time.tv_nsec as u64 / 1_000
}

fn open(path: &str) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)
}

fn ottocast_file(name: &str) -> PathBuf {
    Path::new(OsStr::from_bytes(FILES_FOLDER.to_bytes())).join(name)
}

// A socket for every link's packets with the link's own header taken off, listening, which takes only what lo_filter
// lets through. Packets that come before the recorder reads them wait in it
fn packet_socket() -> io::Result<File> {
    // Takes none until it's bound below, so none comes past the filter
    let packets = socket(libc::AF_PACKET, libc::SOCK_DGRAM, 0)?;
    let mut filter = lo_filter();
    let program = libc::sock_fprog {filter: filter.as_mut_ptr(), len: filter.len() as u16};
    // Rust's library has no packet sockets
    checked(unsafe { libc::setsockopt(packets.as_raw_fd(), libc::SOL_SOCKET, libc::SO_ATTACH_FILTER,
        (&raw const program).cast(), size_of::<libc::sock_fprog>() as u32) })?;
    // Root may set it past Linux's own limit, and Linux doubles what it's given (socket(7))
    let queue = (PACKET_QUEUE / 2) as i32;
    checked(unsafe { libc::setsockopt(packets.as_raw_fd(), libc::SOL_SOCKET, libc::SO_RCVBUFFORCE,
        (&raw const queue).cast(), size_of::<i32>() as u32) })?;
    bind(&packets, &libc::sockaddr_ll {sll_family: libc::AF_PACKET as u16,
        sll_protocol: (libc::ETH_P_ALL as u16).to_be(), ..NO_LINK})?;

    Ok(packets)
}

// One datagram from a socket into the buffer, its size, and who sent it in `from`
fn receive<T: Address>(socket: &File, buffer: &mut [u8], from: &mut T) -> io::Result<usize> {
    let mut from_size = size_of::<T>() as u32;
    // Rust's library has no netlink or packet sockets. Linux writes no more than from_size bytes of the address
    let size = unsafe { libc::recvfrom(socket.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), 0,
        (from as *mut T).cast(), &mut from_size) };

    usize::try_from(size).map_err(|_| io::Error::last_os_error())
}

fn socket(domain: i32, kind: i32, protocol: i32) -> io::Result<File> {
    // Rust's library has no netlink or packet sockets
    unsafe { made(libc::socket(domain, kind | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, protocol)) }
}

// The starts in the folder, oldest first, and the highest number any name in it has, a file's too, so the next start's
// name is free. A start is a folder named by its number in plain decimal, and it was bad when CarPlay never came up in
// it. One the storage can't read counts as a whole share, so the share is never passed, and as bad
fn starts(folder: &Path) -> io::Result<(Vec<Start>, u32)> {
    let mut highest = 0;
    let mut starts = Vec::new();
    for entry in fs::read_dir(folder)? {
        let name = entry?.file_name();
        let Some(text) = name.to_str() else {
            continue;
        };
        // A number in plain decimal, as 7 and not 07 or +7
        let Ok(number) = text.parse::<u32>() else {
            continue;
        };
        if number.to_string() != text {
            continue;
        }
        highest = highest.max(number);

        let path = folder.join(text);
        let size;
        match fs::read_dir(&path).and_then(files_size) {
            Ok(files) => size = files,
            // Anything else under a number is passed over
            Err(error) if error.kind() == io::ErrorKind::NotADirectory => continue,
            Err(_) => size = SHARE,
        }
        starts.push(Start {bad: !path.join(MARK).exists(), number, size});
    }
    starts.sort_by_key(|start| start.number);

    Ok((starts, highest))
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("Usage: recorder FOLDER")?);

    // One recorder at a time: it holds the lock until it ends
    // Opened without waiting, so nothing in its place can hold the recorder up
    let mut lock = OpenOptions::new().create(true).write(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(LOCK)?;
    lock.try_lock()?;
    lock.set_len(0)?;
    writeln!(lock, "{}", process::id())?;

    // SIGTERM, as from the PC's script or the dongle's shutdown, ends the recorder once what it holds is written. It's
    // blocked before another thread starts, so in all of them, and read with the other sources. Rust's library has no
    // signal sets, and an empty one is filled in by sigemptyset
    let ending = unsafe {
        let mut signals = mem::zeroed();
        libc::sigemptyset(&mut signals);
        libc::sigaddset(&mut signals, libc::SIGTERM);
        libc::sigprocmask(libc::SIG_BLOCK, &signals, ptr::null_mut());
        made(libc::signalfd(-1, &signals, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK))
    }?;

    let mut kmsg = open("/dev/kmsg")?;
    let mut log = open("/dev/log_main")?;

    let events = socket(libc::AF_NETLINK, libc::SOCK_DGRAM, libc::NETLINK_KOBJECT_UEVENT)?;
    // All zeros apart from what's set below is what netlink(7) asks for
    let mut address: libc::sockaddr_nl = unsafe { mem::zeroed() };
    address.nl_family = libc::AF_NETLINK as u16;
    address.nl_groups = KERNEL_EVENTS;
    bind(&events, &address)?;

    // Rust's library has no inotify
    let mut files = unsafe { made(libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK)) }?;
    // Rust's library can't watch a folder
    checked(unsafe { libc::inotify_add_watch(files.as_raw_fd(), FILES_FOLDER.as_ptr(),
        libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO) })?;

    // From every link, so the car's link counts from the moment it appears
    let packets = packet_socket()?;

    // With every source open, the start's folder
    fs::create_dir_all(&folder)?;
    let (starts, highest) = starts(&folder)?;
    if starts.len() >= 2 && starts[starts.len() - 2..].iter().all(|start| start.bad) {
        return Ok(());
    }
    // Made now, so a start cut short counts as bad too
    let start = folder.join(highest.checked_add(1).ok_or("No number is left for the next start")?.to_string());
    fs::create_dir(&start)?;

    let waiting = Arc::new(AtomicUsize::new(0));
    let (jobs, received) = mpsc::channel();
    let mut recorder = Recorder::new(jobs, waiting.clone());
    recorder.add(now(), "recorder", "start");
    let light = OpenOptions::new().write(true).open(LIGHT);
    if let Err(error) = &light {
        recorder.add(now(), "recorder", &format!("no light: {error}"));
    }
    // A start that was part way through being deleted goes first. What the storage can't delete of it still counts
    let gone = gone_size(&folder);
    let mut storage = Storage::new(folder, start, starts, gone, light.ok(), waiting);
    if storage.gone.is_some() {
        storage.clear();
    }
    let writer = thread::spawn(move || storage.run(received));
    // Rust's library sets no priority. Set once the storage's thread has started, so it's this thread's alone: Linux
    // gives each thread its own (setpriority(2))
    checked(unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, NICE) })?;

    for name in FILES {
        recorder.copy(name);
    }

    let mut buffer = vec![0; LARGEST_READ];
    let mut polled = [&kmsg, &log, &events, &files, &packets, &ending]
        .map(|source| libc::pollfd {events: libc::POLLIN, fd: source.as_raw_fd(), revents: 0});
    loop {
        let deadlines = [recorder.car_due, recorder.piece_due, recorder.flows.next_due()];
        let timeout;
        match deadlines.into_iter().flatten().min() {
            Some(deadline) => timeout = deadline.saturating_sub(now()).div_ceil(1_000) as i32,
            None => timeout = -1,
        }
        // Waits for any source, or until the next thing that's due. Rust's library has no poll
        unsafe { libc::poll(polled.as_mut_ptr(), polled.len() as libc::nfds_t, timeout) };
        let [kernel_ready, log_ready, events_ready, files_ready, packets_ready, ending_ready] =
            polled.map(|source| source.revents != 0);

        // Then one read from each source that has something, so a busy one holds up neither the others nor what's due

        // One line of the kernel's log a read. Falling behind loses the oldest lines, which the gap in the lines'
        // numbers shows, and that read gives an error
        if kernel_ready && let Ok(read) = kmsg.read(&mut buffer) {
            let line = &buffer[..read];
            recorder.add(now(), "kernel", &escape(line.strip_suffix(b"\n").unwrap_or(line)));
        }

        // One whole entry a read (logger.c)
        if log_ready && let Ok(read) = log.read(&mut buffer)
            && let Some(text) = log_entry(&buffer[..read]) {
            recorder.add(now(), "log", &text);
        }

        // One kernel event a read, from the kernel alone, which sends as process 0 (netlink(7))
        if events_ready {
            // All zeros is an address, which recvfrom fills in
            let mut sender: libc::sockaddr_nl = unsafe { mem::zeroed() };
            match receive(&events, &mut buffer, &mut sender) {
                Ok(read) if sender.nl_pid == 0 => {
                    recorder.add(now(), "event", &event(&buffer[..read]));
                }
                // Linux's queue of them for the recorder overflowed, so some were lost
                Err(error) if error.raw_os_error() == Some(libc::ENOBUFS) => {
                    recorder.add(now(), "recorder", "lost events");
                }
                _ => {}
            }
        }

        if files_ready && let Ok(read) = files.read(&mut buffer) {
            let (names, overflowed) = file_events(&buffer[..read]);
            // The events lost may have been for any of them
            if overflowed {
                for file in FILES {
                    recorder.copy(file);
                }
            } else {
                for name in names {
                    if let Some(&file) = FILES.iter().find(|file| file.as_bytes() == name) {
                        recorder.copy(file);
                    }
                }
            }
        }

        if packets_ready {
            let mut from = NO_LINK;
            // What lo_filter left of the packet, which is all of it apart from most of lo's
            if let Ok(read) = receive(&packets, &mut buffer, &mut from) {
                recorder.packet(now(), from.sll_ifindex, from.sll_pkttype == libc::PACKET_OUTGOING,
                    u16::from_be(from.sll_protocol), &buffer[..read]);
            }
        }

        if ending_ready {
            // Every minute's flows so far, the kernel's count and what waits, all written before the recorder ends
            recorder.count(u64::MAX, &packets);
            recorder.hand_over();
            // The storage's thread ends once it has done every job
            drop(recorder);
            writer.join().ok();
            return Ok(());
        }

        let time = now();
        if recorder.car_due.is_some_and(|due| due <= time) {
            recorder.check_car(time);
        }
        if recorder.piece_due.is_some_and(|due| due <= time) {
            recorder.send();
        }
        if recorder.flows.next_due().is_some_and(|due| due <= time) {
            recorder.count(time, &packets);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream, UdpSocket};
    use std::os::unix::fs::symlink;

    use super::*;

    // A storage with no start before its first, in a folder for the test among the system's temporary files
    fn storage(name: &str) -> Storage {
        let folder = env::temp_dir().join(name);
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(folder.join("1")).unwrap();

        Storage::new(folder.clone(), folder.join("1"), Vec::new(), None, None, Arc::default())
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn a_copy_the_storage_takes_none_of_is_left_out_and_isnt_the_info() {
        let mut storage = storage("recorder-test-full-copy");
        // Its file takes nothing, as a full jffs2
        symlink("/dev/full", storage.start.join("lyHidDes.bin.1")).unwrap();

        storage.copy("lyHidDes.bin.1", &[1, 0, 0, 0, 0], true);

        let left = storage.start.join("lyHidDes.bin.1").exists();
        fs::remove_dir_all(&storage.folder).unwrap();

        assert!(!left);
        assert!(!storage.info);
    }

    #[test]
    fn a_count_of_dropped_records_is_handed_over_though_no_record_waits() {
        // Memory holds a share already, so the record is dropped
        let (jobs, pieces) = mpsc::channel();
        let mut recorder = Recorder::new(jobs, Arc::new(AtomicUsize::new(SHARE as usize)));
        recorder.add(0, "log", "x");

        recorder.hand_over();

        let Ok(Job::Piece {dropped, text}) = pieces.try_recv() else {
            panic!("Nothing was handed over");
        };
        assert_eq!((dropped, text.len()), (1, 0));
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn a_gone_and_a_start_the_storage_cant_read_each_count_as_a_whole_share() {
        let folder = env::temp_dir().join("recorder-test-unreadable");
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        // Reading each gives an error other than its not being a folder, as a flash error would
        for name in ["1", GONE] {
            symlink(name, folder.join(name)).unwrap();
        }

        let (starts, highest) = starts(&folder).unwrap();
        let gone = gone_size(&folder);
        fs::remove_dir_all(&folder).unwrap();

        let starts: Vec<_> = starts.iter().map(|start| (start.bad, start.number, start.size)).collect();
        assert_eq!((starts, highest, gone), (vec![(true, 1, SHARE)], 1, Some(SHARE)));
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn a_light_that_wont_switch_is_left_as_it_was() {
        let mut storage = storage("recorder-test-light");
        // Every write to it fails, as to a full device
        storage.light = Some(OpenOptions::new().write(true).open("/dev/full").unwrap());
        storage.lit = true;

        // The recorder carries on
        storage.switch();

        fs::remove_dir_all(&storage.folder).unwrap();
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn a_piece_the_storage_takes_none_of_is_counted_as_dropped() {
        let mut storage = storage("recorder-test-none");
        // Takes nothing and can't be cut short, as a full jffs2
        storage.file = Some(OpenOptions::new().append(true).open("/dev/full").unwrap());

        storage.piece(b"1.000000 log lost\n");
        storage.file = None;
        storage.piece(b"2.000000 log next\n");

        let record = fs::read_to_string(storage.start.join("record")).unwrap();
        fs::remove_dir_all(&storage.folder).unwrap();

        assert_eq!(record.lines().count(), 2);
        assert!(record.ends_with(" recorder dropped 1\n2.000000 log next\n"));
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn a_record_cut_off_is_ended_before_the_next_file_starts() {
        let mut storage = storage("recorder-test-cut");
        // The storage cut the record's last line off, with too little room left for the next piece
        fs::write(storage.start.join("record"), "1.000000 log cut").unwrap();
        storage.cut = true;
        storage.file_size = HEAD - 10;

        storage.piece(b"2.000000 log next\n");

        let files = ["record", "tail-1"].map(|name| fs::read_to_string(storage.start.join(name)).unwrap());
        fs::remove_dir_all(&storage.folder).unwrap();

        assert_eq!(files, ["1.000000 log cut\n", "2.000000 log next\n"]);
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn a_start_something_else_deleted_while_it_was_going_counts_as_gone() {
        let mut storage = storage("recorder-test-gone-already");
        // Counted, with no `gone` left in the storage, as after Ottocast's reset page emptied it
        storage.gone = Some(1000);
        storage.used = 1000;

        let cleared = storage.clear();
        fs::remove_dir_all(&storage.folder).unwrap();

        assert!(cleared);
        assert_eq!((storage.gone, storage.used), (None, 0));
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn a_tail_a_failed_write_left_empty_takes_the_next_piece_and_the_last_tail_stays() {
        let mut storage = storage("recorder-test-empty-tail");
        // tail-2 holds records, and the write that started tail-3 failed
        fs::write(storage.start.join("tail-2"), "1.000000 log kept\n").unwrap();
        storage.previous_tail = 18;
        storage.tail = 3;
        storage.used = 18;

        // A piece bigger than a tail
        storage.piece(format!("2.000000 log {}\n", "x".repeat(TAIL as usize)).as_bytes());

        let files = ["tail-2", "tail-3"].map(|name| storage.start.join(name).exists());
        fs::remove_dir_all(&storage.folder).unwrap();

        assert_eq!(files, [true, true]);
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn copies_past_a_quarter_of_the_share_are_left_out() {
        let mut storage = storage("recorder-test-copies");

        // A quarter of the share, then a byte more: the car's whole /info, which counts only once it's in
        // (docs/recorder.md)
        storage.copy("first", &[0; 256 << 10], false);
        storage.copy("second", &[0], true);

        let copied = ["first", "second"].map(|name| storage.start.join(name).exists());
        fs::remove_dir_all(&storage.folder).unwrap();

        assert_eq!(copied, [true, false]);
        assert!(!storage.info);
    }

    // Miri can't reach files
    #[cfg_attr(miri, ignore)]
    #[test]
    fn copies_past_a_share_waiting_are_named_and_left_out() {
        // Memory holds all but a little of a share already
        let (jobs, received) = mpsc::channel();
        let mut recorder = Recorder::new(jobs, Arc::new(AtomicUsize::new(SHARE as usize - 100)));
        fs::write(ottocast_file("recorder-test-copy"), [0; 1000]).unwrap();

        recorder.copy("recorder-test-copy");
        fs::remove_file(ottocast_file("recorder-test-copy")).unwrap();

        let record = String::from_utf8_lossy(&recorder.buffer).into_owned();
        assert_eq!(received.try_iter().count(), 0);
        assert!(record.ends_with(" file recorder-test-copy 1000 recorder-test-copy.1\n"));
    }

    // Miri can't reach sockets, and a packet socket takes root
    #[cfg_attr(miri, ignore)]
    #[test]
    fn lo_is_read_once_and_only_as_far_as_its_headers_unless_its_content_is_kept() {
        let packets = packet_socket().unwrap();
        let senders = ["127.0.0.1:0", "[::1]:0"].map(|address| UdpSocket::bind(address).unwrap());

        // To a port whose content isn't kept, then to one whose is (docs/recorder.md), a kilobyte each
        for sender in &senders {
            for port in [38190, 38185] {
                sender.send_to(&[0; 1000], (sender.local_addr().unwrap().ip(), port)).unwrap();
            }
        }
        // What came on lo from the senders, IPv4's ports after its 20-byte header and IPv6's after its 40 (RFC 791,
        // 8200, 768), as the way it went and the size read. Until four have come, none has for half a second, or 5 s
        // have passed (chosen: they come within milliseconds), so other traffic on lo can't hold it up
        let ports = senders.each_ref().map(|sender| sender.local_addr().unwrap().port());
        let mut buffer = vec![0; LARGEST_READ];
        let mut polled = [libc::pollfd {events: libc::POLLIN, fd: packets.as_raw_fd(), revents: 0}];
        let mut seen = Vec::new();
        let deadline = now() + 5 * SECOND;
        while seen.len() < 4 && now() < deadline && unsafe { libc::poll(polled.as_mut_ptr(), 1, 500) } > 0 {
            let mut from = NO_LINK;
            let size = receive(&packets, &mut buffer, &mut from).unwrap();
            let source = [(libc::ETH_P_IP, 20, ports[0]), (libc::ETH_P_IPV6, 40, ports[1])].into_iter()
                .find(|&(kind, header, port)| u16::from_be(from.sll_protocol) == kind as u16
                    && u16::from_be_bytes([buffer[header], buffer[header + 1]]) == port);
            if from.sll_ifindex == 1 && source.is_some() {
                seen.push((from.sll_pkttype == libc::PACKET_OUTGOING, size));
            }
        }

        assert_eq!(seen, [(false, 120), (false, 1028), (false, 120), (false, 1048)]);
    }

    // Miri can't reach sockets, and a packet socket takes root
    #[cfg_attr(miri, ignore)]
    #[test]
    fn packets_wait_behind_a_share_of_what_los_packets_took_in_memory() {
        let packets = packet_socket().unwrap();

        // Half a share over TCP on lo, to a port whose content isn't kept, in segments of up to 64 KiB that Linux
        // counts in full though only their headers wait, past its usual limit for a socket (212,992 bytes on the PC,
        // net.core.rmem_default), then a packet whose content is kept. None is read before the last is sent
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = listener.local_addr().unwrap();
        let reader = thread::spawn(move || io::copy(&mut listener.accept().unwrap().0, &mut io::sink()).unwrap());
        TcpStream::connect(to).unwrap().write_all(&vec![0; (SHARE / 2) as usize]).unwrap();
        reader.join().unwrap();
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        sender.send_to(&[1; 100], ("127.0.0.1", 38185)).unwrap();

        // The TCP content that came to the listener, by each segment's IPv4 and TCP headers (RFC 791, 9293), and how
        // many kept packets came. Until none has come for half a second or 5 s have passed, as above
        let port = sender.local_addr().unwrap().port();
        let mut buffer = vec![0; LARGEST_READ];
        let mut polled = [libc::pollfd {events: libc::POLLIN, fd: packets.as_raw_fd(), revents: 0}];
        let mut content = 0;
        let mut kept = 0;
        let deadline = now() + 5 * SECOND;
        while now() < deadline && unsafe { libc::poll(polled.as_mut_ptr(), 1, 500) } > 0 {
            let mut from = NO_LINK;
            let size = receive(&packets, &mut buffer, &mut from).unwrap();
            if from.sll_ifindex != 1 || u16::from_be(from.sll_protocol) != libc::ETH_P_IP as u16 || size < 40 {
                continue;
            }
            let ports = [u16::from_be_bytes([buffer[20], buffer[21]]), u16::from_be_bytes([buffer[22], buffer[23]])];
            if buffer[9] == libc::IPPROTO_TCP as u8 && ports[1] == to.port() {
                let headers = 20 + usize::from(buffer[32] >> 4) * 4;
                content += usize::from(u16::from_be_bytes([buffer[2], buffer[3]])) - headers;
            }
            if buffer[9] == libc::IPPROTO_UDP as u8 && ports == [port, 38185] {
                kept += 1;
            }
        }

        assert_eq!((content, kept), ((SHARE / 2) as usize, 1));
    }

    #[test]
    fn records_past_a_share_waiting_are_dropped_and_counted() {
        // Nothing takes the pieces, as when storage is slower than what comes in
        let (jobs, pieces) = mpsc::channel();
        let mut recorder = Recorder::new(jobs, Arc::default());

        // Each record is 1,014 bytes with its time and source, so a share holds 1,034 of them
        for _ in 0..1100 {
            recorder.add(0, "log", &"x".repeat(1000));
        }
        recorder.send();

        let mut counts = (0, 0);
        for piece in pieces.try_iter() {
            if let Job::Piece {dropped, text} = piece {
                counts = (counts.0 + lines(&text), counts.1 + dropped);
            }
        }

        assert_eq!(counts, (1034, 66));
    }
}
