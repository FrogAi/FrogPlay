//! How well the dongle hears its iPhone over Wi-Fi, for the log. Linux tells it in its generic messages, by its
//! genetlink.h and nl80211.h.

use std::fs::File;
use std::io::Write;

use crate::addresses::DEVICE;
use crate::linux::{self, Kind};
use crate::networks::{self, find, part};

// What's sent is a question
const ASKED: u16 = 1;

// The one that knows the number of every kind of messages, and what it's asked
const KIND: u8 = 3;
const KINDS: u16 = 16;
const KIND_NAME: u16 = 2;
const KIND_NUMBER: u16 = 1;

// About a device on a network
const DEVICE_ADDRESS: u16 = 6;
const DEVICE_KNOWN: u16 = 21;
const DEVICES: u8 = 17;
const NETWORK: u16 = 3;

// What's known of it: how strong it came in lately, and how fast packets go each way
const SIGNAL: u16 = 13;
const SPEED: u16 = 5;
const SPEED_FROM_IT: u16 = 14;
const SPEED_TO_IT: u16 = 8;

// The bytes of these messages before their parts
const HEAD: usize = 4;

/// About the `device` with that address on the network with that `number`, if it's there
pub fn ask(number: u32, device: &[u8; DEVICE]) -> Option<String> {
    let mut linux = linux::open_at(Kind::Radio, &[&[16], [0; 11].as_slice()].concat());

    let said = answer(&mut linux, KINDS, KIND, &part(KIND_NAME, b"nl80211\0"))?;
    let (_, body) = *networks::each(&said).ok()?.first()?;
    let kind = u16::from_ne_bytes(find(&body[HEAD..], KIND_NUMBER)?.try_into().ok()?);

    let which = [part(NETWORK, &number.to_ne_bytes()), part(DEVICE_ADDRESS, device)].concat();
    told(&answer(&mut linux, kind, DEVICES, &which)?)
}

// Linux has it ready as soon as it's asked
fn answer(linux: &mut File, kind: u16, what: u8, parts: &[u8]) -> Option<Vec<u8>> {
    linux.write_all(&networks::message(kind, ASKED, &[&[what, 1, 0, 0], parts].concat())).ok()?;

    linux::read(linux).ok()?
}

// What the log says of the device in Linux's `answer`, where a speed is 0 as long as nothing went that way
fn told(answer: &[u8]) -> Option<String> {
    let (_, body) = *networks::each(answer).ok()?.first()?;
    let device = find(&body[HEAD..], DEVICE_KNOWN)?;

    let signal = find(device, SIGNAL)?[0] as i8;
    let [to_it, from_it] = [SPEED_TO_IT, SPEED_FROM_IT].map(|way| {
        let speed = find(device, way).and_then(|way| find(way, SPEED)?.first_chunk().copied());
        // Linux counts in steps of 0.1 Mbit/s
        u32::from_ne_bytes(speed.unwrap_or_default()) / 10
    });
    Some(format!("{signal} dBm, {to_it} Mbit/s to it and {from_it} from it"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_with_its_signal() {
        let device = |parts: &[Vec<u8>]| {
            let body = [vec![19, 1, 0, 0], part(NETWORK, &7u32.to_ne_bytes()), part(DEVICE_KNOWN, &parts.concat())];
            told(&networks::message(40, 0, &body.concat()))
        };
        let speed = |way, speed: u32| part(way, &[part(1, &[0, 0]), part(SPEED, &speed.to_ne_bytes())].concat());
        let signal = part(SIGNAL, &[-45i8 as u8]);

        assert_eq!(
            device(&[speed(SPEED_TO_IT, 4333), signal.clone(), speed(SPEED_FROM_IT, 3900)]).unwrap(),
            "-45 dBm, 433 Mbit/s to it and 390 from it");
        // One that has just joined
        assert_eq!(device(&[signal]).unwrap(), "-45 dBm, 0 Mbit/s to it and 0 from it");
    }
}
