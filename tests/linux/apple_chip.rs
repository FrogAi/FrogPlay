//! Reads Apple's authentication chip and has it sign challenges, packed as `init`, as often as its argument says. It
//! ends in USB recovery, with what the chip answered in Linux's kept log.

#[path = "../../carplay/src/apple_chip.rs"]
mod apple_chip;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;
mod watchdog;

use std::fs::File;
use std::io::Read;
use std::time::{Duration, Instant};
use std::{env, thread};

use apple_chip::{Chip, PROTOCOL};

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn timed<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = work();
    println!("{what} took {} us", start.elapsed().as_micros());

    result
}

// All that never changes: its versions and its number
fn versions(chip: &mut Chip) -> Vec<Vec<u8>> {
    [(0, 1), (1, 1), (2, 1), (3, 1), (4, 4)].map(|(register, size)| chip.read(register, size)).to_vec()
}

fn main() {
    let times: u32 = env::args().nth(1).unwrap().parse().unwrap();

    set_up::set_up();
    let mut watchdog = watchdog::open_watchdog();
    let mut chip = Chip::open();

    let versions = timed("the first read", || versions(&mut chip));
    println!("versions {}", hex(&versions.concat()));
    let certificate = chip.certificate();
    for part in certificate.chunks(128) {
        println!("certificate {}", hex(part));
    }

    for number in 1..=times {
        assert!(self::versions(&mut chip) == versions, "the versions changed at read {number}");
        let again = timed(&format!("certificate {number}"), || chip.certificate());
        assert!(again == certificate, "the certificate changed at read {number}");
    }

    let mut challenge;
    if versions[usize::from(PROTOCOL)] == [2] {
        challenge = vec![0; 20];
    } else {
        challenge = vec![0; 32];
    }
    for number in 1..=times {
        File::open("/dev/urandom").unwrap().read_exact(&mut challenge).unwrap();
        let signature = timed(&format!("signature {number}"), || chip.sign(&challenge));
        println!("signed {} {}", hex(&challenge), hex(&signature));
        watchdog::feed(&mut watchdog);
    }

    // How long the chip needs to wake up again, if it goes to sleep by itself
    for pause in [0, 10, 100, 1000, 5000] {
        thread::sleep(Duration::from_millis(pause));
        timed(&format!("a read after {pause} ms"), || chip.read(PROTOCOL, 1));
    }

    assert!(self::versions(&mut chip) == versions && chip.certificate() == certificate, "what the chip stores changed");
    println!("the chip's test is done");
    watchdog::hang();
}
