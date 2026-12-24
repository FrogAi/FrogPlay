//! The cable to the car. The dongle is an iPhone there until the car asks to swap roles, and then the car's host. When
//! the car doesn't come as a device, or leaves, the dongle is an iPhone again, and the car can start over. It has a
//! thread of its own, so the car gets its answers while the rest of the program still starts.

use std::fs::File;
use std::thread;
use std::time::{Duration, Instant};

use crate::dongle::Port;
use crate::linux::{self, Kind, Waits};
use crate::pose::Iphone;

// Linux doesn't say when the car has our yes, so it gets this long for it (chosen, other software took 8 with the
// Lexus)
const YES: Duration = Duration::from_millis(10);
// Four times what the Lexus took from its question to being there, 0.72 to 0.73 s in three starts (chosen)
const CAR: Duration = Duration::from_secs(3);

/// `serial` is the number that the car knows this iPhone by
pub fn run(port: Port, serial: &str) {
    // Where an earlier run of the program left it a host. Linux does it once the iPhone is there, and with the iPhone
    // there already a pretend port would wait here for its first answer
    port.be_device();
    let mut iphone = Iphone::pose(&port.name, serial);

    thread::spawn(move || {
        loop {
            iphone.answer();
            println!("the car swaps");
            thread::sleep(YES);
            hold_car(&port);
            port.be_device();
        }
    });
}

// Whether a USB device came or went, and which one. The Lexus has a hub in front of itself, so a hub isn't the car
fn changed(news: &str) -> Option<(bool, String)> {
    let mut lines = news.split('\0');
    let (what, device) = lines.next()?.split_once('@')?;
    let lines: Vec<_> = lines.collect();
    if !lines.contains(&"DEVTYPE=usb_device") || lines.iter().any(|line| line.starts_with("TYPE=9/")) {
        return None;
    }

    match what {
        "add" => Some((true, device.into())),
        "remove" => Some((false, device.into())),
        _ => None,
    }
}

// As the car's host, for as long as the car is there
fn hold_car(port: &Port) {
    // From before the swap on, so that no device is missed
    let mut devices = linux::open_at(Kind::Devices, &linux::NEWS);
    port.be_host();

    let Some(car) = next_device(&mut devices, true, Some(Instant::now() + CAR)) else {
        println!("no car came");
        return;
    };
    println!("the car is there");
    while next_device(&mut devices, false, None).as_ref() != Some(&car) {}
    println!("the car is gone");
}

// The next one that came, or else that went
fn next_device(devices: &mut File, comes: bool, until: Option<Instant>) -> Option<String> {
    loop {
        while let Some(news) = linux::read(devices).unwrap() {
            if let Some((came, device)) = changed(&String::from_utf8_lossy(&news)) && came == comes {
                return Some(device);
            }
        }
        if until.is_some_and(|until| until <= Instant::now()) {
            return None;
        }

        let mut waits = Waits::default();
        waits.readable(devices);
        if let Some(until) = until {
            waits.until(until);
        }
        waits.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_isnt_the_car() {
        let news = |what, kind, class| format!("{what}@/usb1/1-1\0SUBSYSTEM=usb\0DEVTYPE={kind}\0TYPE={class}\0");

        assert_eq!(changed(&news("add", "usb_device", "0/0/0")), Some((true, "/usb1/1-1".into())));
        assert_eq!(changed(&news("remove", "usb_device", "0/0/0")), Some((false, "/usb1/1-1".into())));
        assert_eq!(changed(&news("add", "usb_device", "9/0/2")), None);
        assert_eq!(changed(&news("add", "usb_interface", "0/0/0")), None);
        assert_eq!(changed(&news("bind", "usb_device", "0/0/0")), None);
    }
}
