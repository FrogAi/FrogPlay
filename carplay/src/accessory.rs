//! The accessory protocol inside a CarPlay session, where it goes on once Bluetooth ends. The iPhone's half comes in a
//! stream of its own, and ours goes out as commands.

use std::io;
use std::net::IpAddr;
use std::time::Instant;

use crate::iap2::{Link, Message, SIGNED_IN};
use crate::line::Door;
use crate::linux::Waits;
use crate::secrecy::Pieces;

/// What the iPhone calls this stream
pub const KIND: &str = "E9459FD0-BCAD-4C45-820F-1E72447EF2F2";

// Around each part of the iPhone's half, from LIVI: its length with this, and further on what kind it is
const HEADER: usize = 32;
const PROTOCOL: &[u8] = b"comm";
const PROTOCOL_AT: usize = 16;
// The most that's taken (chosen). A packet of the protocol has 64 KB at most
const LONGEST: usize = 128 << 10;

pub struct Accessory {
    /// Whether the iPhone takes more than what signs us in
    pub is_signed_in: bool,

    door: Door,
    // From when the iPhone is there, since it would miss what's said before
    link: Option<Link>,
}

impl Accessory {
    pub fn new(pieces: Pieces) -> Self {
        Self { is_signed_in: false, door: Door::new(pieces), link: None }
    }

    /// The packets that have to go out, each as a command
    pub fn outgoing(&mut self) -> Vec<Vec<u8>> {
        self.link.as_mut().map(Link::outgoing).unwrap_or_default()
    }

    /// Where the iPhone sends its half
    pub fn port(&self) -> u16 {
        self.door.port()
    }

    pub fn send(&mut self, message: &[u8]) {
        if let Some(link) = &mut self.link {
            link.send(message);
        }
    }

    pub fn wait(&self, waits: &mut Waits) {
        self.door.wait(waits);
        if let Some(due) = self.link.as_ref().and_then(Link::due) {
            waits.until(due);
        }
    }

    /// Gives back the iPhone's messages
    pub fn work(&mut self, iphone: IpAddr) -> io::Result<Vec<Message>> {
        self.door.work(iphone)?;
        let Some(line) = self.door.line() else {
            return Ok(vec![]);
        };

        let now = Instant::now();
        let link = self.link.get_or_insert_with(|| Link::quiet(now));
        let mut messages = Vec::new();
        while let Some(packet) = take(&mut line.received)? {
            messages.extend(link.receive(now, &packet).map_err(io::Error::other)?);
        }
        link.repeat(now);
        self.is_signed_in |= messages.iter().any(|message| message.id == SIGNED_IN);

        Ok(messages)
    }
}

/// Takes the first part of the protocol out of `data`, once it's whole
pub fn take(data: &mut Vec<u8>) -> io::Result<Option<Vec<u8>>> {
    while let Some(size) = data.first_chunk() {
        let size = u32::from_be_bytes(*size) as usize;
        if !(HEADER..=LONGEST).contains(&size) {
            return Err(io::Error::other(format!("a part has {size} bytes")));
        }
        if data.len() < size {
            break;
        }

        let part: Vec<_> = data.drain(..size).collect();
        if part[PROTOCOL_AT..].starts_with(PROTOCOL) {
            return Ok(Some(part[HEADER..].to_vec()));
        }
    }

    Ok(None)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// As the iPhone sends it
    pub fn part(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let size = (HEADER + data.len()) as u32;

        [size.to_be_bytes().as_slice(), b"asyn", &[0; 8], kind, &[0; 12], data].concat()
    }

    #[test]
    fn only_whole_parts_of_the_protocol_count() {
        let mut data = [part(b"cmnd", b"other"), part(b"comm", b"packet")].concat();
        let end = data.split_off(data.len() - 1);
        assert_eq!(take(&mut data).unwrap(), None);
        data.extend(end);
        assert_eq!(take(&mut data).unwrap().unwrap(), b"packet");
        assert!(data.is_empty());

        assert!(take(&mut vec![0; 4]).is_err());
        assert!(take(&mut vec![0xff; 4]).is_err());
    }
}
