//! Our software on the dongle. It's an iPhone at the car's cable and opens a CarPlay session with the car there. It
//! opens the hotspot, pairs with the real iPhone, calls it, signs in with it over Bluetooth, and has it come to our
//! CarPlay on the hotspot. What the iPhone shows and plays there goes on to the car, and what the car's microphone
//! hears and its buttons do goes to the iPhone. Its first argument is the name of the flash's part with the settings,
//! which has the `country` from the install. The other names are what the iPhone gave when it paired, `iphone` over
//! Bluetooth and `carplay` for CarPlay, and what the dongle makes up at its first start: `id` and `key`, which our
//! CarPlay pairs with, the hotspot's `password`, and `serial`, the number that the car knows our iPhone by. Without
//! `iphone`, or once that one has forgotten the dongle, one may pair. With `home`, the home Wi-Fi's key and name, it
//! looks there for an update while no car is there. What our page shows and changes is in there too (settings.rs).
//! `init` gives our version as `VERSION`. The second argument, where there is one, names a file with the accessory
//! protocol of a program that stands in for the car, in place of the cable. With the one argument `update` it's the
//! program that updater.rs starts.

mod accessory;
mod addresses;
mod apple_chip;
mod bluetooth;
mod cable;
mod car;
mod clock;
mod clock_chip;
// `init` uses the rest
#[allow(dead_code)]
mod copies;
mod description;
mod display;
mod dongle;
#[cfg(test)]
mod drive;
mod drivers;
mod fetch;
mod flash;
mod h264;
mod home;
mod hotspot;
mod iap2;
mod invite;
mod line;
mod linux;
mod microphone;
mod modes;
mod names;
mod networks;
mod opus;
mod page;
mod pairing;
mod password;
mod phone;
mod plist;
mod pose;
mod random;
mod requests;
mod screen;
mod secrecy;
mod services;
mod settings;
mod sign_in;
mod signal;
mod sound;
mod speaker;
mod states;
mod storage;
mod streams;
mod timings;
mod touchpad;
mod turn;
mod update;
mod updater;
mod usb;
mod wired;
mod wireless;

use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::process;
use std::thread;
use std::time::{Duration, Instant};

use apple_chip::Chip;
use bluetooth::Bluetooth;
use clock_chip::ClockChip;
use dongle::Port;
use flash::Part;
use hotspot::Hotspot;
use linux::Waits;
use phone::Next;
use settings::{BLUETOOTH, CARPLAY, Settings};
use sign_in::{Iphone, SignIn};
use storage::Storage;
use turn::Turn;
use updater::Updater;
use wireless::Session;

// How long no car has asked for CarPlay before it looks for an update (chosen)
const ALONE: Duration = Duration::from_secs(60);
// The watchdog waits for 16 seconds at most (chosen)
const FEED: Duration = Duration::from_secs(5);
// The icon's sizes, which are the Lexus's own
const ICONS: [i64; 3] = [120, 180, 256];
// From how long on a pass of the main loop gets a line in the log, if none since the last timings took longer, and how
// often those come (chosen)
const LONG: Duration = Duration::from_millis(30);
const MINUTE: Duration = Duration::from_secs(60);

fn main() {
    if env::args().nth(1).as_deref() == Some("update") {
        if let Err(error) = updater::run() {
            println!("no update: {error}");
            process::exit(1);
        }
        return;
    }

    let mut storage = Storage::open(Part::open(&env::args().nth(1).unwrap())).unwrap();
    // Only the first start waits for these
    storage.fill("id", || random::uuid().into());
    storage.fill("key", || random::bytes::<32>().into());
    storage.fill("password", || random::digits::<12>().into());
    storage.fill("serial", || random::digits::<20>().into());
    let [country, id, password, serial] = ["country", "id", "password", "serial"].map(|name| {
        let setting = storage.get(name).unwrap_or_else(|| panic!("the storage has no {name}"));
        String::from_utf8(setting.into()).unwrap()
    });
    let version = env::var("VERSION").ok().and_then(|version| version.parse().ok());
    let mut settings = Settings::new(&storage, "/files/page/stamps".into(), version);
    let stand_in = env::args().nth(2);
    networks::use_addresses_at_once();
    // First of all, since a car asks at once. A stand-in may have the same port, so there's no iPhone on it then
    let turns = stand_in.is_none().then(|| cable::run(Port::find(), &serial));
    random::prepare();

    // Bluetooth is only there with its drivers. The car's answers don't wait for them
    let drivers = thread::spawn(|| drivers::load("/files/modules"));
    let mut chip = Chip::open();
    let certificate = chip.certificate();
    let icons = ICONS.map(|size| (size, fs::read(format!("/files/page/icon-{size}.png")).unwrap()));
    let old = chip.is_old();
    let mut hotspot = Some(Hotspot::new(&country, &password, &id));
    let sign_in = SignIn::new(&id, storage.get("key").unwrap(), storage.get(CARPLAY).and_then(Iphone::new));
    let mut session = Session::new(sign_in, certificate.clone());
    drivers.join().unwrap();
    let mut bluetooth = Bluetooth::new(storage.get(BLUETOOTH).map(|key| key.try_into().unwrap()));
    let mut turn = stand_in.map(|name| {
        let file = File::options().read(true).write(true).custom_flags(linux::NONBLOCK).open(name).unwrap();
        Turn::new(file, &id, false)
    });

    // The cable has its iPhone already
    let mut ready = false;
    let mut with_proof = false;

    let mut feed = Instant::now();
    // When it looks for an update, once after each start and after each car
    let mut look = Some(Instant::now() + ALONE);
    // The longest pass since the log's last timings
    let mut longest = LONG;
    let mut say = Instant::now() + MINUTE;
    // While it's there the hotspot isn't
    let mut updater: Option<Updater> = None;
    // What the iPhone gets once the hotspot is open
    let mut wanted = Vec::new();
    let mut watchdog = File::options().write(true).open("/dev/watchdog").unwrap();

    loop {
        let begin = Instant::now();
        if let Some(hotspot) = &mut hotspot {
            hotspot.work();
            if let Some(address) = hotspot.gone() && session.leave(address) {
                bluetooth.end();
            }
        }
        let device = hotspot.as_ref().and_then(Hotspot::device);
        let describe = || {
            let (car, claims) = turn.as_ref()?.car()?;
            let address = bluetooth.address().map(|byte| format!("{byte:02X}")).join(":");

            Some(plist::write(&description::tell(
                car, claims, device?, &address, &id, &icons, settings.has_full_access)))
        };
        if session.work(|data| chip.sign(&sign_in::hashed(data, old)), describe) {
            bluetooth.end();
        }
        let with_iphone = begin.elapsed();

        if turn.is_none() && let Some((cable, _)) = turns.as_ref().and_then(linux::accepted) {
            turn = Some(Turn::new(cable, &id, with_proof));
            // One that came without a car is none that this car has heard of
            session.end();
        }
        if let Some(current) = &mut turn && let Err(error) = current.work(&mut session, &mut settings) {
            println!("{}: {error}", states::TURN_ENDS);
            with_proof = current.next_with_proof();
            turn = None;
            session.end();
            bluetooth.end();
            look = Some(Instant::now() + ALONE);
            say = Instant::now();
        }
        let with_car = begin.elapsed() - with_iphone;

        // Without a car there's nothing to come for
        bluetooth.may_call = turn.is_some() && device.is_some() && session.is_idle();
        bluetooth.listen(session.needs_bluetooth());
        if !session.needs_bluetooth() && bluetooth.is_connected() {
            println!("Bluetooth ends");
            bluetooth.end();
        }

        let mut messages: Vec<_> = bluetooth.work().into_iter().map(|message| (false, message)).collect();
        messages.extend(session.messages().into_iter().map(|message| (true, message)));
        for (inside, message) in messages {
            if let Some(time) = phone::time(&message) {
                // So that the log tells which drive this is
                println!("the iPhone's time: {time:?}");
                settings.now = Some((time, Instant::now()));
            }
            if inside {
                println!("inside CarPlay the iPhone sends message {:#06x}", message.id);
            }
            // An iPhone that's told of the car's place over Bluetooth may refuse to hear of it from inside (DiPlay)
            let offer = turn.as_ref().filter(|_| inside).map(Turn::offer).unwrap_or_default();
            let sign = |challenge: &[u8]| chip.sign(challenge);
            match phone::answer(&message, bluetooth.address(), &offer, &certificate, sign) {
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
                    } else if let Some(device) = device {
                        session.send(&phone::start(&password, device, &id));
                    }
                }
                next => wanted.push(next),
            }
        }

        if !bluetooth.is_connected() {
            wanted.clear();
        } else if let Some(device) = device {
            // The iPhone hears about this car first of all, so it only comes once the car has said it. Without a car it
            // stays on the Wi-Fi that it has
            let is_known = turn.as_ref().is_some_and(|turn| turn.car().is_some());
            for next in wanted.extract_if(.., |next| is_known || turn.is_some() && *next == Next::Hotspot) {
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

        if let Some(key) = bluetooth.paired() {
            storage.set(BLUETOOTH, &key);
        }
        if let Some(kept) = session.paired() {
            storage.set(CARPLAY, &kept);
        }
        if !ready && bluetooth.is_ready() && device.is_some() {
            println!("{}", states::READY);
            ready = true;
        }
        let ended = updater.as_mut().and_then(Updater::ended);
        if updater.is_some() && (turn.is_some() || ended.is_some()) {
            // It lets go of the Wi-Fi first
            updater = None;
            settings.looked = updater::looked().or(settings.looked);
            // With a car there the new version waits for the next start
            settings.wants_restart |= turn.is_none() && ended == Some(true);
            hotspot = Some(Hotspot::new(&country, &password, &id));
        }
        if turn.is_none() && settings.has_updates && let Some(home) = &settings.home
            && look.is_some_and(|look| look <= Instant::now()) {
            look = None;
            hotspot = None;
            updater = Some(Updater::new(&country, home));
        }
        settings.keep(&mut storage);
        if settings.wants_restart {
            // `init` does it, once it has written down what this session said
            ClockChip::open().plan_restart();
            return;
        }
        if feed <= Instant::now() {
            watchdog.write_all(&[0]).unwrap();
            feed = Instant::now() + FEED;
        }

        let took = begin.elapsed();
        if !session.is_idle() {
            timings::note("pass", took.as_secs_f64() * 1000.0);
            if took > longest {
                let [all, iphone, car] = [took, with_iphone, with_car].map(|time| time.as_millis());
                println!("a pass took {all} ms, {iphone} of them with the iPhone and {car} with the car");
                longest = took;
            }
        }
        if say <= Instant::now() {
            if let Some(line) = timings::line() {
                println!("{line}");
                if let Some(signal) = hotspot.as_ref().and_then(|hotspot| hotspot.signal(session.address()?)) {
                    println!("the iPhone on the hotspot: {signal}");
                }
            }
            longest = LONG;
            say = Instant::now() + MINUTE;
        }

        let mut waits = Waits::default();
        waits.until(feed);
        bluetooth.wait(&mut waits);
        if let Some(hotspot) = &hotspot {
            hotspot.wait(&mut waits);
        }
        session.wait(&mut waits);
        if let Some(turn) = &turn {
            turn.wait(&mut waits);
        } else if let Some(turns) = &turns {
            waits.readable(turns);
        }
        waits.wait();
    }
}
