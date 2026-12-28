//! The first program for a start of linux.bin, packed as `init`. Alone it's a healthy start. The arguments `hang` and
//! `memory-test <seconds>` end in USB recovery, with what it printed in Linux's kept log.

#[path = "../../carplay/src/set_up.rs"]
mod set_up;
mod watchdog;

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use std::{env, thread};

// Most of what Linux leaves of the dongle's 64 MB, with room for Linux and this program to work
const WORDS: usize = (48 << 20) / 4;

fn checksum(bytes: &[u8]) -> u32 {
    // CRC-32, as Python's zlib has it
    !bytes.iter().fold(!0, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| sum >> 1 ^ (sum & 1) * 0xEDB8_8320)
    })
}

fn clear_mark() {
    // The clock chip's storage begins 8 bytes before the recovery mark (V833/V831 datasheet 1.0, chapter 3.13)
    let storage = fs::read_dir("/sys/class/rtc/rtc0/device").unwrap().map(|entry| entry.unwrap().path().join("nvmem"))
        .find(|path| path.exists()).unwrap();
    File::options().write(true).open(storage).unwrap().write_all_at(&[0; 4], 8).unwrap();
}

fn fill(memory: &mut [u32], round: u32) {
    for (place, word) in memory.iter_mut().enumerate() {
        *word = value(place, round);
    }
}

fn run() -> ! {
    // The mark goes second, so a watchdog that doesn't open leaves the way back
    let mut watchdog = watchdog::open_watchdog();
    clear_mark();

    loop {
        watchdog::feed(&mut watchdog);
        thread::sleep(Duration::from_secs(1));
    }
}

fn test_memory(time: Duration) -> ! {
    let mut errors = 0;
    let mut rounds = 0;

    let mut memory = vec![0; WORDS];

    let mut watchdog = watchdog::open_watchdog();

    let start = Instant::now();
    while start.elapsed() < time {
        fill(&mut memory, rounds);
        watchdog::feed(&mut watchdog);

        errors += wrong(&memory, rounds);
        watchdog::feed(&mut watchdog);

        rounds += 1;
    }

    println!("memory test: {rounds} rounds over 48 MB, {errors} errors");

    // Closing it after a V switches it off, unless Linux has WATCHDOG_NOWAYOUT
    watchdog.write_all(b"V").unwrap();
    drop(watchdog);

    watchdog::hang();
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

    let start = Instant::now();
    // Waits until Linux has enough to make them from
    File::open("/dev/random").unwrap().read_exact(&mut [0; 32]).unwrap();
    println!("random numbers took {} ms", start.elapsed().as_millis());

    for bus in ["platform", "spi"] {
        for device in fs::read_dir(format!("/sys/bus/{bus}/devices")).unwrap() {
            let device = device.unwrap();
            if let Ok(driver) = fs::read_link(device.path().join("driver")) {
                println!("bound {} {}", device.file_name().display(), driver.file_name().unwrap().display());
            }
        }
    }

    // How much there is, is free, and new programs could get
    for line in fs::read_to_string("/proc/meminfo").unwrap().lines().filter(|line| line.starts_with("Mem")) {
        println!("{line}");
    }

    print!("{}", fs::read_to_string("/proc/mtd").unwrap());
    // The slot with Ottocast's U-Boot, to compare with what USB recovery reads. The emulator has no flash
    if fs::exists("/dev/mtd0ro").unwrap() {
        println!("mtd0's checksum is {:08x}", checksum(&fs::read("/dev/mtd0ro").unwrap()));
    }
    // The sensor begins a quarter of a second after its driver, and the emulator's never does
    thread::sleep(Duration::from_secs(1));
    if let Ok(heat) = fs::read_to_string("/sys/class/thermal/thermal_zone0/temp") {
        print!("heat: {heat}");
    }

    let arguments: Vec<_> = env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => run(),
        ["hang"] => watchdog::hang(),
        ["memory-test", seconds] => test_memory(Duration::from_secs(seconds.parse().unwrap())),
        _ => panic!("It doesn't know {arguments:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_as_in_python() {
        // The check value that lists of CRCs give for CRC-32
        assert_eq!(checksum(b"123456789"), 0xCBF4_3926);
    }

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
