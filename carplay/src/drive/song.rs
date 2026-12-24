//! A song as an iPhone sends it: some packets at once, and then none for as long as they last. A few get lost, and come
//! again when they're asked for.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::linux;
use crate::plist::{Value, map};
use crate::secrecy::{self, Cipher};
use crate::streams::MUSIC;

const BURST: usize = 18;
const BURST_PAUSE: Duration = Duration::from_millis(18 * 1024 / 48);
// Of so many packets one gets lost
const LOST: usize = 25;

const HEADER: usize = 12;
const TIME: usize = 4;

pub struct Song {
    cipher: Cipher,
    control: UdpSocket,
    dongle: SocketAddr,
    due: Instant,
    /// What went out, lost or not
    pub sent: Vec<Vec<u8>>,
}

impl Song {
    /// `open` has the dongle open a stream, and gives the port for it
    pub fn new(secret: &[u8], number: i64, open: impl FnOnce(Value) -> u16) -> Self {
        let control = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        control.set_nonblocking(true).unwrap();
        let port = open(map([
            ("audioFormat", 0x80_0000.into()), ("audioLatencyMs", 1000.into()), ("audioType", "media".into()),
            ("controlPort", i64::from(control.local_addr().unwrap().port()).into()),
            ("streamConnectionID", number.into()), ("type", MUSIC.into())]));

        Self {
            cipher: Cipher::new(secrecy::stream_key(secret, number), [0; 8]),
            control,
            dongle: (Ipv4Addr::LOCALHOST, port).into(),
            due: Instant::now(),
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

        self.due += BURST_PAUSE;
        for sound in packets.iter().skip(self.sent.len()).take(BURST) {
            let number = self.sent.len();
            let mut packet = [&[0x80, MUSIC as u8], &(number as u16).to_be_bytes()[..],
                &(number as u32 * 1024).to_be_bytes(), &[0; 4]].concat();
            let mut sound = sound.clone();
            self.cipher.seal(&packet[TIME..HEADER], &mut sound);
            packet.extend(sound);
            packet.extend((number as u64).to_le_bytes());

            if number % LOST != LOST - 1 {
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
