//! Shows what Linux makes of our clock and pin drivers. It's the first program of a Linux built with swap.options, for
//! the emulator only, since it takes pins: it prints the clocks and the pins, and asks for an interrupt from some pins.

#[path = "../../carplay/src/set_up.rs"]
mod set_up;

use std::ffi::{c_int, c_ulong};
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::path::Path;

// The last pin of each port from PD to PI, which nothing else uses. A pin's number is its port's, from PA on, times 32,
// and its own
const PINS: [u32; 6] = [3 * 32 + 21, 4 * 32 + 17, 5 * 32 + 6, 6 * 32 + 7, 7 * 32 + 14, 8 * 32 + 4];

// From Linux's include/uapi/linux/gpio.h: the call for lines, and in what it takes, counted in numbers of 32 bits, the
// flags for an input with an interrupt when it rises, and how many lines
const GET_LINE: c_ulong = 0xC250_B407;
const FLAGS: (usize, u32) = (72, 1 << 2 | 1 << 4);
const LINES: usize = 140;

// Rust's library has none
unsafe extern "C" {
    fn ioctl(file: c_int, call: c_ulong, ...) -> c_int;
}

fn main() {
    set_up::set_up();
    set_up::mount_at(c"/sys/kernel/debug", c"debugfs");

    for list in ["clk/clk_summary", "pinctrl/6300b000.pinctrl/pins"] {
        // Linux's log takes 1024 bytes at once
        for line in fs::read_to_string(Path::new("/sys/kernel/debug").join(list)).unwrap().lines() {
            println!("{line}");
        }
    }

    let mut request = [0; 148];
    request[..PINS.len()].copy_from_slice(&PINS);
    request[FLAGS.0] = FLAGS.1;
    request[LINES] = PINS.len() as u32;

    let pins = File::open("/dev/gpiochip0").unwrap();
    // It's as big as the call says, 592 bytes
    let result = unsafe { ioctl(pins.as_raw_fd(), GET_LINE, request.as_mut_ptr()) };
    assert!(result == 0, "{}", io::Error::last_os_error());
}
