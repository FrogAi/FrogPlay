//! Changes the role of the dongle's own USB port to host and back, with a PC on the other end. It's the first program
//! of a Linux built with swap.options, run with how many times to do it, and keeps the processor busy in the second
//! half. It ends in USB recovery, with how long each change took in Linux's kept log.

mod gadget;
mod set_up;
mod watchdog;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, hint, thread};

use gadget::{make_gadget, wait_until};
use watchdog::{feed, hang, open_watchdog};

// How long a host waits before it believes a plug (USB 2.0, chapter 7.1.7.3)
const DEBOUNCE: Duration = Duration::from_millis(100);
// Longer than any change took, and half of what the watchdog gives a start that hangs
const LIMIT: Duration = Duration::from_secs(8);

fn find(folder: &str, name: &str) -> PathBuf {
    fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap().to_str().unwrap().starts_with(name)).unwrap()
}

// In milliseconds from when a file was told something, until another one says something
fn took(told: &Path, word: &str, file: &Path, answer: &str) -> u128 {
    let start = Instant::now();
    fs::write(told, word).unwrap();
    assert!(
        wait_until(LIMIT, || fs::read_to_string(file).unwrap().lines().any(|line| line == answer)),
        "{word} didn't bring {answer}");

    start.elapsed().as_millis()
}

fn main() {
    set_up::set_up();
    set_up::mount_at(c"/sys/kernel/config", c"configfs");

    let changes: u32 = env::args().nth(1).unwrap().parse().unwrap();

    let cable = find("/sys/class/extcon", "extcon").join("state");
    let mode = find("/sys/bus/platform/devices", "musb-hdrc").join("mode");
    let port = find("/sys/class/udc", "musb-hdrc");
    let state = port.join("state");

    let mut watchdog = open_watchdog();

    let device = took(&make_gadget("0001"), port.file_name().unwrap().to_str().unwrap(), &state, "configured");
    println!("device after {device} ms");

    for change in 1..=changes {
        feed(&mut watchdog);
        if change == changes / 2 + 1 {
            thread::spawn(|| {
                loop {
                    hint::spin_loop();
                }
            });
        }

        let host = took(&mode, "host", &cable, "USB-HOST=1");
        thread::sleep(DEBOUNCE);
        assert_eq!(fs::read_to_string(&state).unwrap().trim(), "not attached");

        let device = took(&mode, "peripheral", &state, "configured");
        println!("change {change}: host after {host} ms, device after {device} ms");
    }

    hang();
}
