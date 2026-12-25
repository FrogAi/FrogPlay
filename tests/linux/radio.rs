//! Loads the radio's drivers, opens a hotspot and asks Bluetooth for as many answers as its argument says, packed as
//! `init` with what dongle_radio.py names. With `load` it only loads the drivers. It ends in USB recovery, with what it
//! printed in Linux's kept log. So does a step that never comes to its end, since nothing feeds the watchdog meanwhile.

mod bluetooth;
#[path = "../../carplay/src/drivers.rs"]
mod drivers;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;
mod watchdog;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

fn wait_for(what: &str, there: impl Fn() -> bool) {
    while !there() {
        thread::sleep(Duration::from_millis(1));
    }
    println!("{what} is there");
}

fn main() {
    set_up::set_up();
    let mut watchdog = watchdog::open_watchdog();

    drivers::load("/modules");
    println!("every driver is loaded");
    let argument = env::args().nth(1).unwrap();
    if argument == "load" {
        watchdog::hang();
    }
    watchdog::feed(&mut watchdog);

    wait_for("wlan0", || Path::new("/sys/class/net/wlan0").exists());
    let mut hostapd = Command::new("/hostapd").args(["-f", "/dev/kmsg", "/hostapd.conf"]).spawn().unwrap();
    wait_for("hci0", || Path::new("/sys/class/bluetooth/hci0").exists());
    let bluetooth = bluetooth::open();
    println!("Bluetooth is on");
    watchdog::feed(&mut watchdog);

    let start = Instant::now();
    let slowest = (0..argument.parse().unwrap()).map(|_| bluetooth::ask(&bluetooth)).max().unwrap();
    println!(
        "Bluetooth answered {argument} times in {} ms, the slowest in {} ms", start.elapsed().as_millis(),
        slowest.as_millis());
    watchdog::feed(&mut watchdog);

    wait_for("the hotspot", || fs::read_to_string("/sys/class/net/wlan0/operstate").unwrap() == "up\n");
    assert!(hostapd.try_wait().unwrap().is_none(), "hostapd ended");
    watchdog::hang();
}
