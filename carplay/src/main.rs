//! Our software on the dongle. So far it opens the hotspot, pairs with an iPhone, calls it, signs in with it over
//! Bluetooth, has it come to our CarPlay on the hotspot, and signs in with it there. Its argument names a folder with
//! the settings: `carplay`, `country`, `id`, `iphone`, `key` and `password`. `id` and `key` are the ones that our
//! CarPlay pairs with, a UUID and 32 random bytes. `iphone` is the paired iPhone's key, as Linux gave it, and `carplay`
//! what the iPhone gave when it paired for CarPlay. Without `iphone` one may pair, and the log gets its key. When an
//! iPhone pairs for CarPlay, the log gets that too.

mod addresses;
mod apple_chip;
mod bluetooth;
mod hotspot;
mod iap2;
mod linux;
mod names;
mod pairing;
mod password;
mod phone;
mod requests;
mod secrecy;
mod services;
mod sign_in;
mod wireless;

use std::path::PathBuf;
use std::{env, fs};

use apple_chip::Chip;
use bluetooth::Bluetooth;
use hotspot::Hotspot;
use linux::Waits;
use phone::Next;
use sign_in::{Iphone, SignIn};
use wireless::Session;

fn main() {
    let settings = PathBuf::from(env::args().nth(1).unwrap());
    let [country, id, password] =
        ["country", "id", "password"].map(|name| fs::read_to_string(settings.join(name)).unwrap());
    let iphone = fs::read(settings.join("iphone")).ok().map(|key| key.try_into().unwrap());
    let key = fs::read(settings.join("key")).unwrap();
    let paired = fs::read(settings.join("carplay")).ok().and_then(|kept| Iphone::new(&kept));

    let mut chip = Chip::open();
    let certificate = chip.certificate();
    let old = chip.is_old();
    let mut hotspot = Hotspot::new(&country, &password, &id);
    let mut session = Session::new(SignIn::new(&id, &key, paired));
    let mut bluetooth = Bluetooth::new(iphone);
    // What the iPhone gets once the hotspot is open
    let mut wanted = Vec::new();

    loop {
        hotspot.work();
        if session.work(&certificate, |data| chip.sign(&sign_in::hashed(data, old))) {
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
