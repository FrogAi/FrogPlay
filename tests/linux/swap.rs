//! Both ends of the USB swap inside one Linux: the dongle is an iPhone on port 1, leaves, and waits for the car to
//! show up on port 2. Its arguments are how many milliseconds the car takes, and how long the dongle waits for it.

mod mount;

use std::env;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

// Made-up makers, so each end can tell the other from its own
const CAR: &str = "0001";
const PHONE: &str = "0002";

struct Gadget(PathBuf);

impl Gadget {
    fn new(vendor: &str) -> Self {
        let path = Path::new("/sys/kernel/config/usb_gadget").join(vendor);

        fs::create_dir(&path).unwrap();
        fs::write(path.join("idVendor"), format!("0x{vendor}")).unwrap();
        fs::create_dir(path.join("configs/c.1")).unwrap();
        fs::create_dir(path.join("functions/Loopback.0")).unwrap();
        symlink(path.join("functions/Loopback.0"), path.join("configs/c.1/Loopback.0")).unwrap();

        Self(path)
    }

    fn plug_into(&self, port: u32) {
        fs::write(self.0.join("UDC"), format!("dummy_udc.{}", port - 1)).unwrap();
    }

    fn unplug(&self) {
        fs::write(self.0.join("UDC"), "\n").unwrap();
    }
}

/// Whether the other end of a port has found this device and set it up
fn sees(port: u32, vendor: &str) -> bool {
    // Linux calls the first device on bus 1 "1-1"
    let device = PathBuf::from(format!("/sys/bus/usb/devices/{port}-1"));
    let holds = |name, value| fs::read_to_string(device.join(name)).is_ok_and(|text| text.trim() == value);

    holds("idVendor", vendor) && holds("bConfigurationValue", "1")
}

fn wait(limit: Duration, happened: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !happened() {
        if start.elapsed() > limit {
            return false;
        }
        thread::sleep(Duration::from_millis(1));
    }

    true
}

fn main() {
    mount::mount_at(c"/sys", c"sysfs");
    mount::mount_at(c"/sys/kernel/config", c"configfs");

    let [car_takes, dongle_waits] =
        [1, 2].map(|place| Duration::from_millis(env::args().nth(place).unwrap().parse().unwrap()));
    let (ask_for_swap, swap_asked) = mpsc::channel();

    let car = thread::spawn(move || {
        let car = Gadget::new(CAR);

        assert!(wait(Duration::MAX, || sees(1, PHONE)));
        ask_for_swap.send(()).unwrap();
        assert!(wait(Duration::MAX, || !sees(1, PHONE)));
        println!("the iPhone left port 1");

        thread::sleep(car_takes);
        car.plug_into(2);
    });

    let phone = Gadget::new(PHONE);
    phone.plug_into(1);
    swap_asked.recv().unwrap();
    phone.unplug();

    if wait(dongle_waits, || sees(2, CAR)) {
        println!("the car is on port 2");
    } else {
        phone.plug_into(1);
        assert!(wait(Duration::MAX, || sees(1, PHONE)));
        println!("the iPhone is back on port 1");
    }

    car.join().unwrap();
}
