//! Plays the iPhone, the dongle and the car on two pretend USB ports. It's the first program of a Linux built with
//! swap.options, run with `dummy_hcd.num=2 <the car's wait> <the dongle's wait>`, both in milliseconds.

mod set_up;

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

// Two made-up makers tell the ends apart
const CAR: &str = "0002";
const IPHONE: &str = "0001";

// On either port, since Linux may number other ports before these
fn connected(maker: &str) -> bool {
    fs::read_dir("/sys/bus/usb/devices").unwrap().any(|device| {
        let device = device.unwrap().path();

        // The second is empty until the host has set the device up
        fs::read_to_string(device.join("idVendor")).is_ok_and(|text| text.trim() == maker)
            && fs::read_to_string(device.join("bConfigurationValue")).is_ok_and(|text| !text.trim().is_empty())
    })
}

fn make_gadget(maker: &str) -> PathBuf {
    let gadget = Path::new("/sys/kernel/config/usb_gadget").join(maker);
    let function = gadget.join("functions/Loopback.0");
    let configuration = gadget.join("configs/c.1");

    fs::create_dir(&gadget).unwrap();
    fs::create_dir(&function).unwrap();
    fs::create_dir(&configuration).unwrap();
    symlink(function, configuration.join("Loopback.0")).unwrap();
    fs::write(gadget.join("idVendor"), format!("0x{maker}")).unwrap();

    gadget.join("UDC")
}

fn wait_until(limit: Duration, mut happened: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !happened() {
        if start.elapsed() > limit {
            return false;
        }
        // Chosen, not measured
        thread::sleep(Duration::from_millis(10));
    }

    true
}

fn main() {
    set_up::set_up();
    set_up::mount_at(c"/sys/kernel/config", c"configfs");

    let car = make_gadget(CAR);
    let iphone = make_gadget(IPHONE);

    let waits: Vec<_> = env::args().skip(1).map(|wait| Duration::from_millis(wait.parse().unwrap())).collect();

    fs::write(&iphone, "dummy_udc.0").unwrap();
    wait_until(Duration::MAX, || connected(IPHONE));

    // An empty name takes it off its port
    fs::write(&iphone, "\n").unwrap();
    wait_until(Duration::MAX, || !connected(IPHONE));
    println!("the iPhone left port 1");

    let car_wait = waits[0];
    thread::spawn(move || {
        thread::sleep(car_wait);
        fs::write(car, "dummy_udc.1").unwrap();
    });

    if wait_until(waits[1], || connected(CAR)) {
        println!("the car is on port 2");
    } else {
        fs::write(&iphone, "dummy_udc.0").unwrap();
        wait_until(Duration::MAX, || connected(IPHONE));
        println!("the iPhone is back on port 1");
    }
}
