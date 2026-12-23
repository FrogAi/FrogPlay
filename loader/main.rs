//! Ottocast's U-Boot starts this in place of Linux. It starts one of two copies of our Linux, and never writes the
//! flash. No update replaces it, so what it shares with Linux stays as it is: the clock chip's registers and the
//! records.

#![no_main]
#![no_std]

#[cfg_attr(stand_in, path = "../tests/loader/flash.rs")]
mod flash;

use core::arch::{asm, global_asm};
use core::mem;
use core::panic::PanicInfo;

// Past what Linux unpacks itself into, so it doesn't have to move itself first (chosen). It ends before Ottocast's
// OP-TEE at 0x41980000
const LINUX: *mut u32 = 0x4100_0000 as *mut u32;
const LINUX_LIMIT: u32 = 0x98_0000;

// Each block that an erase empties holds records one behind the other, up to the first blank one. A record is a number
// that goes up, where the Linux of the copy that goes first lies in the flash, its size in bytes, its checksum, the
// same for the other copy, eight numbers of our programs' own, and the checksum of all that. No copy has the size 0
const BLOCK: u32 = 0x1_0000;
const RECORDS: [u32; 2] = [0xD7_0000, 0xD8_0000];
type Record = [u32; 16];

// The clock chip's words, which outlive a restart. START's upper half is where the started Linux lies, always the start
// of a block. Its lower half says how that start went: FIRST_TRY or SECOND_TRY until Linux changes it, and 0 when the
// power was gone. FOUND is what START held before, and TICKS the 24 MHz counter as the loader began
const START: usize = 0;
const FOUND: usize = 1;
const RECOVERY: usize = 2;
const TICKS: usize = 3;

const FIRST_TRY: u32 = 1;
const SECOND_TRY: u32 = 2;

// Ottocast's first startup stage goes to USB recovery when it finds this in RECOVERY
const RECOVERY_MARK: u32 = 0x5AA5_A55A;

// The watchdog's words (V833/V831 datasheet 1.0, chapter 3.6.6)
const CONTROL: usize = 4;
const CONFIG: usize = 5;
const MODE: usize = 6;

unsafe extern "C" {
    static mut CLOCK_CHIP: [u32; 8];
    static mut WATCHDOG: [u32; 7];
}

// The stack goes down from the loader's own start. A Cortex-A7 caches no data without the SMP bit, and Linux sets it
// only when it's built for several processors: behind U-Boot, Ottocast's OP-TEE has set it already. The caches for the
// program and its branches work without the MMU, and make this quick
global_asm!(
    ".section .text.start, \"ax\"",
    ".global start",
    "start:",
    "mrc p15, 0, r0, c1, c0, 1",
    "tst r0, #1 << 6",
    "orreq r0, r0, #1 << 6",
    "mcreq p15, 0, r0, c1, c0, 1",
    "mrc p15, 0, r0, c1, c0, 0",
    "orr r0, r0, #3 << 11",
    "mcr p15, 0, r0, c1, c0, 0",
    "isb",
    "ldr sp, =start",
    "b main",
    ".ltorg"
);

/// Goes on with a CRC-32, as Python's zlib has it, over the next four bytes
fn add(sum: u32, word: u32) -> u32 {
    (0..32).fold(sum ^ word, |sum, _| sum >> 1 ^ (sum & 1) * 0xEDB8_8320)
}

fn keep(word: usize, value: u32) {
    unsafe { (&raw mut CLOCK_CHIP[word]).write_volatile(value) }
}

/// Loads a part of the flash, and gives its checksum
fn load(from: u32, to: *mut u32, words: u32) -> u32 {
    !flash::read(from, words).enumerate().fold(!0, |sum, (place, word)| {
        unsafe { to.add(place).write_volatile(word) };
        add(sum, word)
    })
}

fn newest_record() -> Option<Record> {
    let mut newest: Option<Record> = None;

    for block in RECORDS {
        for place in (block..block + BLOCK).step_by(size_of::<Record>()) {
            let mut record: Record = [0; 16];
            load(place, record.as_mut_ptr(), 16);

            if record == [!0; 16] {
                break;
            }
            let good = !record[..15].iter().fold(!0, |sum, &word| add(sum, word)) == record[15];
            if good && newest.is_none_or(|newest| record[0] > newest[0]) {
                newest = Some(record);
            }
        }
    }

    newest
}

fn start(linux: *mut u32) -> ! {
    unsafe {
        // The processor may still hold what stood there before
        asm!("dsb", "mcr p15, 0, {0}, c7, c5, 0", "dsb", "isb", in(reg) 0);
        mem::transmute::<*mut u32, extern "C" fn() -> !>(linux)()
    }
}

/// Restarts the whole chip after 16 seconds, the longest it can wait
fn watch() {
    // It begins with the last one, which needs the key 0xa57
    for (word, value) in [(CONFIG, 1), (MODE, 0xB1), (CONTROL, 0x14AF)] {
        unsafe { (&raw mut WATCHDOG[word]).write_volatile(value) }
    }
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    // So that a hang from here on ends in USB recovery
    keep(RECOVERY, RECOVERY_MARK);
    watch();

    let ticks: u32;
    unsafe { asm!("mrrc p15, 0, {}, {}, c14", out(reg) ticks, out(reg) _) }
    keep(TICKS, ticks);
    let found = unsafe { (&raw const CLOCK_CHIP[START]).read_volatile() };
    keep(FOUND, found);

    if let Some(record) = newest_record() {
        let mut copies = [[record[1], record[2], record[3]], [record[4], record[5], record[6]]];

        // The last start didn't finish, so it's the other copy's turn
        let again = found & 0xFFFF == FIRST_TRY;
        if again && copies[0][0] == found & 0xFFFF_0000 {
            copies.swap(0, 1);
        }

        for [place, size, checksum] in copies {
            if (1..=LINUX_LIMIT).contains(&size) && load(place, LINUX, size / 4) == checksum {
                if again {
                    keep(START, place | SECOND_TRY);
                } else {
                    keep(START, place | FIRST_TRY);
                    // One hang gives the other copy its turn. A second in a row ends in USB recovery
                    keep(RECOVERY, 0);
                }
                start(LINUX);
            }
        }
    }

    // No copy is whole, so the watchdog restarts the chip into USB recovery
    loop {}
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}
