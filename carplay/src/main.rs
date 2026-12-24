//! Our software on the dongle. So far it opens the hotspot, pairs with an iPhone, calls it, signs in with it over
//! Bluetooth, and has it come to our CarPlay on the hotspot. Its argument names a folder with the settings: `country`,
//! `id`, `iphone` and `password`. `id` is the one that our CarPlay pairs with, a UUID. `iphone` is the paired iPhone's
//! key, as Linux gave it. Without that one an iPhone may pair, and the log gets its key.

mod addresses;
mod apple_chip;
mod bluetooth;
mod hotspot;
mod iap2;
mod linux;
mod names;
mod pairing;
mod phone;
mod services;
mod wireless;

use std::path::PathBuf;
use std::{env, fs};

use apple_chip::Chip;
use bluetooth::Bluetooth;
use hotspot::Hotspot;
use linux::Waits;
use phone::Next;
use wireless::Session;

fn main() {
    let settings = PathBuf::from(env::args().nth(1).unwrap());
    let [country, id, password] =
        ["country", "id", "password"].map(|name| fs::read_to_string(settings.join(name)).unwrap());
    let iphone = fs::read(settings.join("iphone")).ok().map(|key| key.try_into().unwrap());

    let mut chip = Chip::open();
    let certificate = chip.certificate();
    let mut hotspot = Hotspot::new(&country, &password, &id);
    let mut session = Session::new();
    let mut bluetooth = Bluetooth::new(iphone);
    // What the iPhone gets once the hotspot is open
    let mut wanted = Vec::new();

    loop {
        hotspot.work();
        if session.work() {
            bluetooth.end();
        }

        bluetooth.may_call = hotspot.device().is_some() && session.is_idle();
        for message in bluetooth.work() {
            match phone::answer(&message, bluetooth.address(), &certificate, |challenge| chip.sign(challenge)) {
                Next::Nothing => {}
                Next::Send(answer) => bluetooth.send(&answer),
                Next::SignedIn => {
                    println!("the iPhone is signed in");
                    bluetooth.keep();
                }
                next => wanted.push(next),
            }
        }

        if !bluetooth.is_connected() {
            wanted.clear();
        } else if let Some(device) = hotspot.device() {
            for next in wanted.drain(..) {
                if next == Next::Hotspot {
                    println!("the iPhone gets the hotspot's details");
                    bluetooth.send(&phone::hotspot(&password));
                } else if session.is_idle() {
                    println!("the iPhone may start CarPlay");
                    bluetooth.send(&phone::start(&password, device, &id));
                    session.expect();
                }
            }
        }

        let mut waits = Waits::default();
        bluetooth.wait(&mut waits);
        hotspot.wait(&mut waits);
        session.wait(&mut waits);
        waits.wait();
    }
}
