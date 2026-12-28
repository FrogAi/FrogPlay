//! One of the car's streams for sound: what the iPhone plays goes on to it unpacked, one packet each time it's due, and
//! what the car's microphone hears comes back.

use std::net::{SocketAddrV6, UdpSocket};

use crate::clock;
use crate::linux::{self, Waits};
use crate::plist::{Value, map};
use crate::sound::Format;
use crate::timings;
use crate::wireless::Session;

// How many samples of each channel a packet has, as CatPlay sends them to cars
const SAMPLES: usize = 352;
// So much is with the car ahead of time, 73 ms in parts of 2^32 of a second, so that nobody hears when we're late
// (chosen). CatPlay has 100 ms, and the original software 375. What the iPhone is late with has that time too
const AHEAD: u64 = (73 << 32) / 1000;

// In front of a packet's samples
const HEADER: usize = 12;

// What a car calls the unpacked formats that Opus can give, the best first
const FORMATS: [(i64, Format); 8] = [
    (0x4000, Format { channels: 1, rate: 48_000 }), (0x8000, Format::MUSIC),
    (0x40, Format { channels: 1, rate: 24_000 }), (0x80, Format { channels: 2, rate: 24_000 }),
    (0x10, Format { channels: 1, rate: 16_000 }), (0x20, Format { channels: 2, rate: 16_000 }),
    (0x4, Format { channels: 1, rate: 8_000 }), (0x8, Format { channels: 2, rate: 8_000 })];

/// What a sound of the iPhone's needs of the car
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub with_microphone: bool,

    /// How many samples a second it has
    pub rate: usize,

    /// What it's for, in the iPhone's words, which are the car's too
    pub purpose: String,
}

/// What a car can be asked to open
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    with_microphone: bool,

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
    // When there's something to do next
    next: u64,

    car: SocketAddrV6,
    socket: UdpSocket,
    pub stream: Stream,
}

impl Stream {
    /// What the `car` has for a sound of the iPhone's: the same rate, or else its best
    pub fn new(car: &Value, kind: i64, wish: &Wish) -> Option<Self> {
        let &Wish { with_microphone, rate, ref purpose } = wish;
        let mut listed;
        if purpose == "media" {
            // The original software asks the Lexus for this one, and AAC gives no other
            listed = 0x8000;
        } else {
            let mut formats = car.get("audioFormats")?.list().iter();
            let format = formats.find(|format| {
                format.get("type") == Some(&kind.into()) && format.get("audioType") == Some(&purpose.as_str().into())
            })?;
            listed = format.get("audioOutputFormats")?.number()?;
            // Both ways have the same
            if with_microphone {
                listed &= format.get("audioInputFormats")?.number()?;
            }
        }

        let mut formats = FORMATS.into_iter().filter(|(number, _)| listed & number != 0);
        let (number, format) = formats.clone().find(|(_, format)| format.rate == rate).or_else(|| formats.next())?;

        Some(Self { with_microphone, kind, number, format, purpose: purpose.clone() })
    }

    /// The words that ask for it, with the `socket` for what the microphone hears. The original software gives the
    /// Lexus 32 ms until it's heard
    pub fn wanted(&self, socket: &UdpSocket) -> Value {
        let mut wanted = map([
            ("audioFormat", self.number.into()),
            ("audioLatencyMs", 32.into()),
            ("audioType", self.purpose.as_str().into()),
            ("type", self.kind.into()),
        ]);
        if self.with_microphone && let Value::Map(wanted) = &mut wanted {
            let port = i64::from(socket.local_addr().unwrap().port());
            wanted.extend([("dataPort".into(), port.into()), ("input".into(), true.into())]);
        }

        wanted
    }
}

impl Speaker {
    /// `car` is where it has opened the `stream`, which was asked for with the `socket`
    pub fn new(car: SocketAddrV6, stream: Stream, socket: UdpSocket) -> Self {
        Self {
            number: 0,
            time: 0,

            due: clock::now() - AHEAD,
            length: ((SAMPLES as u64) << 32) / stream.format.rate as u64,
            next: 0,

            car,
            socket,
            stream,
        }
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.socket);
        waits.until(clock::moment(self.next));
    }

    /// When the `iphone` has nothing to play or is none, silence goes on, and nobody gets to know what the microphone
    /// hears
    pub fn work(&mut self, mut iphone: Option<&mut Session>) {
        let Stream { format, kind, .. } = self.stream;

        while let Some((packet, from)) = linux::received(&self.socket) {
            if from.ip() == *self.car.ip() && let Some(sound) = packet.get(HEADER..) && let Some(iphone) = &mut iphone {
                let samples: Vec<_> = sound.as_chunks().0.iter().copied().map(i16::from_be_bytes).collect();
                iphone.speak(&samples, format.rate);
            }
        }

        // After a halt, what the car should have played by now is left out. All that follows would come as late as that
        let late = clock::now().saturating_sub(self.due).saturating_sub(AHEAD) / self.length;
        if late > 0 {
            println!("the car missed {late} packets of its sound");
        }
        self.due += late * self.length;
        self.time = self.time.wrapping_add(late as u32 * SAMPLES as u32);

        while self.due <= clock::now() {
            let count = SAMPLES * format.channels;
            // The car needs it then
            self.next = self.due + AHEAD;
            if self.next > clock::now() && iphone.as_mut().is_some_and(|iphone| iphone.is_late(kind, count)) {
                return;
            }

            let due = clock::moment(self.next);
            let samples = iphone.as_mut().and_then(|iphone| iphone.sound(kind, SAMPLES, format, due))
                .unwrap_or_else(|| vec![0; count]);
            let sound: Vec<_> = samples.into_iter().flat_map(i16::to_be_bytes).collect();
            let head = [&[0x80, kind as u8], &self.number.to_be_bytes()[..], &self.time.to_be_bytes(), &[0; 4]];
            linux::send(&self.socket, &[&head.concat(), sound.as_slice()].concat(), self.car);
            timings::note("sound to car late", clock::milliseconds((clock::now() - self.due) as i64));
            self.number = self.number.wrapping_add(1);
            self.time = self.time.wrapping_add(SAMPLES as u32);
            self.due += self.length;
        }
        self.next = self.due;
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv6Addr, SocketAddr};
    use std::time::Duration;
    use std::{iter, thread};

    use super::*;
    use crate::streams::{MAIN, OVER};
    use crate::wireless::tests::session;

    fn socket() -> UdpSocket {
        let socket = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        socket.set_nonblocking(true).unwrap();

        socket
    }

    // With the car's end of it
    fn speaker(stream: Stream) -> (Speaker, UdpSocket) {
        let car = socket();
        let SocketAddr::V6(place) = car.local_addr().unwrap() else {
            panic!();
        };

        (Speaker::new(place, stream, socket()), car)
    }

    fn wish(with_microphone: bool, rate: usize, purpose: &str) -> Wish {
        Wish { with_microphone, rate, purpose: purpose.into() }
    }

    #[test]
    fn a_call_goes_on_at_its_own_rate() {
        let (mut speaker, car) = speaker(Stream {
            with_microphone: false, kind: MAIN, number: 0x10, format: Format { channels: 1, rate: 16_000 },
            purpose: "telephony".into() });

        speaker.work(None);
        // Each lasts 22 ms, and 73 are there at once. With 48 kHz it would be 10 packets
        let packets: Vec<_> = iter::from_fn(|| linux::received(&car)).map(|(packet, _)| packet.len()).collect();
        assert!((4..8).contains(&packets.len()) && packets.iter().all(|size| *size == 12 + 2 * SAMPLES), "{packets:?}");
    }

    #[test]
    fn a_car_gets_the_iphones_rate_or_its_own_best() {
        let format = |kind: i64, purpose: &str, listed: i64, heard: i64| {
            map([
                ("audioInputFormats", heard.into()),
                ("audioOutputFormats", listed.into()),
                ("audioType", purpose.into()),
                ("type", kind.into()),
            ])
        };
        // As the Lexus has them, but for a microphone that's worse
        let car = map([
            ("audioFormats", vec![
                format(MAIN, "alert", 0x8800, 0), format(MAIN, "telephony", 0x54, 0x14),
                format(OVER, "default", 0x4400, 0)].into()),
        ]);
        let number = |kind, wish| Stream::new(&car, kind, &wish).map(|stream| stream.number);

        assert_eq!(number(MAIN, wish(false, 48_000, "alert")), Some(0x8000));
        assert_eq!(number(MAIN, wish(false, 16_000, "telephony")), Some(0x10));
        assert_eq!(number(MAIN, wish(false, 48_000, "telephony")), Some(0x40));
        assert_eq!(number(MAIN, wish(true, 48_000, "telephony")), Some(0x10));
        assert_eq!(number(OVER, wish(false, 16_000, "default")), Some(0x4000));
        assert_eq!(number(MAIN, wish(false, 16_000, "default")), None);
    }

    #[test]
    fn a_halt_leaves_out_what_is_late() {
        let mut iphone = session();
        let (mut speaker, car) = speaker(Stream::new(&map([]), MAIN, &wish(false, 48_000, "media")).unwrap());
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
