//! The car's screen: what comes on the iPhone's goes on to it, encrypted in the way of a car that isn't paired.

use std::io;
use std::net::SocketAddrV6;
use std::time::{Duration, Instant};

use aws_lc_rs::cipher::{AES_128, EncryptionContext, StreamingEncryptingKey, UnboundCipherKey};
use aws_lc_rs::digest::{Context, SHA512};

use crate::clock;
use crate::line::{self, Line};
use crate::linux::Waits;
use crate::plist::{self, Value, map};
use crate::screen::{self, HEADER, KIND, PICTURE, SETTINGS};
use crate::sign_in::SESSION_KEY;
use crate::states;
use crate::timings;

// How often the car hears that we're still there, as a real iPhone says it
const SIGN_PAUSE: Duration = Duration::from_secs(1);
// The kinds of that: alone, or with how it goes, which a car that asks for it needs (CatPlay's d708fba3723f)
const SIGN: u8 = 2;
const SIGN_WITH_STATE: u8 = 5;

// From how long after the time of its newest picture on the screen stands still: 100 ms, in parts of 2^32 of a second
// (chosen). A real iPhone's pictures are up to 81 ms ahead of their time
const STILL: u64 = (1 << 32) / 10;

// Says in a packet with settings that the pictures behind it are encrypted
const ENCRYPTED: u8 = 4;
const FLAGS: usize = 6;

// What the cipher needs behind its result
const SPARE: usize = 15;

pub struct Display {
    /// When the newest picture is from
    pub time: u64,

    is_shown: bool,
    wants_state: bool,

    // Since the last sign
    bytes: usize,
    pictures: i64,

    cipher: StreamingEncryptingKey,
    line: Line,
    // The ones that went out
    settings: Vec<u8>,
    sign: Instant,
}

impl Display {
    /// `number` is the name that we gave the stream, and `wants_state` whether the car asks how it goes
    pub fn new(car: SocketAddrV6, key: [u8; SESSION_KEY], number: i64, wants_state: bool) -> io::Result<Self> {
        let [key, start] = ["AirPlayStreamKey", "AirPlayStreamIV"].map(|name| {
            let mut hash = Context::new(&SHA512);
            // The number counts as one without a sign
            hash.update(format!("{name}{}", number as u64).as_bytes());
            hash.update(&key);
            *hash.finish().as_ref().first_chunk::<SESSION_KEY>().unwrap()
        });
        let cipher = StreamingEncryptingKey::less_safe_ctr(
            UnboundCipherKey::new(&AES_128, &key).unwrap(), EncryptionContext::Iv128(start.into())).unwrap();

        Ok(Self {
            time: 0,

            is_shown: false,
            wants_state,

            bytes: 0,
            pictures: 0,

            cipher,
            line: line::call(car)?,
            settings: vec![],
            sign: Instant::now() + SIGN_PAUSE,
        })
    }

    /// Whether the car has taken all there was
    pub fn is_free(&self) -> bool {
        self.line.is_free()
    }

    /// Whether the next picture is the answer to what's done now, which nobody can tell while the screen moves
    pub fn is_still(&self) -> bool {
        self.is_free() && self.time + STILL < clock::now()
    }

    /// One of the iPhone's `packet`s, with a picture's time by our clock. It says whether that could go out: new
    /// settings need a new stream, since some cars only heed the first ones in it (CatPlay's issue 13)
    pub fn send(&mut self, packet: &[u8]) -> bool {
        let (header, body) = packet.split_at(HEADER);
        let mut header = header.to_vec();
        header[KIND + 1..KIND + 4].fill(0);
        self.time = screen::time(packet).unwrap_or(self.time);

        match header[KIND] {
            SETTINGS if !self.settings.is_empty() => return self.settings == body,
            SETTINGS => {
                self.settings = body.to_vec();
                header[FLAGS] = ENCRYPTED;
                screen::set_time(&mut header, 0);
                self.line.send(&[&header, body].concat());
            }
            PICTURE => {
                timings::note("KB left for car", self.line.unconfirmed() as f64 / 1024.0);
                header.resize(packet.len() + SPARE, 0);
                let size = self.cipher.update(body, &mut header[HEADER..]).unwrap().written().len();
                self.line.send(&header[..HEADER + size]);
                self.pictures += 1;
                if !self.is_shown {
                    println!("{}", states::RUNS);
                    self.is_shown = true;
                }
            }
            _ => {}
        }
        self.bytes += packet.len();

        true
    }

    pub fn wait(&self, waits: &mut Waits) {
        self.line.wait(waits);
        waits.until(self.sign);
    }

    pub fn work(&mut self) -> io::Result<()> {
        // The car only listens here
        while self.line.read()? {}
        if self.sign <= Instant::now() {
            self.line.send(&self.sign());
            self.sign += SIGN_PAUSE;
            self.bytes = 0;
            self.pictures = 0;
        }

        self.line.write()
    }

    // How it went since the last one: how many pictures came and went, none lost and none waiting, and the bytes
    fn sign(&self) -> Vec<u8> {
        let mut packet = vec![0; HEADER];
        packet[KIND] = SIGN;
        if self.wants_state {
            let state = plist::write(&map([
                ("encoderCurrentFPS", self.pictures.into()),
                ("lossAvg", Value::Real(0.0)),
                ("queuedFramesAvg", 0.into()),
                ("sentFramesAvg", self.pictures.into()),
                ("txUsageAvg", Value::Real(self.bytes as f64)),
            ]));

            packet[KIND] = SIGN_WITH_STATE;
            packet[..KIND].copy_from_slice(&(state.len() as u32).to_le_bytes());
            packet[HEADER - 4..].copy_from_slice(&(state.len() as f32).to_le_bytes());
            packet.extend(state);
        }

        packet
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::{Ipv6Addr, TcpListener};

    use super::*;
    use crate::secrecy::tests::hex;

    // Both ends of a stream
    fn open(wants_state: bool) -> (Display, impl FnMut(&mut Display) -> Vec<u8>) {
        let calls = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        let car = SocketAddrV6::new(Ipv6Addr::LOCALHOST, calls.local_addr().unwrap().port(), 0, 0);
        let key = std::array::from_fn(|at| 0xa0 + at as u8);
        let display = Display::new(car, key, -7911603569559876113, wants_state).unwrap();
        let mut stream = calls.accept().unwrap().0;

        (display, move |display: &mut Display| {
            display.work().unwrap();
            let mut packet = vec![0; HEADER];
            stream.read_exact(&mut packet).unwrap();
            let size = u32::from_le_bytes(*packet.first_chunk().unwrap()) as usize;
            packet.resize(HEADER + size, 0);
            stream.read_exact(&mut packet[HEADER..]).unwrap();

            packet
        })
    }

    fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut packet = vec![0; HEADER];
        packet[..KIND].copy_from_slice(&(body.len() as u32).to_le_bytes());
        // Flags of the iPhone's own, a time, and a size
        packet[KIND..KIND + 4].copy_from_slice(&[kind, 0x10, 0x56, 1]);
        packet[8..18].fill(3);
        packet.extend(body);

        packet
    }

    #[test]
    fn a_car_can_open_the_pictures() {
        let (mut display, mut receive) = open(false);

        for (body, goes) in [(b"settings", true), (b"settings", true), (b"SETTINGS", false)] {
            assert_eq!(display.send(&packet(SETTINGS, body)), goes);
        }
        let settings = receive(&mut display);
        assert_eq!(settings[..18], [8, 0, 0, 0, 1, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 3]);
        assert_eq!(&settings[HEADER..], b"settings");

        // Encrypted with another program. The key runs on from one picture to the next
        for (picture, sealed) in [
            ((0..21).collect::<Vec<_>>(), "118bcce535ec1b7105c0431752aa27214e8a84f2d2"),
            ((0x80..0x93).collect(), "6342942b32bd14f5ac3aab0bb1e9f3e84e7a36")] {
            display.send(&packet(PICTURE, &picture));
            assert_eq!(display.time, u64::from_le_bytes([3; 8]));
            let sent = receive(&mut display);
            assert_eq!(sent[..9], [picture.len() as u8, 0, 0, 0, 0, 0, 0, 0, 3]);
            assert_eq!(sent[HEADER..], hex(sealed));
        }
    }

    #[test]
    fn counts_what_the_car_has_not_taken() {
        let (mut display, _receive) = open(false);

        // The first is more than Linux holds for both ends
        for size in [20 << 20, 1] {
            display.send(&packet(PICTURE, &vec![1; size]));
            display.work().unwrap();
        }

        let line = timings::line().unwrap();
        let (_, longest) = line.rsplit_once(" ").unwrap();
        assert!(longest.parse::<f32>().unwrap() > 10.0 * 1024.0, "{line}");
    }

    #[test]
    fn says_that_its_there() {
        for (wants_state, kind) in [(false, SIGN), (true, SIGN_WITH_STATE)] {
            let (mut display, mut receive) = open(wants_state);
            display.send(&packet(PICTURE, &[1; 72]));
            receive(&mut display);
            display.sign = Instant::now();

            let sign = receive(&mut display);
            assert_eq!(sign[KIND], kind);
            assert_eq!(sign[HEADER - 4..HEADER], ((sign.len() - HEADER) as f32).to_le_bytes());
            let state = plist::read(&sign[HEADER..]);
            assert_eq!(state.is_some(), wants_state);
            if let Some(state) = state {
                assert_eq!(state.get("sentFramesAvg"), Some(&1.into()));
                assert_eq!(state.get("txUsageAvg"), Some(&Value::Real(200.0)));
            }
        }
    }
}
