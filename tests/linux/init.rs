//! The first program of the emulated start. Prints which driver took each of the chip's blocks. Then it takes over
//! what `linux/start.S` left running, or hangs when it's given an argument.

mod mount;

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::thread;
use std::time::Duration;

fn clear_recovery_mark() {
    let registers = fs::read_dir("/sys/class/rtc/rtc0/device")
        .unwrap()
        .map(|entry| entry.unwrap().path().join("nvmem"))
        .find(|path| path.exists())
        .unwrap();

    OpenOptions::new().write(true).open(registers).unwrap().write_all_at(&[0; 4], 8).unwrap();
}

fn print_drivers() {
    for device in fs::read_dir("/sys/bus/platform/devices").unwrap() {
        let device = device.unwrap();

        if let Ok(driver) = fs::read_link(device.path().join("driver")) {
            println!("bound {} {}", device.file_name().display(), driver.file_name().unwrap().display());
        }
    }
}

fn main() {
    mount::mount_at(c"/dev", c"devtmpfs");
    mount::mount_at(c"/sys", c"sysfs");

    print_drivers();

    if env::args().len() > 1 {
        loop {
            thread::park();
        }
    }

    clear_recovery_mark();

    let mut watchdog = OpenOptions::new().write(true).open("/dev/watchdog").unwrap();
    loop {
        watchdog.write_all(&[0]).unwrap();
        thread::sleep(Duration::from_secs(1));
    }
}
