//! The first program for a start of linux.bin, packed as `init`. Alone it's a healthy start. The arguments `hang` and
//! `memory-test <seconds>` end in USB recovery, with what it printed in Linux's kept log.

mod set_up;

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use std::{env, thread};

// Most of the 60,320 KB that Linux has on the dongle, with room left for Linux and this program
const WORDS: usize = (48 << 20) / 4;

fn clear_mark() {
    // The clock chip's storage begins 8 bytes before the recovery mark (V833/V831 datasheet 1.0, chapter 3.13)
    let storage = fs::read_dir("/sys/class/rtc/rtc0/device").unwrap().map(|entry| entry.unwrap().path().join("nvmem"))
        .find(|path| path.exists()).unwrap();
    File::options().write(true).open(storage).unwrap().write_all_at(&[0; 4], 8).unwrap();
}

fn feed(watchdog: &mut File) {
    // Anything but a V, which would let a close switch it off
    watchdog.write_all(&[0]).unwrap();
}

fn fill(memory: &mut [u32], round: u32) {
    for (place, word) in memory.iter_mut().enumerate() {
        *word = value(place, round);
    }
}

fn hang() -> ! {
    loop {
        thread::park();
    }
}

fn open_watchdog() -> File {
    File::options().write(true).open("/dev/watchdog").unwrap()
}

fn run() -> ! {
    // The mark goes second, so a watchdog that doesn't open leaves the way back
    let mut watchdog = open_watchdog();
    clear_mark();

    loop {
        feed(&mut watchdog);
        thread::sleep(Duration::from_secs(1));
    }
}

fn test_memory(time: Duration) -> ! {
    let mut errors = 0;
    let mut rounds = 0;

    let mut memory = vec![0; WORDS];

    let mut watchdog = open_watchdog();

    let start = Instant::now();
    while start.elapsed() < time {
        fill(&mut memory, rounds);
        feed(&mut watchdog);

        errors += wrong(&memory, rounds);
        feed(&mut watchdog);

        rounds += 1;
    }

    println!("memory test: {rounds} rounds over 48 MB, {errors} errors");
    hang();
}

fn value(place: usize, round: u32) -> u32 {
    // 2^32 over the golden ratio, Knuth's factor for spreading numbers that follow each other over all bits
    (place as u32).wrapping_add(round).wrapping_mul(0x9E37_79B9)
}

fn wrong(memory: &[u32], round: u32) -> usize {
    memory.iter().enumerate().filter(|&(place, &word)| word != value(place, round)).count()
}

fn main() {
    set_up::set_up();

    for bus in ["platform", "spi"] {
        for device in fs::read_dir(format!("/sys/bus/{bus}/devices")).unwrap() {
            let device = device.unwrap();
            if let Ok(driver) = fs::read_link(device.path().join("driver")) {
                println!("bound {} {}", device.file_name().display(), driver.file_name().unwrap().display());
            }
        }
    }

    let memory = fs::read_to_string("/proc/meminfo").unwrap();
    println!("{}", memory.lines().find(|line| line.starts_with("MemTotal")).unwrap());
    print!("{}", fs::read_to_string("/proc/mtd").unwrap());

    let arguments: Vec<_> = env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => run(),
        ["hang"] => hang(),
        ["memory-test", seconds] => test_memory(Duration::from_secs(seconds.parse().unwrap())),
        _ => panic!("It doesn't know {arguments:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_word_that_differs() {
        let mut memory = [0; 8];
        fill(&mut memory, 1);
        assert_eq!(wrong(&memory, 1), 0);

        memory[3] ^= 1;
        assert_eq!(wrong(&memory, 1), 1);

        // Each one is still the last round's
        assert_eq!(wrong(&memory, 2), 8);
    }
}
