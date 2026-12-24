//! One of the car's streams for sound: what the iPhone plays goes on to it unpacked, one packet each time it's due.

use std::io;
use std::net::{Ipv6Addr, SocketAddrV6, UdpSocket};

use crate::clock;
use crate::linux::{self, Waits};
use crate::plist::{Value, map};
use crate::sound::Format;
use crate::wireless::Session;

// How many samples of each channel a packet has, as CatPlay sends them to cars
const SAMPLES: usize = 352;
// So much is with the car ahead of time, 73 ms in parts of 2^32 of a second, so that nobody hears when we're late
// (chosen). CatPlay has 100 ms, and the original software 375
const AHEAD: u64 = (73 << 32) / 1000;

// What a car calls the unpacked formats that Opus can give, the best first
const FORMATS: [(i64, Format); 8] = [
    (0x4000, Format { channels: 1, rate: 48_000 }), (0x8000, Format::MUSIC),
    (0x40, Format { channels: 1, rate: 24_000 }), (0x80, Format { channels: 2, rate: 24_000 }),
    (0x10, Format { channels: 1, rate: 16_000 }), (0x20, Format { channels: 2, rate: 16_000 }),
    (0x4, Format { channels: 1, rate: 8_000 }), (0x8, Format { channels: 2, rate: 8_000 })];

/// What a car can be asked to open
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub kind: i64,
    // What the car calls the format
    number: i64,

    format: Format,
    purpose: String,
}

pub struct Speaker {
    // Of the next packet
    number: u16,
    time: u32,

    // By our clock, which is the one that the car asks for
    due: u64,
    // How long a packet lasts
    length: u64,

    car: SocketAddrV6,
    socket: UdpSocket,
    pub stream: Stream,
}

impl Stream {
    /// What the `car` has for a sound of the iPhone's with that `purpose` and `rate`: the same rate, or else its best
    pub fn new(car: &Value, kind: i64, purpose: &str, rate: usize) -> Option<Self> {
        let listed;
        if purpose == "media" {
            // The original software asks the Lexus for this one, and AAC gives no other
            listed = 0x8000;
        } else {
            let mut formats = car.get("audioFormats")?.list().iter();
            let format = formats.find(|format| {
                format.get("type") == Some(&kind.into()) && format.get("audioType") == Some(&purpose.into())
            })?;
            listed = format.get("audioOutputFormats")?.number()?;
        }

        let mut formats = FORMATS.into_iter().filter(|(number, _)| listed & number != 0);
        let (number, format) = formats.clone().find(|(_, format)| format.rate == rate).or_else(|| formats.next())?;

        Some(Self { kind, number, format, purpose: purpose.into() })
    }

    /// The words that ask for it. The original software gives the Lexus 32 ms until it's heard
    pub fn wanted(&self) -> Value {
        map([
            ("audioFormat", self.number.into()), ("audioLatencyMs", 32.into()),
            ("audioType", self.purpose.as_str().into()), ("type", self.kind.into())])
    }
}

impl Speaker {
    /// `car` is where it has opened the `stream`
    pub fn new(car: SocketAddrV6, stream: Stream) -> io::Result<Self> {
        let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))?;
        socket.set_nonblocking(true)?;

        Ok(Self {
            number: 0,
            time: 0,

            due: clock::now() - AHEAD,
            length: ((SAMPLES as u64) << 32) / stream.format.rate as u64,

            car,
            socket,
            stream,
        })
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.until(clock::moment(self.due));
    }

    /// When the `iphone` has nothing to play or is none, silence goes on
    pub fn work(&mut self, mut iphone: Option<&mut Session>) {
        // After a halt, what the car should have played by now is left out. All that follows would come as late as that
        let late = clock::now().saturating_sub(self.due).saturating_sub(AHEAD) / self.length;
        self.due += late * self.length;
        self.time = self.time.wrapping_add(late as u32 * SAMPLES as u32);

        let Stream { format, kind, .. } = self.stream;
        while self.due <= clock::now() {
            let samples = iphone.as_mut().and_then(|iphone| iphone.sound(kind, SAMPLES, format))
                .unwrap_or_else(|| vec![0; SAMPLES * format.channels]);
            let sound: Vec<_> = samples.into_iter().flat_map(i16::to_be_bytes).collect();
            let head = [&[0x80, kind as u8], &self.number.to_be_bytes()[..], &self.time.to_be_bytes(), &[0; 4]];
            linux::send(&self.socket, &[&head.concat(), sound.as_slice()].concat(), self.car);
            self.number = self.number.wrapping_add(1);
            self.time = self.time.wrapping_add(SAMPLES as u32);
            self.due += self.length;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::time::Duration;
    use std::{iter, thread};

    use super::*;
    use crate::streams::{MAIN, OVER};
    use crate::wireless::tests::session;

    // With the car's end of it
    fn speaker(stream: Stream) -> (Speaker, UdpSocket) {
        let socket = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let SocketAddr::V6(car) = socket.local_addr().unwrap() else {
            panic!();
        };

        (Speaker::new(car, stream).unwrap(), socket)
    }

    #[test]
    fn a_call_goes_on_at_its_own_rate() {
        let (mut speaker, car) = speaker(Stream {
            kind: MAIN, number: 0x10, format: Format { channels: 1, rate: 16_000 }, purpose: "telephony".into() });

        speaker.work(None);
        // Each lasts 22 ms, and 73 are there at once. With 48 kHz it would be 10 packets
        let packets: Vec<_> = iter::from_fn(|| linux::received(&car)).map(|(packet, _)| packet.len()).collect();
        assert!((4..8).contains(&packets.len()) && packets.iter().all(|size| *size == 12 + 2 * SAMPLES), "{packets:?}");
    }

    #[test]
    fn a_car_gets_the_iphones_rate_or_its_own_best() {
        let format = |kind: i64, purpose: &str, listed: i64| {
            map([("audioOutputFormats", listed.into()), ("audioType", purpose.into()), ("type", kind.into())])
        };
        // As the Lexus has them
        let car = map([("audioFormats", vec![
            format(MAIN, "alert", 0x8800), format(MAIN, "telephony", 0x54), format(OVER, "default", 0x4400)].into())]);
        let number = |kind, purpose, rate| Stream::new(&car, kind, purpose, rate).map(|stream| stream.number);

        assert_eq!(number(MAIN, "alert", 48_000), Some(0x8000));
        assert_eq!(number(MAIN, "telephony", 16_000), Some(0x10));
        assert_eq!(number(MAIN, "telephony", 48_000), Some(0x40));
        assert_eq!(number(OVER, "default", 16_000), Some(0x4000));
        assert_eq!(number(MAIN, "default", 16_000), None);
    }

    #[test]
    fn a_halt_leaves_out_what_is_late() {
        let mut iphone = session();
        let (mut speaker, car) = speaker(Stream::new(&map([]), MAIN, "media", 48_000).unwrap());
        // The time of each packet that the car gets now
        let mut times = || {
            speaker.work(Some(&mut iphone));
            iter::from_fn(|| linux::received(&car))
                .map(|(packet, _)| u32::from_be_bytes(packet[4..8].try_into().unwrap())).collect::<Vec<_>>()
        };

        let before = times();
        thread::sleep(Duration::from_millis(500));
        let after = times();
        // That was time for 68 of them, which the car goes on by
        assert!(before.len() < 20 && after.len() < 20, "{before:?} {after:?}");
        assert!(after.last().unwrap() - before.last().unwrap() >= 66 * SAMPLES as u32, "{before:?} {after:?}");
    }
}
