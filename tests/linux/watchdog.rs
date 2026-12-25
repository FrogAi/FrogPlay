//! The watchdog, which restarts the dongle after 16 seconds without word from us.

use std::fs::File;
use std::io::Write;
use std::thread;

pub fn feed(watchdog: &mut File) {
    watchdog.write_all(&[0]).unwrap();
}

pub fn hang() -> ! {
    loop {
        thread::park();
    }
}

pub fn open_watchdog() -> File {
    File::options().write(true).open("/dev/watchdog").unwrap()
}
