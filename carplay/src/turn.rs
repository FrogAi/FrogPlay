//! One turn of the car as our device, from the swap on: the accessory protocol over the cable, the network that comes
//! with it, and CarPlay once the car has asked for it.

use std::fs::File;
use std::io::{self, Write};
use std::net::SocketAddrV6;
use std::time::Instant;

use crate::car::{self, Car, Offer};
use crate::iap2::{self, Link};
use crate::invite::Invite;
use crate::linux::{self, Waits};
use crate::networks::CarNetwork;
use crate::plist::Value;
use crate::settings::Settings;
use crate::wired::Session;
use crate::wireless;

pub struct Turn {
    // Whether an iPhone is there that knows what the car wants
    is_heard: bool,
    // Whether the car wants its chip's proof before it lets us in
    with_proof: bool,

    accessory: Link,
    // Where the car's half of the accessory protocol comes from. It ends when the car is gone
    cable: File,
    car: Car,
    // What our iPhone's device is called: its address and its ID
    device: String,
    id: String,
    // With our own address on the car's network
    invite: Option<(Invite, SocketAddrV6)>,
    network: CarNetwork,
    session: Option<Session>,
}

impl Turn {
    /// `with_proof` is the way in that it begins with
    pub fn new(cable: File, id: &str, with_proof: bool) -> Self {
        let mut accessory = Link::iphone(Instant::now());
        accessory.send(&car::first());

        Self {
            is_heard: false,
            with_proof,

            accessory,
            cable,
            car: Car::default(),
            device: device(id),
            id: id.into(),
            invite: None,
            network: CarNetwork::new(),
            session: None,
        }
    }

    /// What the car says about itself, once it has, and what it has a hold on now
    pub fn car(&self) -> Option<(&Value, &[Value])> {
        self.session.as_ref()?.car()
    }

    /// Whether the next turn begins with the chip's proof. When this one's CarPlay never began, it takes the other way
    pub fn next_with_proof(&self) -> bool {
        self.with_proof != self.session.as_ref().is_some_and(|session| !session.has_begun())
    }

    /// What the iPhone has to know before anything can go on between the car and it
    pub fn offer(&self) -> Offer {
        self.car.offer()
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.cable);
        match &self.invite {
            Some((invite, _)) => invite.wait(waits),
            // What else there is to say about networks doesn't matter
            None => self.network.wait(waits),
        }
        if let Some(session) = &self.session {
            session.wait(waits);
        }
    }

    /// Does all that can be done without waiting. After an error the turn is over
    pub fn work(&mut self, iphone: &mut wireless::Session, settings: &mut Settings) -> io::Result<()> {
        while let Some(data) = linux::read(&mut self.cable)? {
            for message in self.accessory.receive(Instant::now(), &data).map_err(io::Error::other)? {
                for answer in self.car.answer(&message, &self.id) {
                    self.accessory.send(&answer);
                }
            }
        }

        let is_there = iphone.is_signed_in();
        let news = self.car.news(is_there && !self.is_heard);
        self.is_heard = is_there;
        if is_there {
            news.iter().for_each(|message| iphone.send(message));
        }
        for message in iphone.for_car() {
            self.accessory.send(&iap2::message(message.id, &[message.parameters]));
        }
        for packet in self.accessory.outgoing() {
            self.cable.write_all(&packet)?;
        }

        if self.invite.is_none() && let Some((number, here)) = self.network.work()? {
            println!("the car's network is there");
            self.invite = Some((Invite::new(number, here, &self.device)?, SocketAddrV6::new(here, 0, 0, number)));
        }
        if let Some((invite, here)) = &mut self.invite && let Some(car) = invite.work() {
            if self.session.is_none() {
                println!("CarPlay with the car starts");
                self.session = Some(Session::new(car, *here, &self.device, self.with_proof)?);
            }

            let session = self.session.as_mut().unwrap();
            if let Err(error) = session.work(iphone, settings) {
                // One that's never seen us as its iPhone may want the other way in, once
                if session.is_open() || self.with_proof {
                    return Err(error);
                }
                println!("the car wants its chip's proof first: {error}");
                self.with_proof = true;
                self.session = Some(Session::new(car, *here, &self.device, true)?);
            }
        }

        Ok(())
    }
}

// The last digits of the `id` as a device's address, with the marks of one that nobody was given and that's for one
// device only
fn device(id: &str) -> String {
    let digits: Vec<_> = id.bytes().rev().filter(u8::is_ascii_hexdigit).take(12).collect();
    let mut bytes: Vec<_> = digits.rchunks(2)
        .map(|pair| u8::from_str_radix(&String::from_utf8_lossy(&[pair[1], pair[0]]), 16).unwrap()).collect();
    bytes[0] = bytes[0] & 0xfc | 2;

    bytes.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_has_an_address_of_its_own() {
        assert_eq!(device("00000000-0000-4000-8000-0123456789ab"), "02:23:45:67:89:AB");
    }
}
