//! The first program of a start from memory, in the emulator or on the dongle. Prints which driver took each of the
//! chip's blocks, and how much memory and flash Linux found. Then it takes over what `linux/start.S` left running.
//! Given `hang`, it stops there, and given `memory-test` and a number of seconds, it tests the memory first. Both leave
//! the recovery mark set, so the watchdog restarts the dongle into USB recovery, where Linux's log can be read. What it
//! prints goes into that log.

mod mount;

use std::env;
use std::ffi::c_int;
use std::fs::{self, File, OpenOptions};
use std::hint;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::thread;
use std::time::{Duration, Instant};

// Most of the 60,320 KB Linux has on the dongle (MemTotal, read there on 2026-12-20), with room for Linux itself and
// this program (chosen)
const MEMORY_TEST_SIZE: usize = 48 << 20;

unsafe extern "C" {
    fn dup2(old: c_int, new: c_int) -> c_int;
}

fn clear_recovery_mark() {
    let registers = fs::read_dir("/sys/class/rtc/rtc0/device")
        .unwrap()
        .map(|entry| entry.unwrap().path().join("nvmem"))
        .find(|path| path.exists())
        .unwrap();

    OpenOptions::new().write(true).open(registers).unwrap().write_all_at(&[0; 4], 8).unwrap();
}

fn count_errors(memory: &[u64], seed: u64) -> u64 {
    let mut errors = 0;
    let mut value = seed;
    for word in memory {
        value = next(value);
        if *word != value {
            errors += 1;
        }
    }

    errors
}

fn feed(watchdog: &mut File) {
    watchdog.write_all(&[0]).unwrap();
}

fn fill(memory: &mut [u64], seed: u64) {
    let mut value = seed;
    for word in memory {
        value = next(value);
        *word = value;
    }
}

fn hang() -> ! {
    loop {
        thread::park();
    }
}

fn keep_running() -> ! {
    clear_recovery_mark();

    let mut watchdog = open_watchdog();
    loop {
        feed(&mut watchdog);
        thread::sleep(Duration::from_secs(1));
    }
}

// Marsaglia's xorshift64, "Xorshift RNGs", 2003, so each word of a round gets its own value
fn next(value: u64) -> u64 {
    let value = value ^ value << 13;
    let value = value ^ value >> 7;

    value ^ value << 17
}

fn open_watchdog() -> File {
    OpenOptions::new().write(true).open("/dev/watchdog").unwrap()
}

fn print_drivers() {
    for bus in ["platform", "spi"] {
        for device in fs::read_dir(format!("/sys/bus/{bus}/devices")).unwrap() {
            let device = device.unwrap();

            if let Ok(driver) = fs::read_link(device.path().join("driver")) {
                println!("bound {} {}", device.file_name().display(), driver.file_name().unwrap().display());
            }
        }
    }
}

fn print_sizes() {
    println!("{}", fs::read_to_string("/proc/meminfo").unwrap().lines().next().unwrap());

    for line in fs::read_to_string("/proc/mtd").unwrap().lines() {
        println!("{line}");
    }
}

fn print_to_log() {
    // Every line, and not only the first ten in five seconds. Linux takes the word only with its line's end
    fs::write("/proc/sys/kernel/printk_devkmsg", "on\n").unwrap();

    let log = OpenOptions::new().write(true).open("/dev/kmsg").unwrap();
    for output in [1, 2] {
        // SAFETY: both are open files of this program
        assert_eq!(unsafe { dup2(log.as_raw_fd(), output) }, output);
    }
}

fn test_memory(seconds: u64) -> ! {
    let end = Instant::now() + Duration::from_secs(seconds);

    let mut memory = vec![0; MEMORY_TEST_SIZE / 8];

    let mut watchdog = open_watchdog();

    let mut errors = 0;
    let mut rounds = 0;
    while Instant::now() < end {
        rounds += 1;
        fill(&mut memory, rounds);

        // So the compiler can't take the values from what it just wrote
        hint::black_box(&mut memory);
        feed(&mut watchdog);

        errors += count_errors(&memory, rounds);
        feed(&mut watchdog);
    }

    println!("memory test: {rounds} rounds over {} MB, {errors} errors", MEMORY_TEST_SIZE >> 20);

    // The watchdog stays open and unfed, so it restarts the dongle
    hang()
}

fn main() {
    mount::mount_at(c"/dev", c"devtmpfs");
    mount::mount_at(c"/proc", c"proc");
    mount::mount_at(c"/sys", c"sysfs");

    print_to_log();
    print_drivers();
    print_sizes();

    match env::args().nth(1).as_deref() {
        None => keep_running(),
        Some("memory-test") => test_memory(env::args().nth(2).unwrap().parse().unwrap()),
        Some(_) => hang(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_word_is_counted() {
        let mut memory = vec![0; 1000];
        fill(&mut memory, 1);

        memory[500] ^= 1;

        assert_eq!(count_errors(&memory, 1), 1);
    }
}
