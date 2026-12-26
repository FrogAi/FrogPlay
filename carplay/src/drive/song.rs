//! A sound much as an iPhone sends it. Of a song the first packets come one by one, and then some at once, and none for
//! as long as they last. A few get lost, and come again when they're asked for. Of all else each packet comes when it's
//! due, but for a few that are late, and in a call and for Siri the iPhone listens too.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use super::ear::Ear;
use crate::linux;
use crate::plist::{Value, map};
use crate::secrecy::{self, Cipher};
use crate::streams::{MAIN, MUSIC, OVER};

// Of so many packets one gets lost in a song, and in all else is late by that. Those behind it wait for it (chosen)
const SOME: usize = 25;
const LATE: Duration = Duration::from_millis(100);
// How much later than it's due all of a song but its first packets comes, at the most that a real iPhone took
const LATER: Duration = Duration::from_millis(430);

pub const HEADER: usize = 12;
pub const TIME: usize = 4;

pub struct Song {
    // How many packets come at once, behind as many that come one by one
    burst: usize,
    pub kind: i64,
    // How far each goes on, in the time that it says
    step: u32,

    cipher: Cipher,
    control: UdpSocket,
    dongle: SocketAddr,
    due: Instant,
    pub ear: Option<Ear>,
    // How long each lasts
    pause: Duration,
    /// What went out, lost or not
    pub sent: Vec<Vec<u8>>,
}

impl Song {
    /// `open` has the dongle open a stream for that `purpose`, and gives the port for it
    pub fn new(secret: &[u8], number: i64, purpose: &str, open: impl FnOnce(Value) -> u16) -> Self {
        let (kind, format, burst, step, rate) = match purpose {
            "alert" | "telephony" => (MAIN, 0x4000_0000, 1, 960, 48_000),
            "media" => (MUSIC, 0x80_0000, 18, 1024, 48_000),
            "speechRecognition" => (MAIN, 0x2000_0000, 1, 480, 24_000),
            _ => (OVER, 0x1000_0000, 1, 320, 16_000),
        };

        let control = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        control.set_nonblocking(true).unwrap();
        let mut stream = map([
            ("audioFormat", format.into()),
            ("audioType", purpose.into()),
            ("controlPort", i64::from(control.local_addr().unwrap().port()).into()),
            ("streamConnectionID", number.into()),
            ("type", kind.into()),
        ]);
        let ear;
        if let "speechRecognition" | "telephony" = purpose && let Value::Map(stream) = &mut stream {
            let new = Ear::new(secret, number, rate as usize);
            stream.extend([("dataPort".into(), i64::from(new.port()).into()), ("input".into(), true.into())]);
            ear = Some(new);
        } else {
            ear = None;
        }
        let port = open(stream);

        Self {
            burst,
            kind,
            step,

            cipher: Cipher::new(secrecy::stream_key(secret, number), [0; 8]),
            control,
            dongle: (Ipv4Addr::LOCALHOST, port).into(),
            due: Instant::now(),
            ear,
            pause: Duration::from_secs(1) * step / rate,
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
        if let Some(ear) = &mut self.ear {
            ear.work(self.dongle);
        }
        let mut due = self.due;
        if self.kind != MUSIC && self.sent.len() % SOME == SOME - 1 {
            due += LATE;
        }
        if Instant::now() < due {
            return;
        }

        let count = (self.sent.len() / self.burst * self.burst).clamp(1, self.burst);
        self.due += self.pause * count as u32;
        if self.kind == MUSIC && self.sent.len() == self.burst - 1 {
            self.due += LATER;
        }
        for sound in packets.iter().skip(self.sent.len()).take(count) {
            let number = self.sent.len();
            let mut packet = [&[0x80, self.kind as u8], &(number as u16).to_be_bytes()[..],
                &(number as u32 * self.step).to_be_bytes(), &[0; 4]].concat();
            let mut sound = sound.clone();
            self.cipher.seal(&packet[TIME..HEADER], &mut sound);
            packet.extend(sound);
            packet.extend((number as u64).to_le_bytes());

            if self.kind != MUSIC || number % SOME != SOME - 1 {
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
