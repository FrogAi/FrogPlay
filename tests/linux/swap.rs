//! Plays the car on two pretend USB ports, with the dongle's own cable to the car in the same Linux. It's the first
//! program of a Linux built with swap.options, run with `dummy_hcd.num=2 <the car's wait> <how long it stays>`, both in
//! milliseconds. The cable gets the second port, and the car comes back on the first.

#[path = "../../carplay/src/cable.rs"]
mod cable;
#[allow(dead_code)]
#[path = "../../carplay/src/dongle.rs"]
mod dongle;
mod gadget;
#[allow(dead_code)]
#[path = "../../carplay/src/linux.rs"]
mod linux;
#[path = "../../carplay/src/pose.rs"]
mod pose;
mod set_up;

use std::ffi::c_int;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::time::Duration;
use std::{env, fs, io, thread};

use dongle::Port;
use gadget::{make_gadget, wait_until};

const APPLE: &str = "05ac";
// A made-up maker
const CAR: &str = "0002";

// USBDEVFS_CONTROL, from Linux's include/uapi/linux/usbdevice_fs.h
const ASK: c_int = 0xc010_5500u32 as c_int;

#[repr(C)]
struct Question {
    direction: u8,
    what: u8,
    value: u16,
    index: u16,
    size: u16,
    milliseconds: u32,
    data: *mut u8,
}

// What a car asks the device itself, with up to four bytes for the answer
fn ask(iphone: &File, direction: u8, what: u8, value: u16, size: u16) {
    let mut data = [0; 4];
    let question = Question { direction, what, value, index: 0, size, milliseconds: 1000, data: data.as_mut_ptr() };
    // Linux writes no more than `size` says, which is never more than there is
    let got = unsafe { linux::ioctl(iphone.as_raw_fd(), ASK, &question) };
    if got < 0 {
        println!("the car asked {direction:02x}.{what:02x} and got {}", io::Error::last_os_error());
    } else {
        println!("the car asked {direction:02x}.{what:02x} and got {:02x?}", &data[..got as usize]);
    }
}

// Once Linux has set it up
fn device(maker: &str) -> Option<PathBuf> {
    fs::read_dir("/sys/bus/usb/devices").unwrap().map(|device| device.unwrap().path()).find(|device| {
        fs::read_to_string(device.join("idVendor")).is_ok_and(|text| text.trim() == maker)
            && fs::read_to_string(device.join("bConfigurationValue")).is_ok_and(|text| !text.trim().is_empty())
    })
}

fn main() {
    set_up::set_up();
    set_up::mount_at(c"/sys/kernel/config", c"configfs");
    let car = make_gadget(CAR);
    let [comes, stays] = [1, 2].map(|place| Duration::from_millis(env::args().nth(place).unwrap().parse().unwrap()));

    // The emulator has the dongle's own port too, with nothing on it
    cable::run(Port::new("dummy_udc.1".into()), "0123456789abcdef0123456789abcdef01234567");
    wait_until(Duration::MAX, || device(APPLE).is_some());

    let iphone = device(APPLE).unwrap();
    let says = |what| fs::read_to_string(iphone.join(what)).unwrap().trim().to_string();
    println!("the car sees {}, {}, {}", says("manufacturer"), says("product"), says("serial"));
    for part in fs::read(iphone.join("descriptors")).unwrap().chunks(64) {
        println!("description {}", part.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    }

    for configuration in ["1", "3", "4", "2"] {
        fs::write(iphone.join("bConfigurationValue"), configuration).unwrap();
        println!("configuration {}, {}", says("bConfigurationValue"), says("configuration"));
    }

    let [bus, number] = ["busnum", "devnum"].map(|what| says(what).parse::<u32>().unwrap());
    let file = File::options().read(true).write(true).open(format!("/dev/bus/usb/{bus:03}/{number:03}")).unwrap();
    // The third is what Windows asks an iPhone, which cars don't
    for (direction, what, value, size) in [
        (0xc0, 0x53, 0, 4), (0x40, 0x40, 500, 0), (0xc0, 0x45, 0, 4), (0xc0, 0x53, 0, 4), (0x40, 0x51, 1, 0)] {
        ask(&file, direction, what, value, size);
    }
    wait_until(Duration::MAX, || !iphone.exists());
    println!("the iPhone left");

    thread::sleep(comes);
    fs::write(&car, "dummy_udc.0").unwrap();
    thread::sleep(stays);
    // An empty name takes it off its port
    fs::write(&car, "\n").unwrap();
    wait_until(Duration::MAX, || device(APPLE).is_some());
    println!("the iPhone is back");
}
