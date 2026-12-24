//! Apple's authentication chip, which signs what an iPhone or a car sends. Only a challenge, its length, the length of
//! the signature and the word to make it are ever written, which the chip forgets without power, and never anything
//! that it stores.

use std::ffi::{c_int, c_ulong};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::thread;
use std::time::Duration;

const ADDRESS: c_ulong = 0x11;
// From Linux's include/uapi/linux/i2c-dev.h
const I2C_SLAVE: c_int = 0x0703;

// The chip's own numbers, how often to ask again and for how long are from Apple's HomeKitADK, its
// HAP/HAPMFiHWAuth+Types.h and PAL/POSIX/HAPPlatformMFiHWAuth.c
const CERTIFICATE: u8 = 0x31;
const CERTIFICATE_LENGTH: u8 = 0x30;
const CHALLENGE: u8 = 0x21;
const CHALLENGE_LENGTH: u8 = 0x20;
const CONTROL: u8 = 0x10;
const ERROR: u8 = 0x05;
pub const PROTOCOL: u8 = 0x02;
const SIGNATURE: u8 = 0x12;
const SIGNATURE_LENGTH: u8 = 0x11;

const PART: usize = 128;
const RETRY: Duration = Duration::from_micros(500);
const TRIES: u32 = 1000;

unsafe extern "C" {
    fn ioctl(file: c_int, what: c_int, ...) -> c_int;
}

pub struct Chip(File);

impl Chip {
    pub fn open() -> Self {
        let bus = File::options().read(true).write(true).open("/dev/i2c-2").unwrap();
        // The address is a plain number, and Linux keeps it for this file only
        let result = unsafe { ioctl(bus.as_raw_fd(), I2C_SLAVE, ADDRESS) };
        assert!(result == 0, "{}", io::Error::last_os_error());

        Self(bus)
    }

    pub fn certificate(&mut self) -> Vec<u8> {
        let length = self.length(CERTIFICATE_LENGTH);
        assert!((1..=10 * PART).contains(&length), "The certificate can't be {length} bytes");

        (0..length.div_ceil(PART))
            .flat_map(|part| self.read(CERTIFICATE + part as u8, PART.min(length - part * PART)))
            .collect()
    }

    /// Version 2, and not 3
    pub fn is_old(&mut self) -> bool {
        self.read(PROTOCOL, 1) == [2]
    }

    pub fn read(&mut self, register: u8, size: usize) -> Vec<u8> {
        let mut data = vec![0; size];
        self.ask(register, |bus| bus.write_all(&[register]));
        self.ask(register, |bus| bus.read_exact(&mut data));

        data
    }

    pub fn sign(&mut self, challenge: &[u8]) -> Vec<u8> {
        let old = self.is_old();
        let size;
        if old {
            size = 20;
        } else {
            size = 32;
        }
        // Linux cuts a very long write in pieces, and each piece would go to a register of its own
        assert!(challenge.len() == size, "a challenge of {} bytes isn't for this chip", challenge.len());

        if old {
            // Version 3 has fixed lengths, which can't be written
            self.write(CHALLENGE_LENGTH, &(size as u16).to_be_bytes());
            self.write(SIGNATURE_LENGTH, &(PART as u16).to_be_bytes());
        }
        self.write(CHALLENGE, challenge);
        self.write(CONTROL, &[1]);

        let state = self.read(CONTROL, 1);
        assert!(state == [0x10], "The chip didn't sign: state {state:02x?}, error {:02x?}", self.read(ERROR, 1));

        let length = self.length(SIGNATURE_LENGTH);
        self.read(SIGNATURE, length.min(PART))
    }

    // Until the chip answers, which it doesn't while it sleeps or works
    fn ask(&mut self, register: u8, mut once: impl FnMut(&mut File) -> io::Result<()>) {
        for _ in 0..TRIES {
            match once(&mut self.0) {
                Ok(()) => return,
                Err(_) => thread::sleep(RETRY),
            }
        }
        panic!("The chip didn't answer at {register:#04x}");
    }

    fn length(&mut self, register: u8) -> usize {
        let length = self.read(register, 2);

        u16::from_be_bytes([length[0], length[1]]).into()
    }

    fn write(&mut self, register: u8, data: &[u8]) {
        let message = [&[register], data].concat();
        self.ask(register, |bus| bus.write_all(&message));
    }
}
