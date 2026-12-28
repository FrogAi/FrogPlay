//! What the car is told and asked in the accessory protocol, where we're its iPhone: who it is, that it has Apple's
//! chip, and what it wants to know from us. What it has for the iPhone itself goes on to it.

use std::collections::BTreeMap;
use std::{mem, slice};

use crate::iap2::{self, Message, SIGNED_IN, parameter, text};
use crate::random;

// The messages' numbers, and what's in them, are from CatPlay and LIVI, which agree on them. Those that the Lexus sends
// and asks for are in docs/lexus.md
const CERTIFICATE: u16 = 0xaa01;
const CERTIFICATE_WANTED: u16 = 0xaa00;
const CHALLENGE: u16 = 0xaa02;
const ID: u16 = 0x4e0c;
const IDENTIFICATION: u16 = 0x1d01;
const IDENTIFICATION_TAKEN: u16 = 0x1d02;
const IDENTIFICATION_WANTED: u16 = 0x1d00;
const POWER: u16 = 0xae01;
const POWER_WANTED: u16 = 0xae00;
const SIGNATURE: u16 = 0xaa03;

// What a certificate has in it when its key is on an elliptic curve (RFC 5480). Only newer chips have such a one, and
// they sign 32 bytes, older ones 20
const CURVE: [u8; 9] = [6, 7, 0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1];

// What the iPhone gets as it comes: that the car wants to hear about calls or the song, or not anymore, and where it is
const CALLS_UNWANTED: u16 = 0x4156;
const CALLS_WANTED: u16 = 0x4154;
const PLACE: u16 = 0xfffb;
const SONG_UNWANTED: u16 = 0x5002;
const SONG_WANTED: u16 = 0x5000;
const FOR_IPHONE: [u16; 5] = [CALLS_WANTED, CALLS_UNWANTED, SONG_WANTED, SONG_UNWANTED, PLACE];
/// What the car gets as it comes: a call, the song, and that it should say where it is, or stop that
pub const FOR_CAR: [u16; 4] = [0x4155, 0x5001, PLACE_WANTED, PLACE_UNWANTED];
const PLACE_UNWANTED: u16 = 0xfffc;
const PLACE_WANTED: u16 = 0xfffa;

// Where its identification lists what it sends and takes
const SENT: u16 = 6;
const TAKEN: u16 = 7;
// And how it knows where it is. The iPhone only hears of its number, its name and the line with the place itself, so
// it asks for nothing else: other lines have how fast the car goes, and its gear
const PLACES: u16 = 22;
const PLACE_PARTS: [u16; 3] = [0, 1, 17];

#[derive(Default)]
pub struct Car {
    // Whether the log has it that the car says more about its place than the iPhone is to know
    is_noted: bool,

    identification: Option<Message>,
    // For the iPhone
    news: Vec<Vec<u8>>,
    // What it wants to hear about, which each iPhone that comes has to know
    wishes: BTreeMap<u16, Vec<u8>>,
}

/// What an iPhone has to know before anything can go on between the car and it
#[derive(Debug, Default, PartialEq)]
pub struct Offer {
    /// The car's messages, and those that it takes
    pub sent: Vec<u16>,
    pub taken: Vec<u16>,

    /// How it knows where it is
    pub places: Option<Vec<u8>>,
}

impl Car {
    /// What it gets for a `message`. `id` is our iPhone's
    pub fn answer(&mut self, message: &Message, id: &str) -> Vec<Vec<u8>> {
        match message.id {
            CERTIFICATE => {
                let is_new = message.parameters.windows(CURVE.len()).any(|bytes| bytes == CURVE);
                let challenge: [u8; 32] = random::bytes();
                let asked;
                if is_new {
                    asked = &challenge[..];
                } else {
                    asked = &challenge[..20];
                }

                return vec![iap2::message(CHALLENGE, &[parameter(0, asked)])];
            }
            IDENTIFICATION => {
                self.identification = Some(message.clone());
                if let Some(places) = self.places() {
                    let there: Vec<_> = (0..32).filter(|id| places.parameter(*id).is_some()).collect();
                    println!("the car says where it is in the parts {there:?}");
                }

                return vec![iap2::message(IDENTIFICATION_TAKEN, &[]), iap2::message(CERTIFICATE_WANTED, &[])];
            }
            // Of all that it asks, the Lexus was content with one number. Ours says that it charges where there's power
            // (chosen)
            POWER_WANTED => return vec![iap2::message(POWER, &[parameter(1, &[1])])],
            // Nobody checks it: a car that isn't one gets nothing here that it couldn't have from the iPhone
            SIGNATURE => {
                println!("the car is signed in");
                let mut answers = vec![iap2::message(SIGNED_IN, &[])];
                if self.lists(TAKEN, ID) {
                    answers.push(iap2::message(ID, &[text(0, id)]));
                }

                return answers;
            }
            number if FOR_IPHONE.contains(&number) => self.keep(message),
            number => println!("the car sent {number:#06x} with {} bytes", message.parameters.len()),
        }

        vec![]
    }

    /// What it has said for the iPhone since the last time. One that `is_new` hears what holds by now
    pub fn news(&mut self, is_new: bool) -> Vec<Vec<u8>> {
        let news = mem::take(&mut self.news);
        if is_new {
            return self.wishes.values().cloned().collect();
        }

        news
    }

    pub fn offer(&self) -> Offer {
        let places = self.places().map(|places| {
            PLACE_PARTS.iter().filter_map(|id| Some(parameter(*id, places.parameter(*id)?))).flatten().collect()
        });

        Offer {
            sent: FOR_IPHONE.into_iter().filter(|id| self.lists(SENT, *id)).collect(),
            taken: FOR_CAR.into_iter().filter(|id| self.lists(TAKEN, *id)).collect(),

            places,
        }
    }

    // A wish holds until the car takes it back
    fn keep(&mut self, message: &Message) {
        if message.id != PLACE {
            println!("the car sent {:#06x} for the iPhone", message.id);
        } else if !is_plain(message) {
            if !mem::replace(&mut self.is_noted, true) {
                println!("the car says more than where it is, which the iPhone doesn't get");
            }
            return;
        }

        let said = iap2::message(message.id, slice::from_ref(&message.parameters));
        match message.id {
            CALLS_UNWANTED => drop(self.wishes.remove(&CALLS_WANTED)),
            CALLS_WANTED | SONG_WANTED => drop(self.wishes.insert(message.id, said.clone())),
            SONG_UNWANTED => drop(self.wishes.remove(&SONG_WANTED)),
            _ => {}
        }
        self.news.push(said);
    }

    fn lists(&self, part: u16, id: u16) -> bool {
        let listed = self.identification.as_ref().and_then(|car| car.parameter(part)).unwrap_or_default();

        listed.as_chunks().0.contains(&id.to_be_bytes())
    }

    fn places(&self) -> Option<Message> {
        let parameters = self.identification.as_ref()?.parameter(PLACES)?.into();

        Some(Message { id: PLACES, parameters })
    }
}

/// The first thing that it's asked
pub fn first() -> Vec<u8> {
    iap2::message(IDENTIFICATION_WANTED, &[])
}

// Whether a message about the car's place has only the line that the iPhone may ask for. Any other could have its speed
fn is_plain(message: &Message) -> bool {
    let line = message.parameter(0).unwrap_or_default();
    let is_one = line.iter().filter(|&&byte| byte == b'$').count() == 1 && parameter(0, line) == message.parameters;

    is_one && line.starts_with(b"$GPGGA")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(car: &mut Car, message: &Message) -> Vec<(u16, usize)> {
        let id = "00000000-0000-4000-8000-000000000001";

        car.answer(message, id).iter().map(|answer| {
            (u16::from_be_bytes([answer[4], answer[5]]), answer.len())
        }).collect()
    }

    fn said(id: u16, parameters: &[Vec<u8>]) -> Message {
        Message { id, parameters: parameters.concat() }
    }

    #[test]
    fn a_new_iphone_hears_what_the_car_still_wants() {
        let mut car = Car::default();
        let ids = |news: Vec<Vec<u8>>| {
            news.iter().map(|news| u16::from_be_bytes([news[4], news[5]])).collect::<Vec<_>>()
        };

        for id in [SONG_WANTED, CALLS_WANTED, CALLS_UNWANTED] {
            assert_eq!(answers(&mut car, &said(id, &[])), []);
        }
        assert_eq!(ids(car.news(false)), [SONG_WANTED, CALLS_WANTED, CALLS_UNWANTED]);
        assert_eq!(ids(car.news(false)), []);
        assert_eq!(ids(car.news(true)), [SONG_WANTED]);

        answers(&mut car, &said(SONG_UNWANTED, &[]));
        assert_eq!(ids(car.news(true)), []);
    }

    #[test]
    fn gets_what_it_asks_for() {
        // The original software's answers to the Lexus have these sizes, by docs/lexus.md
        let mut car = Car::default();
        let wanted = parameter(7, &[0x41, 0x55, 0x4e, 0x0c, 0xae, 1]);
        assert_eq!(answers(&mut car, &said(IDENTIFICATION, &[wanted])), [(0x1d02, 6), (0xaa00, 6)]);
        assert_eq!(answers(&mut car, &said(CERTIFICATE, &[parameter(0, &[0x30; 908])])), [(0xaa02, 30)]);
        assert_eq!(answers(&mut car, &said(CERTIFICATE, &[parameter(0, &CURVE)])), [(0xaa02, 42)]);
        assert_eq!(answers(&mut car, &said(SIGNATURE, &[parameter(0, &[1; 128])])), [(0xaa05, 6), (0x4e0c, 47)]);
        assert_eq!(answers(&mut car, &said(POWER_WANTED, &[])), [(0xae01, 11)]);
        assert_eq!(answers(&mut car, &said(0xae03, &[])), []);

        let mut other = Car::default();
        answers(&mut other, &said(IDENTIFICATION, &[]));
        assert_eq!(answers(&mut other, &said(SIGNATURE, &[])), [(0xaa05, 6)]);
    }

    #[test]
    fn offers_the_iphone_what_the_car_has_but_not_its_speed() {
        let mut car = Car::default();
        let parts = [(0, [0, 2].as_slice()), (1, b"Place\0"), (17, b""), (18, b""), (20, b"")];
        let places = parts.map(|(id, value)| parameter(id, value));
        let sent = [0x50, 0, 0x68, 0, 0xff, 0xfb, 0xae, 3];
        let taken = [0x50, 1, 0xff, 0xfa, 0xff, 0xfc, 0x4e, 0x0c];
        answers(&mut car, &said(
            IDENTIFICATION, &[parameter(6, &sent), parameter(7, &taken), parameter(22, &places.concat())]));

        assert_eq!(car.offer(), Offer {
            sent: vec![0x5000, 0xfffb], taken: vec![0x5001, 0xfffa, 0xfffc], places: Some(places[..3].concat()) });
        assert_eq!(Car::default().offer(), Offer::default());

        // A car may have its lines in one parameter, or one in each (xcertplay)
        let lines = [
            (vec!["$GPGGA,1"], 1), (vec!["$GPRMC,1"], 0), (vec!["$GPGGA,1\r\n$PASCD,1"], 0),
            (vec!["$GPGGA,1", "$PASCD,1"], 0)];
        for (lines, count) in lines {
            answers(&mut car, &said(PLACE, &lines.into_iter().map(|line| text(0, line)).collect::<Vec<_>>()));
            assert_eq!(car.news(false).len(), count);
        }
    }
}
