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
use crate::timings;

// How AAC's decoder hears of the music's format: AAC-LC, the fourth rate of its list, and two channels (ISO 14496-3,
// 1.6.2.1)
const SETTINGS: [u8; 2] = [0x11, 0x90];
// How many samples of each channel are in one of its packets, and how many packets an iPhone plays in a second
const SAMPLES: usize = 1024;
const PACE: f64 = 48_000.0 / SAMPLES as f64;
// The same for all else, whose packets have 20 ms each (measured)
const PACE_SPEECH: f64 = 50.0;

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

/// How long after its first packet the car needs music, which is how late any other may come. An iPhone's second burst
/// came 0.36 s late in each of seven songs, and later ones up to 0.43. Right after it joined the hotspot, one was up to
/// 0.52 s late (measured)
pub const HOLD: Duration = Duration::from_millis(450);
// How long music that ran dry waits once what's late is there. Within a song, bursts are late by up to 78 ms more or
// less (measured), so the next one may be that much later still
const SPREAD: Duration = Duration::from_millis(80);
/// The same for all else, which has no bursts. With 80 ms, mhi2 had 6 to 33 gaps in each spoken direction
pub const HOLD_SPEECH: Duration = Duration::from_millis(150);
// The most packets of a talk that wait, 20 ms each: as long as that
const LIVE: usize = 8;
// The most packets that wait, about four seconds (chosen). There are more only when nobody takes them
const MOST: usize = 190;

// After a press of the car's button for the next song, the old one began to fade out 0.23 to 0.30 s later in Spotify's
// sound, went down to an eighth of its loudness or less, and the new one began by 0.49. After one for a pause it was
// silent by 0.48 (measured). In packets, 0.26 and 0.70 s
const REACTION: i64 = 12;
const CHANGE: i64 = 33;
const RISE: u16 = 8;
// How many packets one may be behind before it counts as a song that stopped for a while, a second's (chosen)
const BEHIND: f64 = PACE;
// How long after a press of the touchpad a pause's first silent packet comes at the latest, and how big one is
// (measured)
const PAUSE: Duration = Duration::from_secs(1);
const SILENT: usize = 6;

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
    // Whether what was unpacked last isn't wanted any more
    is_unwanted: bool,

    // For the log: how many packets were asked for again, couldn't be unpacked, came, and never came, how often none
    // was left, which is once at the end of a sound that's played out, and how many waited at the least, when it began
    // or the next one came
    asked: usize,
    broken: usize,
    came: usize,
    dry: usize,
    least: usize,
    lost: usize,

    // The least loud packet of the change that a button of the car's makes
    quietest: u16,

    // Which packet the iPhone played when `made` was, by the earliest one that came
    first: f64,
    // How many the iPhone plays in a second
    pace: f64,

    // The next time to ask for what's missing
    again: Option<Instant>,
    hold: Duration,
    made: Instant,
    // When the car's touchpad may have ended what plays
    may_end: Option<Instant>,
    // From when on it waits for `hold` until it begins
    since: Option<Instant>,

    cipher: Cipher,
    control: UdpSocket,
    data: UdpSocket,
    // From when it begins
    decoder: Option<Decoder>,
    iphone: IpAddr,
    // Where the iPhone hears what's missing of its music
    music: Option<SocketAddr>,

    // By their numbers, which go on where the packets' own begin again. A button of the car's ended what plays while
    // the iPhone played that one
    ended: Option<i64>,
    held: BTreeMap<i64, Vec<u8>>,
    latest: Option<i64>,
    // The first silent one after the touchpad ended what plays
    silent: Option<i64>,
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

        let pace;
        if music.is_some() {
            pace = PACE;
        } else {
            pace = PACE_SPEECH;
        }

        Self {
            is_live,
            is_unwanted: false,

            asked: 0,
            broken: 0,
            came: 0,
            dry: 0,
            least: MOST,
            lost: 0,

            quietest: 0,

            first: f64::NEG_INFINITY,
            pace,

            again: None,
            hold,
            made: Instant::now(),
            may_end: None,
            since: None,

            cipher: Cipher::new(secrecy::stream_key(secret, number), [0; COUNT]),
            control,
            data,
            decoder: None,
            iphone,
            music: music.map(|port| (iphone, port).into()),

            ended: None,
            held: BTreeMap::new(),
            latest: None,
            silent: None,
            turn: None,

            samples: VecDeque::new(),
        }
    }

    /// The car's button ends what plays, so nothing more of that is heard. The iPhone still sends it for a while
    pub fn end(&mut self) {
        self.ended = self.latest.map(|_| (self.first + self.age()) as i64);
        self.quietest = u16::MAX;
    }

    /// Whatever waits isn't wanted any more
    pub fn flush(&mut self) {
        // What's here already belongs to it, read or not
        self.work();

        self.again = None;
        self.may_end = None;
        self.since = None;
        self.decoder = None;
        self.ended = None;
        self.held.clear();
        self.silent = None;
        self.turn = None;
        self.samples.clear();
    }

    /// Whether what comes next is late, for the next `count` samples of all channels
    pub fn is_late(&mut self, count: usize) -> bool {
        while self.samples.len() < count && self.turn.is_some_and(|turn| self.held.contains_key(&turn)) {
            self.unpack();
        }

        self.decoder.is_some() && self.samples.len() < count
    }

    /// Whether nothing waits any more
    pub fn is_over(&self) -> bool {
        self.held.is_empty() && self.samples.is_empty()
    }

    /// The car's touchpad may have paused what plays. Once that shows, nothing more of it is heard
    pub fn may_end(&mut self) {
        self.may_end = Some(Instant::now());
    }

    /// Where the iPhone sends it, and where it sends what was missing
    pub fn ports(&self) -> [u16; 2] {
        [&self.data, &self.control].map(|socket| socket.local_addr().unwrap().port())
    }

    /// Where the iPhone sends it
    pub fn socket(&self) -> UdpSocket {
        self.data.try_clone().unwrap()
    }

    /// The next `count` samples of each channel, once it has begun. They're `due` in the car at an even pace. The
    /// `format` stays the same until it's flushed, and for music it's always [`Format::MUSIC`]
    pub fn take(&mut self, count: usize, format: Format, due: Instant) -> Option<Vec<i16>> {
        if self.turn.is_none() {
            if due < self.since? + self.hold {
                return None;
            }

            self.turn = Some(*self.held.first_key_value()?.0);
            println!("a sound begins");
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
            // What isn't asked for any more is too late
            if from.ip() == self.iphone && self.again.is_some() && packet.starts_with(&HERE)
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

    // In packets
    fn age(&self) -> f64 {
        self.made.elapsed().as_secs_f64() * self.pace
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

    // Whether the packet whose turn it is is from before the iPhone did what was pressed
    fn is_old(&mut self, turn: i64, samples: &[i16]) -> bool {
        if self.silent.is_some_and(|silent| turn < silent) {
            return true;
        }
        let Some(ended) = self.ended else {
            return false;
        };

        let after = turn - ended;
        if after < REACTION {
            return true;
        }
        let loudest = samples.iter().map(|sample| sample.unsigned_abs()).max().unwrap_or(0);
        if after >= CHANGE || loudest / RISE > self.quietest {
            println!("a sound goes on after a button");
            self.ended = None;
            return false;
        }
        self.quietest = self.quietest.min(loudest);

        true
    }

    fn receive(&mut self, packet: &mut [u8]) -> Option<()> {
        let (head, sound) = packet.split_at_mut_checked(HEADER)?;
        let (sound, count) = sound.split_last_chunk_mut::<COUNT>()?;
        let sound = self.cipher.open_as(u64::from_le_bytes(*count), &head[TIME..], sound)?;

        let number = u16::from_be_bytes([head[NUMBER], head[NUMBER + 1]]);
        let latest = self.latest.unwrap_or_else(|| i64::from(number) - 1);
        let number = latest + i64::from(number.wrapping_sub(latest as u16) as i16);
        self.came += 1;
        let first = number as f64 - self.age();
        let has_stopped = first < self.first - BEHIND;
        // What a button ended is long over
        if has_stopped {
            self.ended = None;
            self.first = first;
        }
        self.first = self.first.max(first);
        let late = (self.first - first) / self.pace * 1000.0;
        if self.music.is_some() {
            timings::note("music late", late);
        } else {
            timings::note("speech late", late);
        }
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
        if sound.len() == SILENT && self.may_end.take_if(|pressed| pressed.elapsed() < PAUSE).is_some() {
            println!("a sound ends after a press");
            self.silent = Some(number);
        }
        self.held.insert(number, sound.to_vec());
        self.latest = Some(latest.max(number));
        if self.since.is_none() {
            let mut since = Instant::now();
            // It ran dry, and goes on soon
            if self.music.is_some() && self.decoder.is_some() && !has_stopped {
                since -= self.hold - SPREAD;
            }
            self.since = Some(since);
        }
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
            println!("a sound ran dry");
            self.dry += 1;
            self.again = None;
            self.since = None;
            self.turn = None;
            return false;
        }

        self.turn = Some(turn + 1);
        let packet = self.held.remove(&turn);
        let was_unwanted = self.is_unwanted;
        let mut samples;
        if let Some(there) = packet.as_deref().and_then(|packet| decoder.unpack(Some(packet))) {
            samples = there;
            self.is_unwanted = self.is_old(turn, &samples);
        } else {
            samples = decoder.unpack(None).unwrap_or_default();
            if packet.is_some() {
                self.broken += 1;
            } else {
                self.lost += 1;
            }
        }

        if self.is_unwanted {
            // The first one fades out, since a sound that stops at once clicks
            let count = samples.len() as i32;
            for (sample, left) in samples.iter_mut().zip((0..count).rev()) {
                *sample = (i32::from(*sample) * left / count) as i16;
            }
            if was_unwanted {
                samples.fill(0);
            }
        }
        self.samples.extend(samples);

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

    // The iPhone sends that packet again, and it's read
    fn again(sound: &mut Sound, iphone: &UdpSocket, number: u16) {
        let packet = [&HERE, &[0, 0], packet(number).as_slice()].concat();
        iphone.send_to(&packet, (Ipv4Addr::LOCALHOST, sound.ports()[1])).unwrap();
        sound.work();
    }

    // Whether something is heard a while after it came, and not as soon as what ran dry
    fn begins(sound: &mut Sound) -> bool {
        assert_eq!(sound.take(1, Format::MUSIC, Instant::now() + SPREAD), None);
        thread::sleep(HOLD);

        sound.take(1, Format::MUSIC, Instant::now()).is_some()
    }

    fn packed(number: u16, sound: &[u8]) -> Vec<u8> {
        let mut packet = [&[0x80, 102], number.to_be_bytes().as_slice(), &[0; HEADER - TIME]].concat();
        let mut sound = sound.to_vec();
        Cipher::new(secrecy::stream_key(&[1; KEY], 5), [0; COUNT]).seal(&packet[TIME..], &mut sound);
        packet.extend(sound);
        packet.extend([0; COUNT]);

        packet
    }

    fn packet(number: u16) -> Vec<u8> {
        packed(number, &SILENCE)
    }

    fn pair() -> (Sound, UdpSocket) {
        let iphone = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        iphone.set_nonblocking(true).unwrap();
        let port = iphone.local_addr().unwrap().port();
        let sound = Sound::new(&[1; KEY], 5, Ipv4Addr::LOCALHOST.into(), Some(port), HOLD, false);

        (sound, iphone)
    }

    // Which packets of a sound aren't heard after a press, by how loud each is from the moment of that on
    fn unwanted(loudest: &[i16]) -> Vec<bool> {
        let (mut sound, _iphone) = pair();
        sound.receive(&mut packet(0));
        sound.end();
        // However long that took
        sound.ended = Some(0);

        (0..).zip(loudest).map(|(number, loudest)| sound.is_old(number, &[0, -loudest])).collect()
    }

    #[test]
    fn a_button_ends_a_song_until_the_next_one_begins() {
        // As Spotify sent them: the old song has a quiet part, fades out from 0.25 s on, and the new one rises slowly
        let old = [vec![20_000; 4], vec![500; 2], vec![20_000; 6], vec![9_000, 4_000, 1_200, 700, 3_000]].concat();
        // It may have a quiet part too
        let new = [15_000, 15_000, 100, 30, 15_000];

        assert_eq!(unwanted(&[old, new.to_vec()].concat()), [vec![true; 17], vec![false; 5]].concat());
    }

    #[test]
    fn a_button_pauses_a_song() {
        // It fades out, and what plays a while later is heard
        let loudest = [vec![20_000; 12], vec![9_000, 4_000, 1_200, 500, 90], vec![0; 16], vec![15_000; 2]].concat();

        assert_eq!(unwanted(&loudest), [vec![true; 33], vec![false; 2]].concat());
    }

    #[test]
    fn a_button_that_changes_nothing() {
        // The song is heard again after 0.7 s
        assert_eq!(unwanted(&[20_000; 40]), [vec![true; 33], vec![false; 7]].concat());
    }

    #[test]
    fn a_pause_on_the_touchpad_ends_a_song_once_it_shows() {
        let (mut sound, _iphone) = pair();
        let is_old = |sound: &mut Sound, turn| sound.is_old(turn, &[]);

        // Silence without a press belongs to the song
        sound.receive(&mut packed(0, &[1; 9]));
        sound.receive(&mut packet(1));
        assert!(!is_old(&mut sound, 0));

        sound.may_end();
        sound.receive(&mut packed(2, &[1; 9]));
        assert!(!is_old(&mut sound, 2));
        sound.receive(&mut packet(3));
        sound.receive(&mut packet(4));
        assert_eq!([2, 3, 4].map(|turn| is_old(&mut sound, turn)), [true, false, false]);

        // The numbers may go on from anywhere
        sound.flush();
        assert!(!is_old(&mut sound, 2));
    }

    #[test]
    fn a_press_counts_from_where_the_iphone_is() {
        let (mut sound, _iphone) = pair();
        for number in 0..18 {
            sound.receive(&mut packet(number));
        }
        let there = Instant::now();

        // A ring throws away what waits, and the next burst comes late as always
        sound.flush();
        thread::sleep(HOLD_SPEECH);
        sound.receive(&mut packet(18));
        sound.end();
        let at = 17 + (there.elapsed().as_secs_f64() * PACE) as i64;
        assert!(at.abs_diff(sound.ended.unwrap()) <= 1);

        // Another song after a long silence, in which the button was pressed
        sound.first += 3.0 * BEHIND;
        sound.end();
        sound.receive(&mut packet(19));
        assert_eq!(sound.ended, None);
        sound.end();
        assert!(sound.ended.unwrap().abs_diff(19) <= 1);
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
    fn a_talk_waits_for_all_that_the_car_needs() {
        let mut sound = Sound::new(&[1; KEY], 5, Ipv4Addr::LOCALHOST.into(), None, HOLD_SPEECH, true);
        sound.receive(&mut packed(0, &QUIET));
        thread::sleep(HOLD_SPEECH);
        // One packet's
        sound.take(320, Format { channels: 1, rate: 16_000 }, Instant::now()).unwrap();

        // The next one is a bit too short for one of the car's
        sound.receive(&mut packed(1, &QUIET));
        assert!(!sound.is_late(320));
        assert!(sound.is_late(352));
        sound.receive(&mut packed(2, &QUIET));
        sound.receive(&mut packed(3, &QUIET));
        assert!(!sound.is_late(960));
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
        again(&mut sound, &iphone, 1);
        thread::sleep(AGAIN_PAUSE);
        assert_eq!(asked(&mut sound).unwrap(), [0x80, 0xd5, 0, 1, 0, 0, 0, 1]);

        thread::sleep(HOLD);
        assert_eq!(sound.take(4 * SAMPLES, Format::MUSIC, Instant::now()).unwrap().len(), 4 * SAMPLES * 2);
        assert_eq!((sound.broken, sound.dry, sound.lost), (0, 0, 1));
        assert_eq!(asked(&mut sound), None);
        // It comes too late
        sound.receive(&mut packet(0));
        assert_eq!(sound.held.len(), 1);

        // So does what an old song still lacked, but not what the next one does
        sound.flush();
        again(&mut sound, &iphone, 1);
        assert!(sound.held.is_empty());
        for number in [3, 5] {
            sound.receive(&mut packet(number));
        }
        again(&mut sound, &iphone, 4);
        assert_eq!(sound.held.len(), 3);
    }

    #[test]
    fn begins_again_after_it_stopped_or_was_flushed() {
        let (mut sound, iphone) = pair();
        sound.receive(&mut packet(7));
        assert!(begins(&mut sound));

        // The next one is here, and nobody has read it
        iphone.send_to(&packet(8), (Ipv4Addr::LOCALHOST, sound.ports()[0])).unwrap();
        sound.flush();
        sound.work();
        assert!(sound.held.is_empty());
        // It comes late, but nothing ran dry
        sound.first += BEHIND / 4.0;
        sound.receive(&mut packet(9));
        assert!(begins(&mut sound));

        // Nothing is behind that one, and another song comes after a long silence
        sound.take(2 * SAMPLES, Format::MUSIC, Instant::now());
        sound.first += 3.0 * BEHIND;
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
    fn goes_on_soon_with_what_is_late() {
        let (mut sound, iphone) = pair();
        for number in [0, 2] {
            sound.receive(&mut packet(number));
        }
        assert!(begins(&mut sound));
        sound.take(3 * SAMPLES, Format::MUSIC, Instant::now());

        // What it asked for once comes behind it, and doesn't throw it back
        thread::sleep(AGAIN_PAUSE);
        sound.receive(&mut packet(3));
        again(&mut sound, &iphone, 1);

        assert_eq!(sound.take(1, Format::MUSIC, Instant::now()), None);
        assert!(sound.is_late(2));
        assert!(sound.take(1, Format::MUSIC, Instant::now() + SPREAD).is_some());
        assert_eq!((sound.dry, sound.turn), (1, Some(4)));
    }

    #[test]
    fn one_that_never_came_is_no_new_song() {
        let (mut sound, _iphone) = pair();
        for number in [0, 2] {
            sound.receive(&mut packet(number));
        }
        assert!(begins(&mut sound));

        sound.ended = Some(-REACTION);
        sound.is_unwanted = true;
        sound.quietest = 500;
        sound.take(SAMPLES, Format::MUSIC, Instant::now());
        assert_eq!((sound.is_unwanted, sound.lost, sound.quietest), (true, 1, 500));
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

        // It has no bursts, so once it ran dry it waits as long as at first
        sound.take(1, format, Instant::now());
        sound.receive(&mut packed(4, &QUIET));
        assert_eq!(sound.take(1, format, Instant::now() + SPREAD), None);
    }

    #[test]
    fn speech_has_its_own_pace() {
        let mut sound = Sound::new(&[1; KEY], 5, Ipv4Addr::LOCALHOST.into(), None, HOLD_SPEECH, false);
        sound.receive(&mut packed(0, &QUIET));
        // A second later the iPhone is at packet 50, so this one is 200 ms late
        sound.made -= Duration::from_secs(1);
        sound.receive(&mut packed(40, &QUIET));

        let line = timings::line().unwrap();
        let (_, longest) = line.rsplit_once(" ").unwrap();
        assert!(longest.parse::<f32>().unwrap() >= 200.0, "{line}");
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
