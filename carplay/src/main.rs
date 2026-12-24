//! Our software on the dongle. It's an iPhone at the car's cable and opens a CarPlay session with the car there. It
//! opens the hotspot, pairs with the real iPhone, calls it, signs in with it over Bluetooth, and has it come to our
//! CarPlay on the hotspot. What the iPhone shows there and says goes on to the car, and what the car says to the
//! iPhone. So far that's all but the sound. Its first argument names a folder with the settings: `carplay`, `country`,
//! `id`, `iphone`, `key`, `password` and `serial`. `id` and `key` are the ones that our CarPlay pairs with, a UUID and
//! 32 random bytes. `iphone` is the paired iPhone's key, as Linux gave it, and `carplay` what the iPhone gave when it
//! paired for CarPlay. Without `iphone` one may pair, and the log gets its key. When an iPhone pairs for CarPlay, the
//! log gets that too. `serial` is the number that the car knows our iPhone by, 40 hexadecimal digits. The second
//! argument, where there is one, names a file with the accessory protocol of a program that stands in for the car, in
//! place of the cable.

mod accessory;
mod addresses;
mod apple_chip;
mod bluetooth;
mod cable;
mod car;
mod clock;
mod description;
mod display;
mod dongle;
#[cfg(test)]
mod drive;
mod hotspot;
mod iap2;
mod invite;
mod line;
mod linux;
mod modes;
mod names;
mod networks;
mod pairing;
mod password;
mod phone;
mod plist;
mod pose;
mod requests;
mod screen;
mod secrecy;
mod services;
mod sign_in;
mod streams;
mod turn;
mod usb;
mod wired;
mod wireless;

use std::env;
use std::fs::{self, File};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use apple_chip::Chip;
use bluetooth::Bluetooth;
use dongle::Port;
use hotspot::Hotspot;
use linux::Waits;
use phone::Next;
use sign_in::{Iphone, SignIn};
use turn::Turn;
use wireless::Session;

fn main() {
    let settings = PathBuf::from(env::args().nth(1).unwrap());
    let stand_in = env::args().nth(2);
    networks::use_addresses_at_once();
    // First of all, since a car asks at once. A stand-in may have the same port, so there's no iPhone on it then
    let turns = stand_in.is_none().then(|| {
        cable::run(Port::find(), &fs::read_to_string(settings.join("serial")).unwrap())
    });

    let [country, id, password] =
        ["country", "id", "password"].map(|name| fs::read_to_string(settings.join(name)).unwrap());
    let iphone = fs::read(settings.join("iphone")).ok().map(|key| key.try_into().unwrap());
    let key = fs::read(settings.join("key")).unwrap();
    let paired = fs::read(settings.join("carplay")).ok().and_then(|kept| Iphone::new(&kept));

    let mut chip = Chip::open();
    let certificate = chip.certificate();
    let old = chip.is_old();
    let mut hotspot = Hotspot::new(&country, &password, &id);
    let mut session = Session::new(SignIn::new(&id, &key, paired), certificate.clone());
    let mut bluetooth = Bluetooth::new(iphone);
    // Linux has it backwards
    let [a, b, c, d, e, f] = bluetooth.address();
    let address = [f, e, d, c, b, a].map(|byte| format!("{byte:02X}")).join(":");
    let mut turn = stand_in.map(|name| {
        let file = File::options().read(true).write(true).custom_flags(linux::NONBLOCK).open(name).unwrap();
        Turn::new(file, &id)
    });
    // What the iPhone gets once the hotspot is open
    let mut wanted = Vec::new();

    loop {
        hotspot.work();
        let describe = || {
            let (car, claims) = turn.as_ref()?.car()?;
            Some(plist::write(&description::tell(car, claims, hotspot.device()?, &address, &id)))
        };
        if session.work(|data| chip.sign(&sign_in::hashed(data, old)), describe) {
            bluetooth.end();
        }

        if turn.is_none() && let Some((cable, _)) = turns.as_ref().and_then(linux::accepted) {
            turn = Some(Turn::new(cable, &id));
            // One that came without a car is none that this car has heard of
            session.end();
        }
        if let Some(current) = &mut turn && let Err(error) = current.work(&mut session) {
            println!("the car's turn ends: {error}");
            turn = None;
            session.end();
            bluetooth.end();
        }

        // Without a car there's nothing to come for
        bluetooth.may_call = turn.is_some() && hotspot.device().is_some() && session.is_idle();
        bluetooth.listen(session.needs_bluetooth());
        if !session.needs_bluetooth() && bluetooth.is_connected() {
            println!("Bluetooth ends");
            bluetooth.end();
        }

        let mut messages: Vec<_> = bluetooth.work().into_iter().map(|message| (false, message)).collect();
        messages.extend(session.messages().into_iter().map(|message| (true, message)));
        for (inside, message) in messages {
            if inside {
                println!("inside CarPlay the iPhone sends message {:#06x}", message.id);
            }
            match phone::answer(&message, bluetooth.address(), &certificate, |challenge| chip.sign(challenge)) {
                Next::Nothing => {}
                Next::Send(answer) if inside => {
                    println!("inside CarPlay the iPhone gets an answer");
                    session.send(&answer);
                }
                Next::Send(answer) => bluetooth.send(&answer),
                Next::SignedIn if inside => println!("the iPhone is signed in inside CarPlay too"),
                Next::SignedIn => {
                    println!("the iPhone is signed in");
                    bluetooth.keep();
                }
                next if inside => {
                    // It's on the hotspot already, and still wants both answers
                    if next == Next::Hotspot {
                        session.send(&phone::hotspot(&password));
                    } else if let Some(device) = hotspot.device() {
                        session.send(&phone::start(&password, device, &id));
                    }
                }
                next => wanted.push(next),
            }
        }

        if !bluetooth.is_connected() {
            wanted.clear();
        } else if let Some(device) = hotspot.device() {
            // The iPhone hears about this car first of all, so it only comes once the car has said it
            let is_known = turn.as_ref().is_some_and(|turn| turn.car().is_some());
            for next in wanted.extract_if(.., |next| is_known || *next == Next::Hotspot) {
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
        if let Some(turn) = &turn {
            turn.wait(&mut waits);
        } else if let Some(turns) = &turns {
            waits.readable(turns);
        }
        waits.wait();
    }
}
