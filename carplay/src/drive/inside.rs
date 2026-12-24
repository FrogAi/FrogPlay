//! The accessory protocol inside the session, as an iPhone has it. It takes whatever the dongle says that it is, asks
//! for every line that the car has about where it is, and tells about a song as soon as the car wants to know.

use std::time::Instant;

use crate::accessory::tests::part;
use crate::iap2::{self, Link, Message, parameter, text};
use crate::line::Line;
use crate::plist::Value;

pub struct Inside {
    /// Each message's number, with its parameters behind it
    pub heard: Vec<Value>,
    line: Line,
    link: Link,
}

impl Inside {
    /// `line` is the stream for it
    pub fn new(line: Line) -> Self {
        let mut link = Link::iphone(Instant::now());
        link.send(&iap2::message(0x1d00, &[]));

        Self { heard: vec![], line, link }
    }

    /// A `packet` that the dongle sent
    pub fn hear(&mut self, packet: &[u8]) {
        for message in self.link.receive(Instant::now(), packet).unwrap() {
            self.answer(&message);
            self.heard.push(Value::Data([message.id.to_be_bytes().to_vec(), message.parameters].concat()));
        }
        for packet in self.link.outgoing() {
            self.line.send(&part(b"comm", &packet));
        }
        self.line.write().unwrap();
    }

    fn answer(&mut self, message: &Message) {
        match message.id {
            0x1d01 => {
                let places = Message { id: 0, parameters: message.parameter(22).unwrap_or_default().to_vec() };
                // What it can ask for has the same order as what's there
                let wanted: Vec<_> = (17..=20).filter(|id| places.parameter(*id).is_some())
                    .map(|id| parameter(id - 16, &[])).collect();
                for answer in [iap2::message(0x1d02, &[]), iap2::message(0xaa05, &[]), iap2::message(0xfffa, &wanted)] {
                    self.link.send(&answer);
                }
            }
            0x5000 => {
                let song = [text(1, "Song"), text(6, "Album"), text(12, "Artist")].concat();
                self.link.send(&iap2::message(0x5001, &[parameter(0, &song)]));
            }
            _ => {}
        }
    }
}
