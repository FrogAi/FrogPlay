//! What an iPhone hears of the car's microphone. None of the packets gets lost on the way here, so each has to be the
//! next one, and has to open.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

use super::song::{HEADER, TIME};
use crate::linux;
use crate::opus::{Unpacker, usual};
use crate::secrecy::{self, Cipher};

pub struct Ear {
    // How many samples each packet has to go on by
    step: usize,

    cipher: Cipher,
    pub heard: Vec<i16>,
    socket: UdpSocket,
    unpacker: Unpacker,
}

impl Ear {
    pub fn new(secret: &[u8], number: i64, rate: usize) -> Self {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        socket.set_nonblocking(true).unwrap();

        Self {
            step: usual(rate),

            cipher: Cipher::new(secrecy::microphone_key(secret, number), [0; 8]),
            heard: vec![],
            socket,
            unpacker: Unpacker::new(1, rate),
        }
    }

    pub fn port(&self) -> u16 {
        self.socket.local_addr().unwrap().port()
    }

    /// `dongle` is where it has the stream
    pub fn work(&mut self, dongle: SocketAddr) {
        while let Some((packet, from)) = linux::received(&self.socket) {
            let number = self.cipher.number;
            let (head, rest) = packet.split_at(HEADER);
            let (sound, count) = rest.split_last_chunk().unwrap();
            let expected = [&[0x80, 100], &(number as u16).to_be_bytes()[..],
                &(number as u32 * self.step as u32).to_be_bytes(), &[0; 4]].concat();
            assert_eq!((from, head, u64::from_le_bytes(*count)), (dongle, expected.as_slice(), number));

            let mut sound = sound.to_vec();
            let samples = self.unpacker.unpack(self.cipher.open(&head[TIME..], &mut sound)).unwrap();
            assert_eq!(samples.len(), self.step);
            self.heard.extend(samples);
        }
    }
}
