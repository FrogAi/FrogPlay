//! A sound as an iPhone sends it. Of a song some packets come at once, and then none for as long as they last. A few
//! get lost, and come again when they're asked for. Of all else each packet comes when it's due.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::linux;
use crate::plist::{Value, map};
use crate::secrecy::{self, Cipher};
use crate::streams::{MAIN, MUSIC};

// Of so many packets of a song one gets lost
const LOST: usize = 25;

const HEADER: usize = 12;
const TIME: usize = 4;

pub struct Song {
    // How many packets come at once
    burst: usize,
    pub kind: i64,
    // How far each goes on, in the time that it says
    step: u32,

    cipher: Cipher,
    control: UdpSocket,
    dongle: SocketAddr,
    due: Instant,
    pause: Duration,
    /// What went out, lost or not
    pub sent: Vec<Vec<u8>>,
}

impl Song {
    /// `open` has the dongle open a stream, and gives the port for it. Of the `kind` [`MAIN`] it's a phone that rings
    pub fn new(secret: &[u8], number: i64, kind: i64, open: impl FnOnce(Value) -> u16) -> Self {
        let (purpose, format, burst, step, rate) = match kind {
            MAIN => ("alert", 0x4000_0000, 1, 960, 48_000),
            MUSIC => ("media", 0x80_0000, 18, 1024, 48_000),
            _ => ("default", 0x1000_0000, 1, 320, 16_000),
        };

        let control = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        control.set_nonblocking(true).unwrap();
        let port = open(map([
            ("audioFormat", format.into()), ("audioType", purpose.into()),
            ("controlPort", i64::from(control.local_addr().unwrap().port()).into()),
            ("streamConnectionID", number.into()), ("type", kind.into())]));

        Self {
            burst,
            kind,
            step,

            cipher: Cipher::new(secrecy::stream_key(secret, number), [0; 8]),
            control,
            dongle: (Ipv4Addr::LOCALHOST, port).into(),
            due: Instant::now(),
            pause: Duration::from_secs(1) * step * burst as u32 / rate,
            sent: vec![],
        }
    }

    /// Goes on with the `packets` that aren't sent yet
    pub fn work(&mut self, packets: &[Vec<u8>]) {
        while let Some((asked, from)) = linux::received(&self.control) {
            assert!(asked.starts_with(&[0x80, 0xd5, 0, 1]));
            let [first, count] = [4, 6].map(|at| usize::from(u16::from_be_bytes([asked[at], asked[at + 1]])));
            for packet in &self.sent[first..first + count] {
                linux::send(&self.control, &[&[0x80, 0xd6, 0, 0, 0, 0], &packet[2..]].concat(), from);
            }
        }
        if Instant::now() < self.due {
            return;
        }

        self.due += self.pause;
        for sound in packets.iter().skip(self.sent.len()).take(self.burst) {
            let number = self.sent.len();
            let mut packet = [&[0x80, self.kind as u8], &(number as u16).to_be_bytes()[..],
                &(number as u32 * self.step).to_be_bytes(), &[0; 4]].concat();
            let mut sound = sound.clone();
            self.cipher.seal(&packet[TIME..HEADER], &mut sound);
            packet.extend(sound);
            packet.extend((number as u64).to_le_bytes());

            if self.kind != MUSIC || number % LOST != LOST - 1 {
                linux::send(&self.control, &packet, self.dongle);
            }
            self.sent.push(packet);
        }
    }
}

/// The packets in a file of AAC, without what it has in front of each (ISO 14496-3, 1.A.2.2)
pub fn packets(mut file: &[u8]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    while let [_, _, _, a, b, c, ..] = *file {
        let size = usize::from(a & 3) << 11 | usize::from(b) << 3 | usize::from(c) >> 5;
        packets.push(file[7..size].to_vec());
        file = &file[size..];
    }

    packets
}
