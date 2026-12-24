//! What the car's microphone hears in a call and for Siri, on its way to the iPhone: packed with Opus, in packets like
//! the iPhone's own.

use std::net::{SocketAddr, UdpSocket};

use crate::linux;
use crate::opus::{self, Packer};
use crate::secrecy::{self, Cipher};
use crate::sound::TIME;
use crate::streams::MAIN;

pub struct Microphone {
    // How far the time goes on with each packet. It counts by the iPhone's rate, whatever the car's is
    step: u64,

    cipher: Cipher,
    iphone: SocketAddr,
    // From the first sound on, at the car's rate
    packer: Option<Packer>,
    // What isn't enough for a packet yet
    samples: Vec<i16>,
    socket: UdpSocket,
}

impl Microphone {
    /// For the iPhone's stream with that `number` and `rate`. `iphone` is where it listens, and the `socket` is the one
    /// that the stream's own sound comes to, as in LIVI
    pub fn new(secret: &[u8], number: i64, rate: usize, socket: UdpSocket, iphone: SocketAddr) -> Self {
        Self {
            step: opus::usual(rate) as u64,

            cipher: Cipher::new(secrecy::microphone_key(secret, number), [0; 8]),
            iphone,
            packer: None,
            samples: vec![],
            socket,
        }
    }

    /// `samples` are what it heard next, with `rate` of them a second
    pub fn hear(&mut self, samples: &[i16], rate: usize) {
        let packer = self.packer.get_or_insert_with(|| Packer::new(rate));
        self.samples.extend(samples);

        while self.samples.len() >= opus::usual(rate) {
            let mut sound = packer.pack(&self.samples.drain(..opus::usual(rate)).collect::<Vec<_>>());
            let number = self.cipher.number;
            let mut packet = [&[0x80, MAIN as u8], &(number as u16).to_be_bytes()[..],
                &((number * self.step) as u32).to_be_bytes(), &[0; 4]].concat();
            self.cipher.seal(&packet[TIME..], &mut sound);
            packet.extend(sound);
            packet.extend(number.to_le_bytes());
            linux::send(&self.socket, &packet, self.iphone);
        }
    }
}
