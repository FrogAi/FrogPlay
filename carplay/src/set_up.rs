//! What a first program needs before all else.

use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::{ptr, thread};

// Rust's library has neither, so they're from the C library it builds in
unsafe extern "C" {
    fn dup2(from: c_int, to: c_int) -> c_int;
    fn mount(
        source: *const c_char, place: *const c_char, kind: *const c_char, flags: c_ulong, data: *const c_void) -> c_int;
}

pub fn mount_at(place: &CStr, kind: &CStr) {
    mount_from(kind, place, kind, 0);
}

pub fn mount_from(source: &CStr, place: &CStr, kind: &CStr, flags: c_ulong) {
    // All names end with a zero, and Linux only reads them while it mounts
    let result = unsafe { mount(source.as_ptr(), place.as_ptr(), kind.as_ptr(), flags, ptr::null()) };
    assert!(result == 0, "{place:?}: {}", io::Error::last_os_error());
}

// Mounts what every program needs, and sends what it prints to Linux's log, since the dongle's serial port has no wire
pub fn set_up() {
    mount_at(c"/dev", c"devtmpfs");
    mount_at(c"/proc", c"proc");
    mount_at(c"/sys", c"sysfs");

    // Linux keeps only ten lines in five seconds otherwise, and ignores the word without its line end
    fs::write("/proc/sys/kernel/printk_devkmsg", "on\n").unwrap();
    let log = File::options().write(true).open("/dev/kmsg").unwrap();
    for output in [io::stdout().as_raw_fd(), io::stderr().as_raw_fd()] {
        // Both outputs are this program's own, and nothing else uses them yet
        assert!(unsafe { dup2(log.as_raw_fd(), output) } == output, "{}", io::Error::last_os_error());
    }

    // hostapd can't start without random numbers, and Linux takes a quarter of a second for the first ones, from when
    // someone asks
    thread::spawn(|| File::open("/dev/random").unwrap().read_exact(&mut [0]).unwrap());
}
