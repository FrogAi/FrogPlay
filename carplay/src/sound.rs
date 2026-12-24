//! The iPhone's music: packets of AAC that come in bursts, encrypted, and wait as they are until their turn. One that
//! got lost is asked for again.

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use symphonia_codec_aac::AacDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::PacketRef;
use symphonia_core::units::{self, Timestamp};

use crate::linux::{self, Waits};
use crate::secrecy::{self, Cipher};

pub const CHANNELS: usize = 2;
pub const RATE: usize = 48_000;
// How the decoder hears of that: AAC-LC, the fourth rate of its list, and two channels (ISO 14496-3, 1.6.2.1)
const SETTINGS: [u8; 2] = [0x11, 0x90];
// How many samples of each channel are in a packet
const SAMPLES: usize = 1024;

// In front of a packet's sound, with its number behind the kind. What the encryption vouches for begins at the time
const HEADER: usize = 12;
const NUMBER: usize = 2;
const TIME: usize = 4;
// Behind it all: the number that it was encrypted with
const COUNT: usize = 8;

// Asks for some packets again, and is what one that comes again has in front
const AGAIN: [u8; 4] = [0x80, 0xd5, 0, 1];
const HERE: [u8; 2] = [0x80, 0xd6];
// LIVI asks as often
const AGAIN_PAUSE: Duration = Duration::from_millis(100);

/// How long after its first packet music begins, which is how late any other may come, however far apart the iPhone's
/// bursts are. A skip is heard 0.14 s after that (chosen, until the dongle has measured the iPhone)
pub const HOLD: Duration = Duration::from_millis(300);
// The most packets that wait, about four seconds (chosen). There are more only when nobody takes them
const MOST: usize = 190;

pub struct Sound {
    // For the log: how many packets were asked for again, couldn't be unpacked, came, and never came, how often none
    // was left, and how many waited at the least
    asked: usize,
    broken: usize,
    came: usize,
    dry: usize,
    least: usize,
    lost: usize,

    // The next time to ask for what's missing
    again: Option<Instant>,
    hold: Duration,
    // Since when something waits, without any of it having been heard
    since: Option<Instant>,

    aac: AacDecoder,
    cipher: Cipher,
    control: UdpSocket,
    data: UdpSocket,
    // Where it hears what's missing
    iphone: SocketAddr,

    // By their numbers, which go on where the packets' own begin again
    held: BTreeMap<i64, Vec<u8>>,
    latest: Option<i64>,
    // The next one that's unpacked, once it has begun
    turn: Option<i64>,

    // Unpacked, for one channel and the other
    samples: VecDeque<i16>,
}

impl Sound {
    /// `number` is the iPhone's name for the stream, at `port` it hears what's missing, and it begins `hold` after the
    /// first packet
    pub fn new(secret: &[u8], number: i64, iphone: IpAddr, port: u16, hold: Duration) -> Self {
        let [control, data] = [(); 2].map(|()| {
            let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
            socket.set_nonblocking(true).unwrap();
            socket
        });
        let mut settings = AudioCodecParameters::new();
        settings.for_codec(CODEC_ID_AAC).with_extra_data(SETTINGS.into());

        Self {
            asked: 0,
            broken: 0,
            came: 0,
            dry: 0,
            least: MOST,
            lost: 0,

            again: None,
            hold,
            since: None,

            aac: AacDecoder::try_new(&settings, &AudioDecoderOptions::default()).unwrap(),
            cipher: Cipher::new(secrecy::stream_key(secret, number), [0; COUNT]),
            control,
            data,
            iphone: (iphone, port).into(),

            held: BTreeMap::new(),
            latest: None,
            turn: None,

            samples: VecDeque::new(),
        }
    }

    /// Whatever waits isn't wanted any more
    pub fn flush(&mut self) {
        // What's here already belongs to it, read or not
        self.work();

        self.again = None;
        self.since = None;
        self.held.clear();
        self.turn = None;
        self.samples.clear();
    }

    /// Where the iPhone sends it, and where it sends what was missing
    pub fn ports(&self) -> [u16; 2] {
        [&self.data, &self.control].map(|socket| socket.local_addr().unwrap().port())
    }

    /// The next `count` samples of each channel, once it has begun. What's missing is silent
    pub fn take(&mut self, count: usize) -> Option<Vec<i16>> {
        if self.turn.is_none() {
            let (first, _) = self.held.first_key_value()?;
            if self.since?.elapsed() < self.hold {
                return None;
            }

            self.turn = Some(*first);
            self.aac.reset();
        }

        while self.samples.len() < count * CHANNELS && self.unpack() {}
        let there = self.samples.len().min(count * CHANNELS);
        let mut samples: Vec<_> = self.samples.drain(..there).collect();
        samples.resize(count * CHANNELS, 0);

        Some(samples)
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.control);
        waits.readable(&self.data);
        if let Some(due) = self.again {
            waits.until(due);
        }
    }

    pub fn work(&mut self) {
        while let Some((mut packet, from)) = linux::received(&self.control) {
            if from.ip() == self.iphone.ip() && packet.starts_with(&HERE)
                && let Some(packet) = packet.get_mut(AGAIN.len()..) {
                self.receive(packet);
            }
        }
        while let Some((mut packet, from)) = linux::received(&self.data) {
            if from.ip() == self.iphone.ip() {
                self.receive(&mut packet);
            }
        }

        if self.again.is_some_and(|due| due <= Instant::now()) {
            self.again = self.ask_again().then(|| Instant::now() + AGAIN_PAUSE);
        }
    }

    // Says whether something was missing
    fn ask_again(&mut self) -> bool {
        let mut is_missing = false;
        let mut next = self.turn;
        for &number in self.held.keys() {
            if let Some(next) = next && next < number {
                let [first, count] = [next, number - next].map(|number| (number as u16).to_be_bytes());
                linux::send(&self.control, &[&AGAIN, first.as_slice(), &count].concat(), self.iphone);
                self.asked += (number - next) as usize;
                is_missing = true;
            }
            next = Some(number + 1);
        }

        is_missing
    }

    fn receive(&mut self, packet: &mut [u8]) -> Option<()> {
        let (head, sound) = packet.split_at_mut_checked(HEADER)?;
        let (sound, count) = sound.split_last_chunk_mut::<COUNT>()?;
        let sound = self.cipher.open_as(u64::from_le_bytes(*count), &head[TIME..], sound)?;

        let number = u16::from_be_bytes([head[NUMBER], head[NUMBER + 1]]);
        let latest = self.latest.unwrap_or_else(|| i64::from(number) - 1);
        let number = latest + i64::from(number.wrapping_sub(latest as u16) as i16);
        self.came += 1;
        // Its turn is over
        if self.turn.is_some_and(|turn| number < turn) {
            return None;
        }

        if number > latest + 1 {
            self.again = Some(Instant::now());
        }
        self.held.insert(number, sound.to_vec());
        self.latest = Some(latest.max(number));
        self.since.get_or_insert_with(Instant::now);
        while self.held.len() > MOST {
            self.held.pop_first();
            self.turn = None;
        }

        Some(())
    }

    // Goes on by one packet, unless there's none
    fn unpack(&mut self) -> bool {
        let Some(turn) = self.turn else {
            return false;
        };
        if self.held.is_empty() {
            self.dry += 1;
            self.since = None;
            self.turn = None;
            return false;
        }

        self.least = self.least.min(self.held.len());
        self.turn = Some(turn + 1);
        let mut samples = [0; SAMPLES * CHANNELS];
        if let Some(packet) = self.held.remove(&turn) {
            match self.aac.decode_ref(&PacketRef::new(0, Timestamp::ZERO, units::Duration::ZERO, &packet)) {
                Ok(sound) => sound.copy_to_slice_interleaved(&mut samples),
                Err(_) => self.broken += 1,
            }
        } else {
            self.lost += 1;
        }
        self.samples.extend(samples);

        true
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        println!(
            "music ends: {} packets came, {} were asked for again, {} never came, {} were broken. It ran dry {} times, \
             and {} waited at the least", self.came, self.asked, self.lost, self.broken, self.dry, self.least);
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::secrecy::KEY;

    // How silence looks for two channels
    const SILENCE: [u8; 6] = [0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c];

    fn packet(number: u16) -> Vec<u8> {
        let mut packet = [&[0x80, 102], number.to_be_bytes().as_slice(), &[0; HEADER - TIME]].concat();
        let mut sound = SILENCE.to_vec();
        Cipher::new(secrecy::stream_key(&[1; KEY], 5), [0; COUNT]).seal(&packet[TIME..], &mut sound);
        packet.extend(sound);
        packet.extend([0; COUNT]);

        packet
    }

    // Whether something is heard a while after it came
    fn begins(sound: &mut Sound) -> bool {
        assert_eq!(sound.take(1), None);
        thread::sleep(HOLD);

        sound.take(1).is_some()
    }

    fn pair() -> (Sound, UdpSocket) {
        let iphone = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        iphone.set_nonblocking(true).unwrap();
        let sound = Sound::new(&[1; KEY], 5, Ipv4Addr::LOCALHOST.into(), iphone.local_addr().unwrap().port(), HOLD);

        (sound, iphone)
    }

    #[test]
    fn asks_for_what_is_missing_until_its_turn_is_over() {
        let (mut sound, iphone) = pair();
        let asked = |sound: &mut Sound| {
            sound.work();

            linux::received(&iphone).map(|(asked, _)| asked)
        };

        // The numbers begin again in between
        for number in [65534, 65535, 2] {
            sound.receive(&mut packet(number));
        }
        assert_eq!(asked(&mut sound).unwrap(), [0x80, 0xd5, 0, 1, 0, 0, 0, 2]);
        assert_eq!(asked(&mut sound), None);
        sound.receive(&mut packet(1));
        thread::sleep(AGAIN_PAUSE);
        assert_eq!(asked(&mut sound).unwrap(), [0x80, 0xd5, 0, 1, 0, 0, 0, 1]);

        thread::sleep(HOLD);
        assert_eq!(sound.take(4 * SAMPLES).unwrap().len(), 4 * SAMPLES * CHANNELS);
        assert_eq!((sound.broken, sound.dry, sound.lost), (0, 0, 1));
        assert_eq!(asked(&mut sound), None);
        // It comes too late
        sound.receive(&mut packet(0));
        assert_eq!(sound.held.len(), 1);
    }

    #[test]
    fn begins_again_after_it_ran_dry_or_was_flushed() {
        let (mut sound, iphone) = pair();
        sound.receive(&mut packet(7));
        assert!(begins(&mut sound));

        // Nothing is behind that one
        assert_eq!(sound.take(2 * SAMPLES), Some(vec![0; 2 * SAMPLES * CHANNELS]));
        assert_eq!(sound.dry, 1);
        sound.receive(&mut packet(8));
        assert!(begins(&mut sound));

        // The next one is here, and nobody has read it
        iphone.send_to(&packet(9), (Ipv4Addr::LOCALHOST, sound.ports()[0])).unwrap();
        sound.flush();
        sound.work();
        assert!(sound.held.is_empty());
        sound.receive(&mut packet(10));
        assert!(begins(&mut sound));
    }

    #[test]
    fn takes_no_harm_from_a_packet_cut_short() {
        let (mut sound, iphone) = pair();
        for size in 0..packet(1).len() {
            for port in sound.ports() {
                iphone.send_to(&[&HERE, &[0, 0], packet(1).as_slice()].concat()[..size], (Ipv4Addr::LOCALHOST, port))
                    .unwrap();
            }
        }

        sound.work();
        assert_eq!(sound.came, 0);
    }
}
