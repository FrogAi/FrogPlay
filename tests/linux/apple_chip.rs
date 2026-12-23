//! Reads Apple's authentication chip and has it sign challenges, packed as `init`, as often as its argument says. It ends
//! in USB recovery, with what the chip answered in Linux's kept log. It writes only a challenge and the word to sign it, which the chip forgets
//! without power, and never anything that it stores.

mod set_up;
mod watchdog;

use std::ffi::{c_int, c_ulong};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};
use std::{env, thread};

use watchdog::{feed, hang, open_watchdog};

const ADDRESS: c_ulong = 0x11;
// From Linux's include/uapi/linux/i2c-dev.h
const I2C_SLAVE: c_int = 0x0703;

// The chip's own numbers, how often to ask again and for how long are from Apple's HomeKitADK, its
// HAP/HAPMFiHWAuth+Types.h and PAL/POSIX/HAPPlatformMFiHWAuth.c
const PROTOCOL: u8 = 0x02;
const ERROR: u8 = 0x05;
const CONTROL: u8 = 0x10;
const SIGNATURE_LENGTH: u8 = 0x11;
const SIGNATURE: u8 = 0x12;
const CHALLENGE_LENGTH: u8 = 0x20;
const CHALLENGE: u8 = 0x21;
const CERTIFICATE_LENGTH: u8 = 0x30;
const CERTIFICATE: u8 = 0x31;

const PART: usize = 128;
const RETRY: Duration = Duration::from_micros(500);
const TRIES: u32 = 1000;

unsafe extern "C" {
    fn ioctl(file: c_int, what: c_int, value: c_ulong) -> c_int;
}

struct Chip {
    bus: File,
    tries: u32,
}

impl Chip {
    fn open() -> Self {
        let bus = File::options().read(true).write(true).open("/dev/i2c-2").unwrap();
        // The address is a plain number, and Linux keeps it for this file only
        let result = unsafe { ioctl(bus.as_raw_fd(), I2C_SLAVE, ADDRESS) };
        assert!(result == 0, "{}", io::Error::last_os_error());

        Self { bus, tries: 0 }
    }

    // Until the chip answers, which it doesn't while it sleeps or works
    fn ask(&mut self, what: &str, mut once: impl FnMut(&mut File) -> io::Result<()>) {
        for _ in 0..TRIES {
            self.tries += 1;
            match once(&mut self.bus) {
                Ok(()) => return,
                Err(_) => thread::sleep(RETRY),
            }
        }
        panic!("The chip didn't answer: {what}");
    }

    fn certificate(&mut self) -> Vec<u8> {
        let length = self.read(CERTIFICATE_LENGTH, 2);
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        assert!((1..=10 * PART).contains(&length), "The certificate can't be {length} bytes");

        (0..length.div_ceil(PART))
            .flat_map(|part| self.read(CERTIFICATE + part as u8, PART.min(length - part * PART)))
            .collect()
    }

    fn read(&mut self, register: u8, size: usize) -> Vec<u8> {
        let mut data = vec![0; size];
        self.ask(&format!("register {register:#04x}"), |bus| bus.write_all(&[register]));
        self.ask(&format!("reading {register:#04x}"), |bus| bus.read_exact(&mut data));

        data
    }

    fn sign(&mut self, challenge: &[u8]) -> Vec<u8> {
        if self.read(PROTOCOL, 1) == [2] {
            // Version 3 has fixed lengths, which can't be written
            self.write(CHALLENGE_LENGTH, &(challenge.len() as u16).to_be_bytes());
            self.write(SIGNATURE_LENGTH, &(PART as u16).to_be_bytes());
        }
        self.write(CHALLENGE, challenge);
        self.write(CONTROL, &[1]);

        let state = self.read(CONTROL, 1);
        assert!(state == [0x10], "The chip didn't sign: state {state:02x?}, error {:02x?}", self.read(ERROR, 1));

        let length = self.read(SIGNATURE_LENGTH, 2);
        self.read(SIGNATURE, usize::from(u16::from_be_bytes([length[0], length[1]])).min(PART))
    }

    // All that never changes: its versions and its number
    fn versions(&mut self) -> Vec<Vec<u8>> {
        [(0, 1), (1, 1), (2, 1), (3, 1), (4, 4)].map(|(register, size)| self.read(register, size)).to_vec()
    }

    fn write(&mut self, register: u8, data: &[u8]) {
        let message = [&[register], data].concat();
        self.ask(&format!("writing {register:#04x}"), |bus| bus.write_all(&message));
    }
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn timed<T>(what: &str, chip: &mut Chip, work: impl FnOnce(&mut Chip) -> T) -> T {
    chip.tries = 0;
    let start = Instant::now();
    let result = work(chip);
    println!("{what} took {} us and {} tries", start.elapsed().as_micros(), chip.tries);

    result
}

fn main() {
    let times: u32 = env::args().nth(1).unwrap().parse().unwrap();

    set_up::set_up();
    let mut watchdog = open_watchdog();
    let mut chip = Chip::open();

    let versions = timed("the first read", &mut chip, Chip::versions);
    println!("versions {}", hex(&versions.concat()));
    let certificate = chip.certificate();
    for part in certificate.chunks(PART) {
        println!("certificate {}", hex(part));
    }

    for number in 1..=times {
        assert!(chip.versions() == versions, "the versions changed at read {number}");
        let again = timed(&format!("certificate {number}"), &mut chip, Chip::certificate);
        assert!(again == certificate, "the certificate changed at read {number}");
    }

    let mut challenge = if versions[usize::from(PROTOCOL)] == [2] { vec![0; 20] } else { vec![0; 32] };
    for number in 1..=times {
        File::open("/dev/urandom").unwrap().read_exact(&mut challenge).unwrap();
        let signature = timed(&format!("signature {number}"), &mut chip, |chip| chip.sign(&challenge));
        println!("signed {} {}", hex(&challenge), hex(&signature));
        feed(&mut watchdog);
    }

    // How long the chip needs to wake up again, if it goes to sleep by itself
    for pause in [0, 10, 100, 1000, 5000] {
        thread::sleep(Duration::from_millis(pause));
        timed(&format!("a read after {pause} ms"), &mut chip, |chip| chip.read(PROTOCOL, 1));
    }

    assert!(chip.versions() == versions && chip.certificate() == certificate, "what the chip stores changed");
    println!("the chip's test is done");
    hang();
}
