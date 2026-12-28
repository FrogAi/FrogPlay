//! The iPhone's screen: a stream of packets that each hold one picture, or the settings that the next pictures need.

use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::mem;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::time::Instant;

use crate::line;
use crate::linux::Waits;
use crate::secrecy::{self, Cipher, TAG};
use crate::timings;

/// What each packet begins with: the length of the rest, its kind, when the picture is from, and in settings its size
pub const HEADER: usize = 128;

/// Where it says the kind, behind the length of the rest
pub const KIND: usize = 4;
const TIME: usize = 8;
/// Where an iPhone's settings have how wide and how high the picture is
pub const SIZES: [usize; 3] = [16, 40, 56];
/// The kinds that count. The others only say that the iPhone is still there
pub const PICTURE: u8 = 0;
pub const SETTINGS: u8 = 1;
// The most that's taken (chosen). One of the car's 1280 by 480 pictures has 0.9 MB before it's packed
const LONGEST: usize = 2 << 20;

pub struct Screen {
    // Whether all of the packet is there
    is_whole: bool,

    // How much of the packet is there
    filled: usize,

    // When the packet's first bytes came
    began: Instant,

    calls: TcpListener,
    cipher: Cipher,
    // What's coming in, or waits to go on once it's whole
    packet: Vec<u8>,
    stream: Option<File>,
}

impl Screen {
    /// `number` is the iPhone's name for the stream
    pub fn new(secret: &[u8], number: i64) -> Self {
        let cipher = Cipher::new(secrecy::stream_key(secret, number), [0; 8]);

        Self {
            is_whole: false,

            filled: 0,

            began: Instant::now(),

            calls: line::listener((Ipv4Addr::UNSPECIFIED, 0)).unwrap(),
            cipher,
            packet: vec![],
            stream: None,
        }
    }

    /// Where the iPhone sends it
    pub fn port(&self) -> u16 {
        self.calls.local_addr().unwrap().port()
    }

    /// The next packet, opened. Until it's taken no other comes in, so the iPhone has to wait
    pub fn take(&mut self) -> Option<Vec<u8>> {
        if !mem::take(&mut self.is_whole) {
            return None;
        }

        self.filled = 0;
        Some(mem::take(&mut self.packet))
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.calls);
        if let Some(stream) = &self.stream && !self.is_whole {
            waits.readable(stream);
        }
    }

    pub fn work(&mut self, iphone: IpAddr) -> io::Result<()> {
        while let Some((stream, from)) = line::called(&self.calls) {
            if from == iphone {
                self.stream = Some(stream.into());
            }
        }

        while !self.is_whole {
            let mut size = HEADER;
            if self.filled >= HEADER {
                // The dongle's own numbers end where this one does
                size = size.saturating_add(u32::from_le_bytes(*self.packet.first_chunk().unwrap()) as usize);
            }
            if size > LONGEST {
                return Err(io::Error::other(format!("a picture has {size} bytes")));
            }
            if self.filled == size {
                self.open()?;
                continue;
            }

            let Some(stream) = &mut self.stream else {
                break;
            };
            self.packet.resize(size, 0);
            match stream.read(&mut self.packet[self.filled..]) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(count) => {
                    if self.filled == 0 {
                        self.began = Instant::now();
                    }
                    self.filled += count;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
        }

        Ok(())
    }

    // Only pictures are encrypted
    fn open(&mut self) -> io::Result<()> {
        let (header, body) = self.packet.split_at_mut(HEADER);
        match header[KIND] {
            PICTURE if !body.is_empty() => {
                let size = self.cipher.open(header, body).ok_or(io::Error::other("a picture doesn't open"))?.len();
                header[..KIND].copy_from_slice(&(size as u32).to_le_bytes());
                self.packet.truncate(self.packet.len() - TAG);
                self.is_whole = true;
                timings::since("picture over Wi-Fi", self.began);
            }
            SETTINGS => self.is_whole = true,
            _ => self.filled = 0,
        }

        Ok(())
    }
}

/// Says when the picture in a packet is from
pub fn set_time(packet: &mut [u8], time: u64) {
    packet[TIME..TIME + 8].copy_from_slice(&time.to_le_bytes());
}

/// When the picture in a packet is from, by the iPhone's clock. Settings have none
pub fn time(packet: &[u8]) -> Option<u64> {
    let time = u64::from_le_bytes(packet[TIME..TIME + 8].try_into().unwrap());

    (packet[KIND] == PICTURE).then_some(time)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpStream;
    use std::thread;
    use std::time::Duration;

    use super::*;

    const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const SECRET: [u8; 32] = [5; 32];

    fn packet(kind: u8, time: u64, body: &[u8]) -> Vec<u8> {
        let mut packet = vec![0; HEADER];
        packet[..KIND].copy_from_slice(&(body.len() as u32).to_le_bytes());
        packet[KIND] = kind;
        packet[TIME..TIME + 8].copy_from_slice(&time.to_le_bytes());
        packet.extend(body);

        packet
    }

    // As the iPhone sends it: its header says how long it is with the tag
    fn sealed(cipher: &mut Cipher, packet: &[u8]) -> Vec<u8> {
        let mut header = packet[..HEADER].to_vec();
        let mut body = packet[HEADER..].to_vec();
        header[..KIND].copy_from_slice(&((body.len() + TAG) as u32).to_le_bytes());
        cipher.seal(&header, &mut body);

        [header, body].concat()
    }

    fn whole(screen: &mut Screen) -> io::Result<Vec<u8>> {
        for _ in 0..1000 {
            screen.work(LOCAL)?;
            if let Some(packet) = screen.take() {
                return Ok(packet);
            }
            thread::sleep(Duration::from_millis(1));
        }

        panic!("no packet came");
    }

    #[test]
    fn a_changed_or_endless_picture_ends_it() {
        let mut cipher = Cipher::new(secrecy::stream_key(&SECRET, 1), [0; 8]);
        let mut changed = sealed(&mut cipher, &packet(PICTURE, 0, &[1; 50]));
        changed[HEADER + 1] ^= 1;
        let mut endless = packet(PICTURE, 0, &[]);
        endless[..KIND].copy_from_slice(&[0xff; KIND]);

        for bad in [changed, endless] {
            let mut screen = Screen::new(&SECRET, 1);
            TcpStream::connect((LOCAL, screen.port())).unwrap().write_all(&bad).unwrap();
            assert!(whole(&mut screen).is_err());
        }
    }

    #[test]
    fn it_opens_pictures_from_any_parts() {
        let mut screen = Screen::new(&SECRET, -7);
        let mut iphone = TcpStream::connect((LOCAL, screen.port())).unwrap();
        let mut cipher = Cipher::new(secrecy::stream_key(&SECRET, -7), [0; 8]);

        let [settings, first, second] =
            [packet(SETTINGS, 0, b"avcC"), packet(PICTURE, 9, &[1; 5000]), packet(PICTURE, 10, &[2; 3])];
        let sent = [
            settings.clone(), sealed(&mut cipher, &first), packet(2, 0, &[]), packet(5, 0, &[7; 30]),
            sealed(&mut cipher, &second)].concat();
        let sender = thread::spawn(move || {
            for part in sent.chunks(777) {
                iphone.write_all(part).unwrap();
                thread::sleep(Duration::from_millis(1));
            }
            iphone
        });

        assert_eq!([(); 3].map(|()| whole(&mut screen).unwrap()), [settings, first.clone(), second]);
        assert_eq!(time(&first), Some(9));

        // It hangs up
        drop(sender.join().unwrap());
        assert!((0..1000).any(|_| {
            thread::sleep(Duration::from_millis(1));
            screen.work(LOCAL).is_err()
        }));
    }

    #[test]
    fn it_times_a_picture_from_its_first_byte() {
        let mut screen = Screen::new(&SECRET, 1);
        let mut iphone = TcpStream::connect((LOCAL, screen.port())).unwrap();
        let mut cipher = Cipher::new(secrecy::stream_key(&SECRET, 1), [0; 8]);

        let sent = sealed(&mut cipher, &packet(PICTURE, 0, &[1; 50]));
        // The one before is long over
        screen.began -= Duration::from_secs(100);
        iphone.write_all(&sent[..1]).unwrap();
        while screen.filled == 0 {
            screen.work(LOCAL).unwrap();
        }
        thread::sleep(Duration::from_millis(20));
        iphone.write_all(&sent[1..]).unwrap();
        whole(&mut screen).unwrap();

        let line = timings::line().unwrap();
        let (_, longest) = line.rsplit_once(" ").unwrap();
        assert!((20.0..100_000.0).contains(&longest.parse::<f32>().unwrap()), "{line}");
    }
}
