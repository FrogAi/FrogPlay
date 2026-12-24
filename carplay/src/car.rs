//! What the car is told and asked in the accessory protocol, where we're its iPhone: who it is, that it has Apple's
//! chip, and what it wants to know from us.

use aws_lc_rs::rand;

use crate::iap2::{self, Message, parameter, text};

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
const SIGNED_IN: u16 = 0xaa05;

// What a certificate has in it when its key is on an elliptic curve (RFC 5480). Only newer chips have such a one, and
// they sign 32 bytes, older ones 20
const CURVE: [u8; 9] = [6, 7, 0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1];

#[derive(Default)]
pub struct Car {
    wants_id: bool,
}

impl Car {
    /// What it gets for a `message`. `id` is our iPhone's
    pub fn answer(&mut self, message: &Message, id: &str) -> Vec<Vec<u8>> {
        match message.id {
            CERTIFICATE => {
                let is_new = message.parameters.windows(CURVE.len()).any(|bytes| bytes == CURVE);
                let mut challenge = [0; 32];
                rand::fill(&mut challenge).unwrap();
                let mut asked = challenge.as_slice();
                if !is_new {
                    asked = &challenge[..20];
                }

                return vec![iap2::message(CHALLENGE, &[parameter(0, asked)])];
            }
            IDENTIFICATION => {
                // The numbers of all messages that it wants from us
                let wanted = message.parameter(7).unwrap_or_default();
                self.wants_id = wanted.as_chunks().0.contains(&ID.to_be_bytes());

                return vec![iap2::message(IDENTIFICATION_TAKEN, &[]), iap2::message(CERTIFICATE_WANTED, &[])];
            }
            // Of all that it asks, the Lexus was content with one number. Ours says that it charges where there's power
            // (chosen)
            POWER_WANTED => return vec![iap2::message(POWER, &[parameter(1, &[1])])],
            // Nobody checks it: a car that isn't one gets nothing here that it couldn't have from the iPhone
            SIGNATURE => {
                println!("the car is signed in");
                let mut answers = vec![iap2::message(SIGNED_IN, &[])];
                if self.wants_id {
                    answers.push(iap2::message(ID, &[text(0, id)]));
                }

                return answers;
            }
            number => println!("the car sent {number:#06x} with {} bytes", message.parameters.len()),
        }

        vec![]
    }
}

/// The first thing that it's asked
pub fn first() -> Vec<u8> {
    iap2::message(IDENTIFICATION_WANTED, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(id: u16, parameters: &[Vec<u8>]) -> Message {
        Message { id, parameters: parameters.concat() }
    }

    fn answers(car: &mut Car, message: &Message) -> Vec<(u16, usize)> {
        let id = "00000000-0000-4000-8000-000000000001";

        car.answer(message, id).iter().map(|answer| {
            (u16::from_be_bytes([answer[4], answer[5]]), answer.len())
        }).collect()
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
}
