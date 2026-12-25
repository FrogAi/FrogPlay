//! A sound of the iPhone's: packets that come encrypted, and wait as they are until their turn. Music is AAC and comes
//! in bursts, and what got lost of it is asked for again. All else is Opus.

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use symphonia_codec_aac::AacDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::PacketRef;
use symphonia_core::units::{self, Timestamp};

use crate::linux::{self, Waits};
use crate::opus::Unpacker;
use crate::secrecy::{self, Cipher};

// How AAC's decoder hears of the music's format: AAC-LC, the fourth rate of its list, and two channels (ISO 14496-3,
// 1.6.2.1)
const SETTINGS: [u8; 2] = [0x11, 0x90];
// How many samples of each channel are in one of its packets
const SAMPLES: usize = 1024;

// In front of a packet's sound, with its number behind the kind. What the encryption vouches for begins at the time
const HEADER: usize = 12;
const NUMBER: usize = 2;
pub const TIME: usize = 4;
// Behind it all: the number that it was encrypted with
const COUNT: usize = 8;

// Asks for some packets again, and is what one that comes again has in front
const AGAIN: [u8; 4] = [0x80, 0xd5, 0, 1];
const HERE: [u8; 2] = [0x80, 0xd6];
// LIVI asks as often
const AGAIN_PAUSE: Duration = Duration::from_millis(100);

/// How long after its first packet music begins, which is how late any other may come. An iPhone's second burst came
/// 0.36 s late in each of seven songs, and later ones up to 0.42 (measured). A skip is heard 0.14 s after that
pub const HOLD: Duration = Duration::from_millis(450);
/// The same for all else, which has no bursts. With 80 ms, mhi2 had 6 to 33 gaps in each spoken direction
pub const HOLD_SPEECH: Duration = Duration::from_millis(150);
// The most packets of a talk that wait, 20 ms each: as long as that, and as what the car gets ahead of time when its
// stream opens (speaker.rs)
const LIVE: usize = 11;
// The most packets that wait, about four seconds (chosen). There are more only when nobody takes them
const MOST: usize = 190;

/// What unpacked sound has
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Format {
    pub channels: usize,
    /// How many samples each has in a second
    pub rate: usize,
}

impl Format {
    pub const MUSIC: Self = Self { channels: 2, rate: 48_000 };
}

enum Decoder {
    Aac(Box<AacDecoder>),
    Opus(Unpacker),
}

pub struct Sound {
    // Whether all but the newest of what waits is left out
    is_live: bool,

    // For the log: how many packets were asked for again, couldn't be unpacked, came, and never came, how often none
    // was left, which is once at the end of a sound that's played out, and how many waited at the least, when it began
    // or the next one came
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

    cipher: Cipher,
    control: UdpSocket,
    data: UdpSocket,
    // From when it begins
    decoder: Option<Decoder>,
    iphone: IpAddr,
    // Where the iPhone hears what's missing of its music
    music: Option<SocketAddr>,

    // By their numbers, which go on where the packets' own begin again
    held: BTreeMap<i64, Vec<u8>>,
    latest: Option<i64>,
    // The next one that's unpacked, once it has begun
    turn: Option<i64>,

    // Unpacked, for one channel and the other
    samples: VecDeque<i16>,
}

impl Sound {
    /// `number` is the iPhone's name for the stream, and it begins `hold` after the first packet. `music` is for that
    /// alone: the port where the iPhone hears what's missing. `is_live` is for a talk, which would stay behind by as
    /// long as the car takes to open its stream, or as we're halted
    pub fn new(
        secret: &[u8], number: i64, iphone: IpAddr, music: Option<u16>, hold: Duration, is_live: bool) -> Self {
        let [control, data] = [(); 2].map(|()| {
            let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
            socket.set_nonblocking(true).unwrap();
            socket
        });

        Self {
            is_live,

            asked: 0,
            broken: 0,
            came: 0,
            dry: 0,
            least: MOST,
            lost: 0,

            again: None,
            hold,
            since: None,

            cipher: Cipher::new(secrecy::stream_key(secret, number), [0; COUNT]),
            control,
            data,
            decoder: None,
            iphone,
            music: music.map(|port| (iphone, port).into()),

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

    /// Whether nothing waits any more
    pub fn is_over(&self) -> bool {
        self.held.is_empty() && self.samples.is_empty()
    }

    /// Where the iPhone sends it, and where it sends what was missing
    pub fn ports(&self) -> [u16; 2] {
        [&self.data, &self.control].map(|socket| socket.local_addr().unwrap().port())
    }

    /// Where the iPhone sends it
    pub fn socket(&self) -> UdpSocket {
        self.data.try_clone().unwrap()
    }

    /// The next `count` samples of each channel, once it has begun. They're `due` at an even pace, so the first ones
    /// that a car gets, ahead of time, were due before now. The `format` stays the same until it's flushed, and for
    /// music it's always [`Format::MUSIC`]
    pub fn take(&mut self, count: usize, format: Format, due: Instant) -> Option<Vec<i16>> {
        if self.turn.is_none() {
            if due < self.since? + self.hold {
                return None;
            }

            self.turn = Some(*self.held.first_key_value()?.0);
            self.least = self.least.min(self.held.len());
            if self.music.is_some() {
                self.decoder = Some(Decoder::Aac(Box::new(aac())));
            } else {
                self.decoder = Some(Decoder::Opus(Unpacker::new(format.channels, format.rate)));
            }
        }
        while self.is_live && self.held.len() > LIVE {
            self.held.pop_first();
            self.turn = self.held.first_key_value().map(|(number, _)| *number);
        }

        let count = count * format.channels;
        while self.samples.len() < count && self.unpack() {}
        let mut samples: Vec<_> = self.samples.drain(..self.samples.len().min(count)).collect();
        samples.resize(count, 0);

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
            if from.ip() == self.iphone && packet.starts_with(&HERE)
                && let Some(packet) = packet.get_mut(AGAIN.len()..) {
                self.receive(packet);
            }
        }
        while let Some((mut packet, from)) = linux::received(&self.data) {
            if from.ip() == self.iphone {
                self.receive(&mut packet);
            }
        }

        if self.again.is_some_and(|due| due <= Instant::now()) {
            self.again = self.ask_again().then(|| Instant::now() + AGAIN_PAUSE);
        }
    }

    // Says whether something was missing
    fn ask_again(&mut self) -> bool {
        let Some(iphone) = self.music else {
            return false;
        };

        let mut is_missing = false;
        let mut next = self.turn;
        for &number in self.held.keys() {
            if let Some(next) = next && next < number {
                let [first, count] = [next, number - next].map(|number| (number as u16).to_be_bytes());
                linux::send(&self.control, &[&AGAIN, first.as_slice(), &count].concat(), iphone);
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

        if self.turn.is_some() {
            self.least = self.least.min(self.held.len());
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
        let (Some(turn), Some(decoder)) = (self.turn, &mut self.decoder) else {
            return false;
        };
        if self.held.is_empty() {
            self.dry += 1;
            self.since = None;
            self.turn = None;
            return false;
        }

        self.turn = Some(turn + 1);
        let packet = self.held.remove(&turn);
        let mut samples = decoder.unpack(packet.as_deref());
        if packet.is_none() {
            self.lost += 1;
        } else if samples.is_none() {
            self.broken += 1;
            samples = decoder.unpack(None);
        }
        self.samples.extend(samples.unwrap_or_default());

        true
    }
}

impl Decoder {
    // The samples of the next packet, unless it's broken. One that's missing is silent in music, and otherwise what
    // Opus makes up
    fn unpack(&mut self, packet: Option<&[u8]>) -> Option<Vec<i16>> {
        match self {
            Self::Aac(aac) => {
                let mut samples = vec![0; SAMPLES * Format::MUSIC.channels];
                if let Some(packet) = packet {
                    aac.decode_ref(&PacketRef::new(0, Timestamp::ZERO, units::Duration::ZERO, packet)).ok()?
                        .copy_to_slice_interleaved(&mut samples);
                }
                Some(samples)
            }
            Self::Opus(opus) => opus.unpack(packet),
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        println!(
            "a sound ends: {} packets came, {} were asked for again, {} never came, {} were broken. It ran dry {} \
             times, and {} waited at the least", self.came, self.asked, self.lost, self.broken, self.dry, self.least);
    }
}

fn aac() -> AacDecoder {
    let mut settings = AudioCodecParameters::new();
    settings.for_codec(CODEC_ID_AAC).with_extra_data(SETTINGS.into());

    AacDecoder::try_new(&settings, &AudioDecoderOptions::default()).unwrap()
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::secrecy::KEY;

    // How silence looks for two channels
    const SILENCE: [u8; 6] = [0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c];
    // And in Opus
    const QUIET: [u8; 3] = [0xf8, 0xff, 0xfe];

    fn packet(number: u16) -> Vec<u8> {
        packed(number, &SILENCE)
    }

    fn packed(number: u16, sound: &[u8]) -> Vec<u8> {
        let mut packet = [&[0x80, 102], number.to_be_bytes().as_slice(), &[0; HEADER - TIME]].concat();
        let mut sound = sound.to_vec();
        Cipher::new(secrecy::stream_key(&[1; KEY], 5), [0; COUNT]).seal(&packet[TIME..], &mut sound);
        packet.extend(sound);
        packet.extend([0; COUNT]);

        packet
    }

    // Whether something is heard a while after it came
    fn begins(sound: &mut Sound) -> bool {
        assert_eq!(sound.take(1, Format::MUSIC, Instant::now()), None);
        thread::sleep(HOLD);

        sound.take(1, Format::MUSIC, Instant::now()).is_some()
    }

    fn pair() -> (Sound, UdpSocket) {
        let iphone = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        iphone.set_nonblocking(true).unwrap();
        let port = iphone.local_addr().unwrap().port();
        let sound = Sound::new(&[1; KEY], 5, Ipv4Addr::LOCALHOST.into(), Some(port), HOLD, false);

        (sound, iphone)
    }

    #[test]
    fn a_talk_stays_with_its_newest_packets() {
        let mut sound = Sound::new(&[1; KEY], 5, Ipv4Addr::LOCALHOST.into(), None, HOLD_SPEECH, true);
        // Before the car takes the first, and while it takes none
        for numbers in [0..25, 25..50] {
            let end = i64::from(numbers.end);
            for number in numbers {
                sound.receive(&mut packed(number, &QUIET));
            }
            thread::sleep(HOLD_SPEECH);

            // One packet's
            assert!(sound.take(960, Format::MUSIC, Instant::now()).is_some());
            assert!(sound.held.keys().copied().eq(end - LIVE as i64 + 1..end));
        }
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
        assert_eq!(sound.take(4 * SAMPLES, Format::MUSIC, Instant::now()).unwrap().len(), 4 * SAMPLES * 2);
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
        assert_eq!(sound.take(2 * SAMPLES, Format::MUSIC, Instant::now()), Some(vec![0; 2 * SAMPLES * 2]));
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
    fn counts_what_waits_until_the_next_one_comes() {
        let (mut sound, _iphone) = pair();
        for number in 0..3 {
            sound.receive(&mut packet(number));
        }
        assert!(begins(&mut sound));
        assert_eq!(sound.least, 3);

        // One is unpacked
        sound.receive(&mut packet(3));
        assert_eq!(sound.least, 2);

        // Its end says nothing about that
        sound.take(4 * SAMPLES, Format::MUSIC, Instant::now());
        assert_eq!((sound.dry, sound.least), (1, 2));
    }

    #[test]
    fn speech_goes_on_over_what_is_missing() {
        let mut sound = Sound::new(&[1; KEY], 5, Ipv4Addr::LOCALHOST.into(), None, HOLD_SPEECH, false);
        // The one in the middle is none
        for (number, packet) in [(0, QUIET), (2, [0xff; 3]), (3, QUIET)] {
            sound.receive(&mut packed(number, &packet));
        }
        sound.work();
        thread::sleep(HOLD_SPEECH);

        // Each has 20 ms, in whatever format it's wanted
        let format = Format { channels: 2, rate: 24_000 };
        assert_eq!(sound.take(4 * 480, format, Instant::now()).unwrap().len(), 4 * 480 * 2);
        assert!(sound.is_over());
        assert_eq!((sound.asked, sound.broken, sound.dry, sound.lost), (0, 1, 0, 1));
    }

    #[test]
    fn stays_whole_when_the_car_opens_its_stream_late() {
        let (mut sound, _iphone) = pair();
        sound.receive(&mut packet(0));
        thread::sleep(HOLD);

        // Then the car gets some ahead of time, and the packets behind them would have less time to come
        let now = Instant::now();
        assert_eq!(sound.take(1, Format::MUSIC, now - AGAIN_PAUSE), None);
        assert!(sound.take(1, Format::MUSIC, now).is_some());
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
