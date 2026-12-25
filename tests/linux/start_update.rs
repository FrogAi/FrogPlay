//! Runs `carplay update` once for test_update.py. The emulator's network takes the place of the home Wi-Fi, which is
//! joined by then.

#[allow(dead_code)]
#[path = "../../carplay/src/clock_chip.rs"]
mod clock_chip;
#[allow(dead_code)]
#[path = "../../carplay/src/linux.rs"]
mod linux;
#[allow(dead_code)]
#[path = "../../carplay/src/networks.rs"]
mod networks;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;

use std::fs;
use std::io::Write;
use std::process::Command;

use linux::{Kind, Waits};
use networks::{HOTSPOT, NEW_NETWORK};

fn main() {
    set_up::set_up();

    let mut news = linux::open_at(Kind::Networks, &linux::NEWS);
    news.write_all(&networks::all()).unwrap();
    let number = 'found: loop {
        let mut waits = Waits::default();
        waits.readable(&news);
        waits.wait();
        for (kind, body) in networks::each(&linux::read(&mut news).unwrap().unwrap()).unwrap() {
            if kind == NEW_NETWORK && let Some((number, name)) = networks::named(body) && name.starts_with(b"usb") {
                break 'found number;
            }
        }
    };
    // Under the name that the dongle's Wi-Fi has
    let mut name = [0, number, 0, 0].map(u32::to_ne_bytes).concat();
    name.extend(networks::part(3, &[HOTSPOT.as_bytes(), b"\0"].concat()));
    news.write_all(&networks::message(NEW_NETWORK, 1, &name)).unwrap();
    news.write_all(&networks::switch_on(number)).unwrap();
    // The hotspot had it before
    linux::set_address(HOTSPOT, [192, 168, 47, 1].into()).unwrap();

    println!("carplay update ended with {}", Command::new("/files/carplay").arg("update").status().unwrap());
    println!("{}", fs::read_to_string("/etc/resolv.conf").unwrap_or_default());
    println!("it looked: {:?}", fs::read("/looked").unwrap_or_default());
    clock_chip::restart();
}
