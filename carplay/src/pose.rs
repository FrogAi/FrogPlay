//! Poses as an iPhone on a cable: what the car reads about it, and what it's asked before the swap of roles. The
//! description is from a real one's printout (an iPhone 4S, https://pastebin.com/h6i8WSdY). The version is an iPhone
//! 7's, and like newer ones it has a third setting of the network. Linux's raw gadget passes on every request, and only
//! has a call that waits for the next one.

use std::ffi::c_int;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::{io, iter};

use crate::linux::ioctl;

// The raw gadget's calls and news, by Linux's include/uapi/linux/usb/raw_gadget.h
const CLOSE: c_int = 0x4004_5506;
const NEXT: c_int = 0x8008_5502u32 as c_int;
const OPEN: c_int = 0x4009_5505;
const READ: c_int = 0xc008_5504u32 as c_int;
const REFUSE: c_int = 0x550c;
const RUN: c_int = 0x5501;
const TAKE: c_int = 0x4101_5500;
const WRITE: c_int = 0x4008_5503;
const DISCONNECTED: u32 = 6;
const REQUEST: u32 = 2;
const RESET: u32 = 5;
// The two names and the speed that it takes a port with
const NAME: usize = 128;
const HIGH_SPEED: u8 = 3;
// Has an answer that's shorter than what was asked for end with an empty packet where the car couldn't tell otherwise
const SHORT: u16 = 1;

// In a request's first byte, for an answer that goes to the car
const TO_CAR: u8 = 0x80;
// The first two bytes of a request, by USB 2.0, chapter 9.4, and the last three by what cars ask an iPhone
const DESCRIPTION: [u8; 2] = [0x80, 6];
const CONFIGURATION: [u8; 2] = [0x80, 8];
const SET_CONFIGURATION: [u8; 2] = [0, 9];
const SET_INTERFACE: [u8; 2] = [1, 11];
const ABILITIES: [u8; 2] = [0xc0, 0x53];
const POWER: [u8; 2] = [0x40, 0x40];
const SWAP: [u8; 2] = [0x40, 0x51];
/// Into USB recovery, for the PC. No car asks for it, and an iPhone refuses it (chosen)
pub const RECOVER: [u8; 2] = [0x40, 0xee];

// CarPlay with a swap of roles
const CAN: [u8; 4] = [1, 0, 0, 0];

// The kinds of descriptions, by USB 2.0, table 9-5
const ENDPOINT: u8 = 5;
const INTERFACE: u8 = 4;

const DEVICE: [u8; 18] = [18, 1, 0, 2, 0, 0, 0, 64, 0xac, 0x05, 0xa8, 0x12, 0x01, 0x09, 1, 2, 3, 4];
const CONFIGURATIONS: [&[&[u8]]; 4] = [&[PHOTOS], &[SOUND, REPORTS], &[PHOTOS, SYNC], &[PHOTOS, SYNC, NETWORK]];
const NETWORK: &[u8] = &[
    9, 4, 2, 0, 0, 0xff, 0xfd, 1, 0,
    9, 4, 2, 1, 2, 0xff, 0xfd, 1, 0,
    7, 5, 0x86, 2, 0, 2, 0,
    7, 5, 0x05, 2, 0, 2, 0,
    9, 4, 2, 2, 2, 0xff, 0xfd, 1, 0,
    7, 5, 0x86, 2, 0, 2, 0,
    7, 5, 0x05, 2, 0, 2, 0,
];
const PHOTOS: &[u8] = &[
    9, 4, 0, 0, 3, 6, 1, 1, 0,
    7, 5, 0x02, 2, 0, 2, 10,
    7, 5, 0x81, 2, 0, 2, 10,
    7, 5, 0x83, 3, 64, 0, 10,
];
const REPORTS: &[u8] = &[
    9, 4, 2, 0, 1, 3, 0, 0, 0,
    9, 0x21, 0x11, 1, 0, 1, 0x22, 208, 0,
    7, 5, 0x83, 3, 64, 0, 1,
];
const SOUND: &[u8] = &[
    9, 4, 0, 0, 0, 1, 1, 0, 0,
    9, 0x24, 1, 0, 1, 30, 0, 1, 1,
    12, 0x24, 2, 1, 1, 2, 2, 2, 3, 0, 0, 0,
    9, 0x24, 3, 2, 1, 1, 1, 1, 0,
    9, 4, 1, 0, 0, 1, 2, 0, 0,
    9, 4, 1, 1, 1, 1, 2, 0, 0,
    7, 0x24, 1, 2, 1, 1, 0,
    // Nine rates in Hz, of three bytes each, from 8000 to 48000
    35, 0x24, 2, 1, 2, 2, 16, 9, 0x40, 0x1f, 0, 0x11, 0x2b, 0, 0xe0, 0x2e, 0, 0x80, 0x3e, 0, 0x22, 0x56, 0, 0xc0,
    0x5d, 0, 0, 0x7d, 0, 0x44, 0xac, 0, 0x80, 0xbb, 0,
    9, 5, 0x81, 1, 192, 0, 4, 0, 0,
    7, 0x25, 1, 1, 0, 0, 0,
];
const SYNC: &[u8] = &[
    9, 4, 1, 0, 2, 0xff, 0xfe, 2, 0,
    7, 5, 0x04, 2, 0, 2, 0,
    7, 5, 0x85, 2, 0, 2, 0,
];

const SERIAL: u8 = 3;
// The first configuration's, and the others' are behind it
const FIRST_CONFIGURATION: u8 = 5;
const NAMES: [(u8, &str); 6] = [
    (1, "Apple Inc."),
    (2, "iPhone"),
    (5, "PTP"),
    (6, "iPod USB Interface"),
    (7, "PTP + Apple Mobile Device"),
    (8, "PTP + Apple Mobile Device + Apple USB Ethernet"),
];

pub struct Iphone {
    // What the car set, 0 before it has
    configuration: u8,

    // The last question that got no answer
    unknown: [u8; 4],

    // The numbers of the endpoints that are open
    open: Vec<c_int>,

    serial: String,

    port: File,
}

#[repr(C)]
struct News {
    kind: u32,
    size: u32,
    request: [u8; 8],
}

impl Iphone {
    /// Is an iPhone on `port` from now on, with `serial` for its number
    pub fn pose(port: &str, serial: &str) -> Self {
        let file = File::options().read(true).write(true).open("/dev/raw-gadget").unwrap();
        let driver = port.split('.').next().unwrap();
        let mut place = [0; 2 * NAME + 1];
        place[..driver.len()].copy_from_slice(driver.as_bytes());
        place[NAME..NAME + port.len()].copy_from_slice(port.as_bytes());
        place[2 * NAME] = HIGH_SPEED;
        // Linux only reads it
        linux(unsafe { ioctl(file.as_raw_fd(), TAKE, &place) });
        linux(unsafe { ioctl(file.as_raw_fd(), RUN, 0) });

        Self { configuration: 0, unknown: [0; 4], open: Vec::new(), serial: serial.into(), port: file }
    }

    /// Answers until there's a yes to a swap or to RECOVER, and says to which
    pub fn answer(&mut self) -> [u8; 2] {
        loop {
            let mut news = News { kind: 0, size: 8, request: [0; 8] };
            // Linux writes no more of the request than `size` says
            linux(unsafe { ioctl(self.port.as_raw_fd(), NEXT, &mut news) });
            match news.kind {
                DISCONNECTED | RESET => self.start_over(),
                REQUEST => {
                    let [direction, what, ..] = news.request;
                    if self.take(news.request) && [RECOVER, SWAP].contains(&[direction, what]) {
                        return [direction, what];
                    }
                }
                _ => {}
            }
        }
    }

    // An endpoint that's open says "nothing yet", and one that isn't says nothing at all. That's the fifth one's case,
    // since the port has four each way. Only configurations 3 and 4 have it, and the Lexus picks 2
    fn configure(&mut self, number: u8) {
        self.start_over();
        self.configuration = number;

        for endpoint in endpoints(&description(number)) {
            let opened = unsafe { ioctl(self.port.as_raw_fd(), OPEN, &endpoint) };
            if opened < 0 {
                println!("the cable has no endpoint {:#04x}: {}", endpoint[2], io::Error::last_os_error());
            } else {
                self.open.push(opened);
            }
        }
    }

    // Whether it went out. The car gets no more than the `size` it asked for, and a yes is an answer of nothing
    fn send(&self, mut answer: Vec<u8>, size: usize) -> bool {
        let call;
        if size > 0 {
            call = WRITE;
        } else {
            call = READ;
        }
        let flags;
        if answer.len() < size {
            flags = SHORT;
        } else {
            flags = 0;
        }
        answer.truncate(size);

        let mut packet = vec![0; 2];
        packet.extend(flags.to_ne_bytes());
        packet.extend((answer.len() as u32).to_ne_bytes());
        packet.extend(answer);
        // Linux knows the packet's size from the packet
        unsafe { ioctl(self.port.as_raw_fd(), call, packet.as_mut_ptr()) >= 0 }
    }

    fn start_over(&mut self) {
        self.configuration = 0;
        for endpoint in self.open.drain(..) {
            linux(unsafe { ioctl(self.port.as_raw_fd(), CLOSE, endpoint) });
        }
    }

    // Whether that was a yes
    fn take(&mut self, [direction, what, low, high, .., size_low, size_high]: [u8; 8]) -> bool {
        let request = [direction, what];
        let size = u16::from_le_bytes([size_low, size_high]);

        let answer = match request {
            // None of the known ones bring anything with them
            _ if direction & TO_CAR == 0 && size > 0 => None,
            ABILITIES => Some(CAN.to_vec()),
            CONFIGURATION => Some(vec![self.configuration]),
            DESCRIPTION => described(high, low, &self.serial),
            POWER | RECOVER | SET_INTERFACE | SWAP => Some(Vec::new()),
            SET_CONFIGURATION if usize::from(low) <= CONFIGURATIONS.len() => {
                self.configure(low);
                Some(Vec::new())
            }
            _ => None,
        };

        let question = [direction, what, high, low];
        // Said once, since Windows goes on asking one every 5 seconds
        if answer.is_none() && question != self.unknown {
            println!("the car asks for {direction:02x}.{what:02x} {high:02x}{low:02x}, which isn't there");
            self.unknown = question;
        } else if request == ABILITIES {
            println!("a car asks whether this is an iPhone for CarPlay");
        }

        // An answer fails when the car has started over since it asked. Linux refuses every later request then, until
        // this one is refused
        let sent = answer.is_some_and(|answer| self.send(answer, size.into()));
        if !sent {
            unsafe { ioctl(self.port.as_raw_fd(), REFUSE, 0) };
        }

        sent
    }
}

// A configuration with its interfaces
fn description(number: u8) -> Vec<u8> {
    let Some(place) = number.checked_sub(1) else {
        return Vec::new();
    };
    let interfaces = CONFIGURATIONS[usize::from(place)].concat();
    let count = parts(&interfaces).filter(|part| part[1] == INTERFACE && part[3] == 0).count() as u8;
    let size = (9 + interfaces.len() as u16).to_le_bytes();

    // With a battery of its own, and up to 500 mA from the car, in steps of 2
    [&[9, 2, size[0], size[1], count, number, FIRST_CONFIGURATION + place, 0xc0, 250], &interfaces[..]].concat()
}

fn described(kind: u8, number: u8, serial: &str) -> Option<Vec<u8>> {
    match kind {
        1 => Some(DEVICE.to_vec()),
        2 if usize::from(number) < CONFIGURATIONS.len() => Some(description(number + 1)),
        // The language of the names, which is English
        3 if number == 0 => Some(vec![4, 3, 9, 4]),
        3 => {
            let name = match number {
                SERIAL => serial,
                _ => NAMES.iter().find(|(known, _)| *known == number)?.1,
            };
            let letters: Vec<_> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();

            Some([&[2 + letters.len() as u8, 3], &letters[..]].concat())
        }
        _ => None,
    }
}

// Those of each interface's first setting, as long as Linux takes them
fn endpoints(configuration: &[u8]) -> Vec<[u8; 9]> {
    let mut first = false;

    parts(configuration).filter_map(|part| {
        if part[1] == INTERFACE {
            first = part[3] == 0;
        }
        (first && part[1] == ENDPOINT).then(|| {
            let mut endpoint = [0; 9];
            endpoint[..part.len()].copy_from_slice(part);
            endpoint
        })
    }).collect()
}

fn linux(result: c_int) {
    assert!(result >= 0, "{}", io::Error::last_os_error());
}

// Each begins with its size and its kind
fn parts(mut description: &[u8]) -> impl Iterator<Item = &[u8]> {
    iter::from_fn(move || {
        let (part, rest) = description.split_at((*description.first()?).into());
        description = rest;
        Some(part)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_in_two_bytes_for_each_letter() {
        assert_eq!(described(3, 5, "").unwrap(), [8, 3, b'P', 0, b'T', 0, b'P', 0]);
        assert_eq!(described(3, SERIAL, "07").unwrap(), [6, 3, b'0', 0, b'7', 0]);
        assert_eq!(described(3, 4, ""), None);
    }

    // The Lexus read these sizes from the software that it works with, and all but the last are an iPhone 4S's too
    #[test]
    fn configurations_are_as_long_as_an_iphones() {
        let read: Vec<_> = (0..4).map(|number| described(2, number, "").unwrap()).collect();

        assert_eq!(read.iter().map(Vec::len).collect::<Vec<_>>(), [39, 149, 62, 117]);
        assert_eq!(read.iter().map(|configuration| configuration[4]).collect::<Vec<_>>(), [1, 3, 2, 3]);
        assert_eq!(described(2, 4, ""), None);
    }

    #[test]
    fn only_the_first_settings_endpoints_open() {
        let open = |number| endpoints(&description(number)).iter().map(|endpoint| endpoint[2]).collect::<Vec<_>>();

        assert_eq!(open(0), []);
        assert_eq!(open(2), [0x83]);
        assert_eq!(open(4), [0x02, 0x81, 0x83, 0x04, 0x85]);
    }
}
