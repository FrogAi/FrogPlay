//! The cable to the car. The dongle is an iPhone there until the car asks to swap roles, and then the car's host. When
//! the car doesn't come as a device, or leaves, or its turn ends, the dongle is an iPhone again, and the car can start
//! over. The PC can have it go into USB recovery in place of a swap. It has a thread of its own, so the car gets its
//! answers while the rest of the program still starts.

use std::fs::File;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use crate::dongle::{self, Port};
use crate::linux::{self, Kind, Waits};
use crate::pose::{self, Iphone};
use crate::usb::{ACCESSORY, Usb};

// Linux doesn't say when the other end has our yes, so it gets this long for it (chosen, other software took 8 with
// the Lexus)
const YES: Duration = Duration::from_millis(10);
// Four times what the Lexus took from its question to being there, 0.72 to 0.73 s in three starts (chosen)
const CAR: Duration = Duration::from_secs(3);

// Linux's sockaddr_un, with a name that isn't a file's
const TURNS: [u8; 6] = [1, 0, 0, b'c', b'a', b'r'];

/// `serial` is the number that the car knows this iPhone by. Each swap opens a connection to the socket that's given
/// back, with all that the car and we say in the accessory protocol. The turn ends when either end closes it
pub fn run(port: Port, serial: &str) -> File {
    let turns = linux::listener(Kind::Cable, &TURNS);
    // Where an earlier run of the program left it a host. Linux does it once the iPhone is there, and with the iPhone
    // there already a pretend port would wait here for its first answer
    port.be_device();
    let mut iphone = Iphone::pose(&port.name, serial);

    thread::spawn(move || {
        loop {
            let asked = iphone.answer();
            thread::sleep(YES);
            if asked == pose::RECOVER {
                println!("the PC asks for USB recovery");
                dongle::recover();
            }
            println!("the car swaps");
            match hold_car(&port, linux::call(Kind::Cable, &TURNS).unwrap()) {
                Ok(()) => println!("the car's turn is over"),
                Err(error) => println!("the car is gone: {error}"),
            }
            port.be_device();
        }
    });

    turns
}

// The device whose end of the accessory protocol came with the `news`. The Lexus has a hub in front of itself, and that
// has none
fn found(news: &str) -> Option<String> {
    let mut lines = news.split('\0');
    let (device, _) = lines.next()?.strip_prefix("add@")?.rsplit_once('/')?;

    lines.any(|line| line == ACCESSORY).then(|| device.into())
}

// As the car's host, until its `turn` ends
fn hold_car(port: &Port, mut turn: File) -> io::Result<()> {
    // From before the swap on, so that no device is missed
    let mut devices = linux::open_at(Kind::Devices, &linux::NEWS);
    port.be_host();

    let car = next_car(&mut devices, Instant::now() + CAR)?;
    println!("the car is there");

    Usb::open(&car)?.pass(&mut turn)
}

fn next_car(devices: &mut File, limit: Instant) -> io::Result<String> {
    loop {
        while let Some(news) = linux::read(devices)? {
            if let Some(car) = found(&String::from_utf8_lossy(&news)) {
                return Ok(car);
            }
        }
        if limit <= Instant::now() {
            return Err(io::Error::other("no car came"));
        }

        let mut waits = Waits::default();
        waits.readable(devices);
        waits.until(limit);
        waits.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_accessory_protocol_is_the_car() {
        let news = |what, class| format!("{what}@/usb1/1-1/1-1:1.0\0DEVTYPE=usb_interface\0INTERFACE={class}\0");

        assert_eq!(found(&news("add", "255/240/0")), Some("/usb1/1-1".into()));
        assert_eq!(found(&news("add", "9/0/0")), None);
        assert_eq!(found(&news("bind", "255/240/0")), None);
    }
}
