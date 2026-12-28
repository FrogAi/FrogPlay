//! The first program that Linux starts, which lies inside Linux's own file. It counts this start, opens the files of
//! its copy of our software and starts `carplay`. From then on it keeps the log of starts, says when the start was a
//! good one, and starts `carplay` again when that ends. It never feeds the watchdog.

// `carplay` uses the rest of both
#[allow(dead_code)]
mod clock_chip;
#[allow(dead_code)]
mod copies;
mod flash;
mod log;
mod set_up;
mod states;

use std::ffi::{CString, c_int, c_ulong};
use std::fs::{self, File};
use std::io::{self, Read};
use std::mem;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitStatus};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use clock_chip::{COUNTED, ClockChip, PLACE, PLANNED, RECOVERY, START};
use copies::Copies;
use flash::Part;
use log::Log;

// The clock chip's words that nothing else here needs: what START was before this start, and how far the 24 MHz counter
// was as the loader began
const FOUND: u64 = 1;
const TICKS: u64 = 3;

// The lower half of START, beside PLANNED
const FIRST_TRY: u32 = 1;
const GOOD: u32 = 3;

// Until the start has to be good. That takes 2 seconds on the dongle, so with a lot of room (chosen)
const LIMIT: Duration = Duration::from_secs(20);
// How long a good start waits for CarPlay before it counts as good without it (chosen)
const NOBODY: Duration = Duration::from_secs(60);
// How long a line waits at most while CarPlay runs (chosen). Then the car may take the power at any time
const UNSAVED: Duration = Duration::from_secs(5);
// How many lines of a crash are worth keeping (chosen)
const CRASH: usize = 40;
// As much as waits for the log at most, about 200 lines (chosen). Something that goes on and on would fill the memory,
// and the newest lines have why a session ended
const WAITS: usize = 16 << 10;

// How many characters a hardware address has
const ADDRESS: usize = 17;
const KILL: c_int = 9;
const READ_ONLY: c_ulong = 1;

// Both are from include/linux/kern_levels.h and include/uapi/linux/kmsg.h: Linux's own errors, and all of a program's
const ERROR: u32 = 3;
const PROGRAM: u32 = 8;

unsafe extern "C" {
    fn kill(process: c_int, signal: c_int) -> c_int;
}

enum News {
    Ended(ExitStatus),
    /// With when that was, in milliseconds since Linux started
    Said(u64, String),
}

/// Changes the newest record, which an update may have written since
fn change(start: u32, how: fn(&mut Copies<Part>) -> io::Result<()>) -> io::Result<()> {
    how(&mut Copies::open(Part::open("records"), start)?)
}

/// How the last start ended, by what the loader found
fn ending(found: u32) -> String {
    match found & 0xffff {
        0 => "the power went".into(),
        PLANNED => "the dongle restarted itself".into(),
        how => {
            // What Linux still wrote is all there is to see of it
            set_up::mount_at(c"/sys/fs/pstore", c"pstore");
            let log = fs::read("/sys/fs/pstore/console-ramoops-0").unwrap_or_default();
            let log = String::from_utf8_lossy(&log);
            let lines: Vec<_> = log.lines().collect();
            let end = without_addresses(&lines[lines.len().saturating_sub(CRASH)..].join("\n"));
            format!("a crash, with {how} in START. The last words:\n{end}")
        }
    }
}

fn keep(waiting: &mut String, lines: &str) {
    waiting.push_str(lines);
    while waiting.len() > WAITS {
        waiting.drain(..=waiting.find('\n').unwrap());
    }
}

/// Does something with the log of starts, unless that has failed before
fn keep_log(log: &mut Option<Log<Part>>, what: impl FnOnce(&mut Log<Part>) -> io::Result<()>) {
    if let Some(kept) = log && let Err(error) = what(kept) {
        // Said a second time, this would come back here forever
        *log = None;
        println!("the log of starts ends: {error}");
    }
}

/// While it's on, something would be lost without power
fn light(on: bool) {
    for light in fs::read_dir("/sys/class/leds").unwrap() {
        fs::write(light.unwrap().path().join("brightness"), u8::from(on).to_string()).unwrap();
    }
}

fn listen(tell: Sender<News>) {
    let mut log = File::open("/dev/kmsg").unwrap();
    // The longest that one can be
    let mut record = [0; 8 << 10];
    loop {
        // It's an error when Linux had to drop some that weren't read yet, and it goes on behind them
        if let Ok(size) = log.read(&mut record)
            && let Some((time, text)) = said(&String::from_utf8_lossy(&record[..size])) {
            tell.send(News::Said(time, text)).unwrap();
        }
    }
}

/// How busy the processor was until now, what memory is left, and how hot the processor is, in 0.001 °C, once its
/// sensor says so
fn load() -> String {
    let [processor, memory] = ["/proc/stat", "/proc/meminfo"].map(|file| fs::read_to_string(file).unwrap());
    let left = memory.lines().find(|line| line.starts_with("MemAvailable")).unwrap();
    let heat = fs::read_to_string("/sys/class/thermal/thermal_zone0/temp").unwrap_or_default();
    format!("{}, {left}, heat: {}", processor.lines().next().unwrap(), heat.trim())
}

/// CarPlay goes on without the record
fn noted(result: io::Result<()>) {
    if let Err(error) = result {
        println!("the record of both copies didn't change: {error}");
    }
}

fn run_carplay(tell: Sender<News>, version: u32) {
    let mut carplay = Command::new("/files/carplay").arg("settings").env("VERSION", version.to_string())
        .process_group(0).spawn().unwrap();
    thread::spawn(move || {
        let status = carplay.wait().unwrap();
        // The hotspot's program is still there. It has nothing left to kill when that one ended first
        unsafe { kill(-(carplay.id() as c_int), KILL) };
        tell.send(News::Ended(status)).unwrap();
    });
}

/// A line of Linux's log, as /dev/kmsg has it: `<level>,<number>,<microseconds>,<more>;<text>`, and nothing for one
/// that isn't for the log of starts
fn said(record: &str) -> Option<(u64, String)> {
    let (head, text) = record.split_once(';')?;
    let mut head = head.split(',');
    let level: u32 = head.next()?.parse().ok()?;
    let time: u64 = head.nth(1)?.parse().ok()?;
    if level < PROGRAM && level & 7 > ERROR {
        return None;
    }

    // Behind the first line Linux says which device it's about
    Some((time / 1000, without_addresses(text.lines().next()?)))
}

/// Nobody can tell from the log of starts who was there
fn without_addresses(text: &str) -> String {
    let mut text = text.to_string();
    // Such as 02:00:00:00:00:01
    while let Some(place) = text.as_bytes().windows(ADDRESS).position(|part| {
        part.iter().enumerate().all(|(place, byte)| match place % 3 {
            2 => *byte == b':',
            _ => byte.is_ascii_hexdigit(),
        })
    }) {
        text.replace_range(place..place + ADDRESS, "<address>");
    }

    text
}

fn write_down(log: &mut Option<Log<Part>>, waiting: &mut String) {
    let lines = mem::take(waiting);
    keep_log(log, |log| log.add(&lines));
}

fn main() {
    set_up::set_up();

    let chip = ClockChip::open();
    let start = chip.get(START);
    let found = chip.get(FOUND);
    let mut copies = Copies::open(Part::open("records"), start).unwrap();
    let failed = copies.failed();
    let hung = found & !PLACE == FIRST_TRY && found & PLACE != start & PLACE;
    noted(copies.count(hung && found != chip.get(COUNTED)));
    let version = copies.version();
    let [_, files] = copies.parts();
    drop(copies);
    chip.set(COUNTED, start);

    let device = CString::new(format!("/dev/mtdblock{}", flash::number(files))).unwrap();
    set_up::mount_from(&device, c"/files", c"squashfs", READ_ONLY);

    let (tell, told) = mpsc::channel();
    run_carplay(tell.clone(), version);

    let mut log = Log::open(Part::open("log")).inspect_err(|error| println!("there's no log of starts: {error}")).ok();
    let number = log.as_ref().map_or(0, |log| log.start);
    let mut waiting = format!(
        "{number} 0 version {version} from {files}, after {failed} failed starts in a row. The loader began at {} ms. \
         Before it, {}\n", chip.get(TICKS) / 24_000, ending(found));
    let listener = tell.clone();
    thread::spawn(move || listen(listener));

    // CarPlay runs, and what's written waits a bit, so that many lines go together
    let mut busy = false;
    // `carplay` has ended since the last time that CarPlay ran
    let mut ended = false;
    let mut lit = false;
    let mut ready = false;
    let mut until = Some(Instant::now() + LIMIT);
    loop {
        let news = match told.try_recv() {
            Err(TryRecvError::Empty) => {
                if !busy {
                    write_down(&mut log, &mut waiting);
                }
                if lit == waiting.is_empty() {
                    lit = !lit;
                    light(lit);
                }
                match until {
                    None => told.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(until) => told.recv_timeout(until.saturating_duration_since(Instant::now())),
                }
            }
            news => news.map_err(|_| RecvTimeoutError::Disconnected),
        };

        match news {
            Err(_) if busy => {
                write_down(&mut log, &mut waiting);
                until = None;
            }
            Err(_) if ready => {
                noted(change(start, Copies::ready));
                until = None;
            }
            Err(_) => clock_chip::restart(),
            Ok(News::Ended(status)) => {
                println!("carplay ended with {status}");
                if ended || chip.get(START) & !PLACE == PLANNED {
                    write_down(&mut log, &mut waiting);
                    clock_chip::restart();
                }
                busy = false;
                ended = true;
                ready = false;
                run_carplay(tell.clone(), version);
                until = Some(Instant::now() + LIMIT);
            }
            Ok(News::Said(time, text)) => {
                if log.is_some() {
                    keep(&mut waiting, &format!("{number} {time} {text}\n"));
                }
                if busy {
                    until.get_or_insert_with(|| Instant::now() + UNSAVED);
                }
                if text == states::READY {
                    // It's something else once this start was good, or when the PC has just asked for USB recovery
                    if chip.get(START) == start {
                        chip.set(START, start & PLACE | GOOD);
                        chip.set(COUNTED, 0);
                        // Last, so a cut in between leaves the way into recovery
                        chip.set(RECOVERY, 0);
                    }
                    keep_log(&mut log, Log::make_room);
                    ready = true;
                    until = Some(Instant::now() + NOBODY);
                    waiting += &format!("{number} {time} {}\n", load());
                // The car can take its screen back and give it again, many times in one session
                } else if text == states::RUNS && !busy {
                    noted(change(start, Copies::ran));
                    // The car may take the power without a session's end, and this is when the first picture came
                    waiting += &format!("{number} {time} {}\n", load());
                    write_down(&mut log, &mut waiting);
                    busy = true;
                    ended = false;
                    until = None;
                } else if text.starts_with(states::TIMINGS) {
                    waiting += &format!("{number} {time} {}\n", load());
                } else if text.starts_with(states::TURN_ENDS) {
                    busy = false;
                    waiting += &format!("{number} {time} {}\n", load());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_for_the_log_of_starts() {
        assert_eq!(said("12,339,5140900,-;calling the iPhone\n"), Some((5140, "calling the iPhone".into())));
        assert_eq!(said("6,340,5140900,-;usb 1-1: new device\n SUBSYSTEM=usb\n"), None);
        assert_eq!(said("3,341,5140900,-;rtw88: no answer\n SUBSYSTEM=mmc\n"), Some((5140, "rtw88: no answer".into())));
        assert_eq!(said("12,342,7000,-;wlan0: STA 02:00:00:00:00:01 IEEE 802.11: associated\n"),
            Some((7, "wlan0: STA <address> IEEE 802.11: associated".into())));
    }

    #[test]
    fn newest_lines_stay() {
        let mut waiting = "the first\n".into();
        (0..WAITS / 10).for_each(|_| keep(&mut waiting, "123456789\n"));
        keep(&mut waiting, "the end\n");

        assert!(waiting.starts_with("123456789\n") && waiting.ends_with("the end\n"));
        assert!(waiting.len() <= WAITS);
    }

    #[test]
    fn no_address_stays_wherever_it_stands() {
        assert_eq!(without_addresses("left 02:00:00:00:00:01\n[ 2.0] (0A:0b:00:00:00:02), at 10:41:07 é"),
            "left <address>\n[ 2.0] (<address>), at 10:41:07 é");
    }

    #[test]
    fn nothing_waits_for_a_log_that_failed() {
        let mut waiting = "a line\n".into();
        write_down(&mut None, &mut waiting);

        assert_eq!(waiting, "");
    }

    #[test]
    fn the_power_leaves_nothing_in_start() {
        assert_eq!(ending(0), "the power went");
    }
}
