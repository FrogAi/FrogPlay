//! Our software on the dongle. So far it opens the hotspot, pairs with an iPhone, calls it, signs in with it over
//! Bluetooth, has it come to our CarPlay on the hotspot, and runs a session with it there. Its first argument names a
//! folder with the settings: `car`, `carplay`, `country`, `id`, `iphone`, `key`, `password` and `serial`. `car` is
//! what the car says about itself, as a property list. `id` and `key` are the ones that our CarPlay pairs with, a UUID
//! and 32 random bytes. `iphone` is the paired iPhone's key, as Linux gave it, and `carplay` what the iPhone gave when
//! it paired for CarPlay. Without `iphone` one may pair, and the log gets its key. When an iPhone pairs for CarPlay,
//! the log gets that too. `serial` is the number that the car knows our iPhone by, 40 hexadecimal digits. The second
//! argument, where there is one, names the socket of a program that stands in for the car.

mod accessory;
mod addresses;
mod apple_chip;
mod bluetooth;
mod cable;
mod car;
mod clock;
mod description;
mod dongle;
mod hotspot;
mod iap2;
mod line;
mod linux;
mod names;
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
mod wireless;

use std::path::{Path, PathBuf};
use std::{env, fs};

use apple_chip::Chip;
use bluetooth::Bluetooth;
use car::Car;
use dongle::Port;
use hotspot::Hotspot;
use linux::Waits;
use phone::Next;
use sign_in::{Iphone, SignIn};
use wireless::Session;

fn main() {
    let settings = PathBuf::from(env::args().nth(1).unwrap());
    let stand_in = env::args().nth(2);
    // First of all, since a car asks at once. The stand-in has the same port, so there's no iPhone on it then
    if stand_in.is_none() {
        cable::run(Port::find(), &fs::read_to_string(settings.join("serial")).unwrap());
    }

    let [country, id, password] =
        ["country", "id", "password"].map(|name| fs::read_to_string(settings.join(name)).unwrap());
    let car_says = plist::read(&fs::read(settings.join("car")).unwrap()).unwrap();
    let iphone = fs::read(settings.join("iphone")).ok().map(|key| key.try_into().unwrap());
    let key = fs::read(settings.join("key")).unwrap();
    let paired = fs::read(settings.join("carplay")).ok().and_then(|kept| Iphone::new(&kept));

    let mut chip = Chip::open();
    let certificate = chip.certificate();
    let old = chip.is_old();
    let mut hotspot = Hotspot::new(&country, &password, &id);
    let mut session = Session::new(SignIn::new(&id, &key, paired), certificate.clone());
    let mut bluetooth = Bluetooth::new(iphone);
    let mut car = stand_in.map(|socket| Car::new(Path::new(&socket)));
    // What the iPhone gets once the hotspot is open
    let mut wanted = Vec::new();

    loop {
        hotspot.work();
        if session.work(|data| chip.sign(&sign_in::hashed(data, old))) {
            bluetooth.end();
        }
        if let Some(car) = &mut car {
            car.work(&mut session).unwrap();
        } else {
            while session.picture().is_some() {}
        }

        bluetooth.may_call = hotspot.device().is_some() && session.is_idle();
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
            for next in wanted.drain(..) {
                if next == Next::Hotspot {
                    println!("the iPhone gets the hotspot's details");
                    bluetooth.send(&phone::hotspot(&password));
                } else if session.is_idle() {
                    println!("the iPhone may start CarPlay");
                    bluetooth.send(&phone::start(&password, device, &id));
                    // Linux has it backwards
                    let [a, b, c, d, e, f] = bluetooth.address();
                    let address = [f, e, d, c, b, a].map(|byte| format!("{byte:02X}")).join(":");
                    session.expect(&description::tell(&car_says, device, &address, &id));
                }
            }
        }

        let mut waits = Waits::default();
        bluetooth.wait(&mut waits);
        if let Some(car) = &car {
            car.wait(&mut waits);
        }
        hotspot.wait(&mut waits);
        session.wait(&mut waits);
        waits.wait();
    }
}
