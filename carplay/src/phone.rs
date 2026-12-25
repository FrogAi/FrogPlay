//! What the iPhone is told in the accessory protocol: who we are, the hotspot, and where our CarPlay is.

use crate::addresses::DONGLE;
use crate::car::Offer;
use crate::hotspot;
use crate::iap2::{self, Message, SIGNED_IN, parameter, text};
use crate::names::{PORT, VERSION};
use crate::pairing::{ADDRESS, NAME};

// The messages' numbers, and what's in them, are from CatPlay, LIVI and xcertplay, which agree on them
const CERTIFICATE: u16 = 0xaa01;
const CERTIFICATE_WANTED: u16 = 0xaa00;
const CHALLENGE: u16 = 0xaa02;
const HOTSPOT: u16 = 0x5703;
const HOTSPOT_WANTED: u16 = 0x5702;
const IDENTIFICATION: u16 = 0x1d01;
const IDENTIFICATION_REFUSED: u16 = 0x1d03;
const IDENTIFICATION_WANTED: u16 = 0x1d00;
const SIGNATURE: u16 = 0xaa03;
const SIGNATURE_REFUSED: u16 = 0xaa04;
const START: u16 = 0x4301;
const START_POSSIBLE: u16 = 0x4300;
const TIME: u16 = 0x4e0b;

// All that wireless CarPlay needs, as mhi2 has it: we send the hotspot's details, with CarPlay's start and alone
const SENT: [u16; 2] = [START, HOTSPOT];
// And the iPhone sends whether CarPlay can start, its name, language, time and ID, whether it does CarPlay without a
// cable, its addresses, and its question for the hotspot's details
const TAKEN: [u16; 8] = [START_POSSIBLE, 0x4e09, 0x4e0a, TIME, 0x4e0c, 0x4e0d, 0x4e0e, HOTSPOT_WANTED];

// WPA2, as in radio/hostapd.conf
const ENCRYPTION: [u8; 1] = [2];

#[derive(Debug, PartialEq)]
pub enum Next {
    /// The iPhone wants the hotspot's details
    Hotspot,
    Nothing,
    Send(Vec<u8>),
    SignedIn,
    /// CarPlay can start
    Start,
}

/// What a `message` from the iPhone calls for. `address` is this dongle's, `offer` is what the car has for it, and
/// `sign` has the Apple chip do it
pub fn answer(
    message: &Message, address: [u8; ADDRESS], offer: &Offer, certificate: &[u8],
    sign: impl FnOnce(&[u8]) -> Vec<u8>) -> Next {
    match message.id {
        CERTIFICATE_WANTED => return Next::Send(iap2::message(CERTIFICATE, &[parameter(0, certificate)])),
        CHALLENGE => {
            if let Some(challenge) = message.parameter(0) {
                return Next::Send(iap2::message(SIGNATURE, &[parameter(0, &sign(challenge))]));
            }
        }
        HOTSPOT_WANTED => return Next::Hotspot,
        // It names the parts that it didn't like, which are ours
        IDENTIFICATION_REFUSED => println!("the iPhone refused what we are: {:02x?}", message.parameters),
        IDENTIFICATION_WANTED => return Next::Send(iap2::message(IDENTIFICATION, &identification(address, offer))),
        SIGNATURE_REFUSED => println!("the iPhone refused the signature"),
        SIGNED_IN => return Next::SignedIn,
        START_POSSIBLE => {
            // Its second part is about CarPlay without a cable, and begins with whether that can start
            let wireless = message.parameter(1).map(|parameters| Message { id: 0, parameters: parameters.to_vec() });
            if wireless.is_some_and(|wireless| wireless.parameter(0) == Some(&[1])) {
                return Next::Start;
            }
            println!("the iPhone can't start CarPlay");
        }
        id => println!("the iPhone sent {id:#06x} with {} bytes", message.parameters.len()),
    }

    Next::Nothing
}

/// How the iPhone gets on the hotspot
pub fn hotspot(password: &str) -> Vec<u8> {
    let channel = parameter(4, &[hotspot::channel()]);

    iap2::message(HOTSPOT, &[text(1, NAME), text(2, password), parameter(3, &ENCRYPTION), channel])
}

/// Has the iPhone come to our CarPlay by itself: the hotspot's details again, and what our name says there too
pub fn start(password: &str, device: &str, id: &str) -> Vec<u8> {
    let hotspot = [
        text(0, NAME), text(1, password), parameter(2, &[hotspot::channel()]), text(3, &DONGLE.to_string()),
        parameter(4, &ENCRYPTION)];
    let port = u32::from(PORT).to_be_bytes();

    iap2::message(
        START, &[parameter(1, &hotspot.concat()), parameter(2, &port), text(3, device), text(4, id), text(5, VERSION)])
}

/// The iPhone's time, if that's what the `message` says: the seconds since 1970, and how many more it is there
pub fn time(message: &Message) -> Option<[i64; 2]> {
    if message.id != TIME {
        return None;
    }

    let seconds = u64::from_be_bytes(message.parameter(0)?.try_into().ok()?);
    let ahead = i16::from_be_bytes(message.parameter(1)?.try_into().ok()?);
    Some([seconds as i64, i64::from(ahead) * 60])
}

fn identification(mut address: [u8; ADDRESS], offer: &Offer) -> Vec<Vec<u8>> {
    // Linux has it backwards
    address.reverse();
    let bluetooth = [parameter(0, &[0, 0]), text(1, "Bluetooth"), parameter(2, &[]), parameter(3, &address)];
    // Its name has to be the hotspot's. A fifth part would claim the CarPlay that fills all of a car's screens
    let carplay = [parameter(0, &[0, 1]), text(1, NAME), parameter(2, &[]), parameter(4, &[])];

    let mut parts = vec![
        text(0, NAME),
        // Model, maker, number and versions
        text(1, "U2-Air"),
        text(2, NAME),
        text(3, &address.map(|byte| format!("{byte:02x}")).concat()),
        text(4, env!("CARGO_PKG_VERSION")),
        text(5, "1"),
        numbers(6, &[SENT.as_slice(), &offer.sent].concat()),
        numbers(7, &[TAKEN.as_slice(), &offer.taken].concat()),
        // It gives the iPhone no power, and takes none from it
        parameter(8, &[0]),
        parameter(9, &[0, 0]),
        // The language now, and the only one there is
        text(12, "en"),
        text(13, "en"),
        parameter(17, &bluetooth.concat()),
    ];
    parts.extend(offer.places.as_ref().map(|places| parameter(22, places)));
    parts.push(parameter(24, &carplay.concat()));

    parts
}

fn numbers(id: u16, values: &[u16]) -> Vec<u8> {
    parameter(id, &values.iter().flat_map(|value| value.to_be_bytes()).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKWARDS: [u8; ADDRESS] = [6, 5, 4, 3, 2, 1];
    // On 2026-12-24, in Greenwich
    const NOON: u64 = 1_798_113_600;

    fn asked(id: u16, parameters: Vec<u8>) -> Next {
        let offer = Offer { sent: vec![0x5000], taken: vec![0x5001], places: Some(vec![5]) };

        answer(&Message { id, parameters }, BACKWARDS, &offer, &[7; 3], |challenge| [challenge, challenge].concat())
    }

    #[test]
    fn has_the_challenge_signed() {
        assert_eq!(
            asked(CHALLENGE, vec![0, 6, 0, 0, 8, 9]),
            Next::Send(vec![0x40, 0x40, 0, 14, 0xaa, 3, 0, 8, 0, 0, 8, 9, 8, 9]));
        assert_eq!(asked(CHALLENGE, vec![]), Next::Nothing);
    }

    #[test]
    fn says_what_it_is() {
        let Next::Send(data) = asked(IDENTIFICATION_WANTED, vec![]) else {
            panic!("it said nothing");
        };
        let said = Message { id: IDENTIFICATION, parameters: data[6..].to_vec() };

        // The address, the right way round
        let bluetooth = Message { id: 0, parameters: said.parameter(17).unwrap().to_vec() };
        assert_eq!(bluetooth.parameter(3), Some([1, 2, 3, 4, 5, 6].as_slice()));
        assert_eq!(said.parameter(3), Some(b"010203040506\0".as_slice()));

        // CarPlay without a cable, and not the kind for all of a car's screens
        let carplay = Message { id: 0, parameters: said.parameter(24).unwrap().to_vec() };
        assert_eq!((carplay.parameter(4), carplay.parameter(5)), (Some([].as_slice()), None));

        // And what the car has for it
        assert_eq!(said.parameter(6), Some([0x43, 1, 0x57, 3, 0x50, 0].as_slice()));
        assert!(said.parameter(7).unwrap().ends_with(&[0x57, 2, 0x50, 1]));
        assert_eq!(said.parameter(22), Some([5].as_slice()));
    }

    #[test]
    fn knows_the_iphones_time() {
        // Five hours behind Greenwich
        let parameters =
            [parameter(0, &NOON.to_be_bytes()), parameter(1, &(-300i16).to_be_bytes()), parameter(2, &[0])].concat();

        assert_eq!(time(&Message { id: TIME, parameters }), Some([NOON as i64, -18000]));
        assert_eq!(time(&Message { id: TIME, parameters: vec![] }), None);
    }

    #[test]
    fn only_starts_when_the_iphone_can() {
        // With a cable it can, and without one it depends
        let cable = parameter(0, &parameter(0, &[1]));
        let with = |can| [cable.clone(), parameter(1, &parameter(0, &[can]))].concat();

        assert_eq!(asked(START_POSSIBLE, with(1)), Next::Start);
        assert_eq!(asked(START_POSSIBLE, with(0)), Next::Nothing);
        assert_eq!(asked(START_POSSIBLE, cable.clone()), Next::Nothing);
    }

    #[test]
    fn sends_the_certificate() {
        assert_eq!(
            asked(CERTIFICATE_WANTED, vec![]), Next::Send(vec![0x40, 0x40, 0, 13, 0xaa, 1, 0, 7, 0, 0, 7, 7, 7]));
    }
}
