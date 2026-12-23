//! Reads Ottocast's `boot` slot with the loader's own code, again and again. The clock chip then holds how that went,
//! for dongle_loader.py: the first round's checksum, how many later rounds gave the same one, and the slowest one's
//! 24 MHz ticks

#![no_main]
#![no_std]

#[path = "../../loader/flash.rs"]
mod flash;

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

const SAME: usize = 1;
const SLOWEST: usize = 3;
const SUM: usize = 0;

// From tools/recovery/flash.py
const FROM: u32 = 0x0A_0000;
const SIZE: u32 = 0x1E_0000;

// Where the loader puts Linux
const PLACE: *mut u32 = 0x4100_0000 as *mut u32;
// They have to end within the watchdog's 16 seconds (chosen)
const ROUNDS: u32 = 20;

unsafe extern "C" {
    static mut CLOCK_CHIP: [u32; 8];
}

// As in the loader, behind start.S
global_asm!(
    ".section .text.start, \"ax\"",
    ".global start",
    "start:",
    "mrc p15, 0, r0, c1, c0, 0",
    "orr r0, r0, #3 << 11",
    "mcr p15, 0, r0, c1, c0, 0",
    "isb",
    "ldr sp, =start",
    "b main",
    ".ltorg"
);

fn keep(word: usize, value: u32) {
    unsafe { (&raw mut CLOCK_CHIP[word]).write_volatile(value) }
}

fn round() -> u32 {
    !flash::read(FROM, SIZE / 4).enumerate().fold(!0, |sum, (place, word)| {
        unsafe { PLACE.add(place).write_volatile(word) };
        (0..32).fold(sum ^ word, |sum, _| sum >> 1 ^ (sum & 1) * 0xEDB8_8320)
    })
}

fn ticks() -> u32 {
    let ticks: u32;
    unsafe { asm!("isb", "mrrc p15, 0, {}, {}, c14", out(reg) ticks, out(reg) _) }

    ticks
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    keep(SAME, 0);
    keep(SLOWEST, 0);

    let first = round();
    keep(SUM, first);

    let mut slowest = 0;
    for same in 1..ROUNDS {
        let begin = ticks();
        if round() != first {
            break;
        }
        slowest = slowest.max(ticks().wrapping_sub(begin));
        keep(SAME, same);
        keep(SLOWEST, slowest);
    }

    // The watchdog ends it
    loop {}
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}
