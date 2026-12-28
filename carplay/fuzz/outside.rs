//! Fuzzes what reads bytes from the car, from an iPhone, from anyone near over Bluetooth, from any device on the
//! hotspot or at home, and from a web server, with cargo-fuzz: nothing fails on any input, no answer is longer than the
//! other end takes, a message is the same whatever pieces it came in, and nobody is signed in by chance.

#![no_main]
// Only a part of each is used here
#![allow(dead_code)]

#[path = "../src/accessory.rs"]
mod accessory;
#[path = "../src/addresses.rs"]
mod addresses;
#[path = "../src/car.rs"]
mod car;
#[path = "../src/fetch.rs"]
mod fetch;
#[path = "../src/iap2.rs"]
mod iap2;
#[path = "../src/line.rs"]
mod line;
#[path = "../src/linux.rs"]
mod linux;
#[path = "../src/modes.rs"]
mod modes;
#[path = "../src/names.rs"]
mod names;
#[path = "../src/opus.rs"]
mod opus;
#[path = "../src/pairing.rs"]
mod pairing;
#[path = "../src/password.rs"]
mod password;
#[path = "../src/plist.rs"]
mod plist;
#[path = "../src/random.rs"]
mod random;
#[path = "../src/requests.rs"]
mod requests;
#[path = "../src/screen.rs"]
mod screen;
#[path = "../src/secrecy.rs"]
mod secrecy;
#[path = "../src/services.rs"]
mod services;
#[path = "../src/sign_in.rs"]
mod sign_in;
#[path = "../src/sound.rs"]
mod sound;
#[path = "../src/states.rs"]
mod states;
#[path = "../src/timings.rs"]
mod timings;

use std::io::Write;
use std::net::{Ipv4Addr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

use libfuzzer_sys::fuzz_target;

use addresses::Addresses;
use car::Car;
use iap2::Link;
use modes::Modes;
use screen::Screen;
use secrecy::{Cipher, KEY, Pieces};
use sign_in::{Iphone, SignIn, Steps};
use sound::{Format, Sound};

// The messages in `data`, given to a link in pieces of `size`, unless something in it ends the link
fn messages(data: &[u8], size: usize) -> Option<Vec<(u16, Vec<u8>)>> {
    let now = Instant::now();
    let mut car = Car::default();
    let mut link = Link::new(now);

    let mut messages = Vec::new();
    for piece in data.chunks(size) {
        for message in link.receive(now, piece).ok()? {
            car.answer(&message, "");
            car.news(true);
            car.offer();
            message.parameter(0);
            link.send(&[1; 100]);
            messages.push((message.id, message.parameters));
        }
        link.outgoing();
    }

    Some(messages)
}

fuzz_target!(|data: &[u8]| {
    let Some((&first, data)) = data.split_first() else {
        return;
    };

    // The least that Bluetooth allows, and more
    let longest = 48 + usize::from(first);
    assert!(services::answer(data, longest).len() <= longest);
    services::channel(data);

    // Two requests, since the first one's answer changes what the second one gets
    let mut addresses = Addresses::default();
    for request in data.chunks(300) {
        addresses.answer(request);
    }
    addresses::given([first; 4], data);
    if let Ok(head) = fetch::head(&mut &*data) {
        let _ = fetch::moved(&head);
        fetch::time(&head);
    }
    names::asked(data, &names::dongle());
    names::car_port(data);

    let mut asked = data.to_vec();
    while let Ok(Some(_)) = requests::take(&mut asked) {}
    let mut parts = data.to_vec();
    while let Ok(Some(_)) = accessory::take(&mut parts) {}
    modes::hide_page(data);
    if let Some(value) = plist::read(data) {
        modes::has(&value);
        modes::wants_screen(&value);
        Modes::new(&value).change(&value);

        // What we write we can read
        let written = plist::write(&value);
        assert_eq!(plist::read(&written).map(|value| plist::write(&value)), Some(written));
    }
    // None of them opens without the key
    assert!(Pieces::asked(&[1; KEY]).open(&mut data.to_vec()).unwrap_or_default().is_empty());

    let mut screen = Screen::new(&[1; KEY], 1);
    TcpStream::connect((Ipv4Addr::LOCALHOST, screen.port())).unwrap().write_all(data).unwrap();
    while screen.work(Ipv4Addr::LOCALHOST.into()).is_ok() {
        while let Some(packet) = screen.take() {
            screen::time(&packet);
        }
    }

    // Music and speech from an iPhone that has the key, and what comes again when it's asked for, from anyone
    for music in [Some(9), None] {
        let mut sound = Sound::new(&[1; KEY], 1, Ipv4Addr::LOCALHOST.into(), music, Duration::ZERO, false);
        let mut cipher = Cipher::new(secrecy::stream_key(&[1; KEY], 1), [0; 8]);
        let iphone = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        for (number, part) in data.chunks(400).cycle().take(22).enumerate() {
            let mut part = part.to_vec();
            cipher.seal(&[0; 8], &mut part);
            let packet = [&[0, 0, 0, number as u8], [0; 8].as_slice(), &part, &(number as u64).to_le_bytes()].concat();
            let packets = [packet.as_slice(), &[&[0x80, 0xd6], data].concat()];
            for (port, packet) in sound.ports().into_iter().zip(packets) {
                iphone.send_to(packet, (Ipv4Addr::LOCALHOST, port)).unwrap();
            }
            sound.work();
        }
        while sound.take(1024, Format::MUSIC, Instant::now()).is_some() {}
    }

    let mut sign_in = SignIn::new("", &[1; KEY], Iphone::new(&[2; KEY + 1]));
    let mut steps = Steps::new(true);
    for message in data.chunks(200) {
        assert_eq!(sign_in.check(&mut steps, message).1, None);
        sign_in.pair(&mut steps, message);
    }
    sign_in::proof(data, &[3; 10], |signed| signed.to_vec());

    assert_eq!(messages(data, 1), messages(data, 1 + usize::from(first)));

    // Otherwise they'd grow with every input
    timings::line();
});
