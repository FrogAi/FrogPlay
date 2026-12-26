//! What only has to be random. The first number of a program takes a second on the dongle, since the library first
//! gathers it from the processor's own noise, and in a new dongle Linux makes it wait too.

use std::thread;

use aws_lc_rs::rand;

use crate::linux;

pub fn bytes<const SIZE: usize>() -> [u8; SIZE] {
    let mut bytes = [0; SIZE];
    rand::fill(&mut bytes).unwrap();

    bytes
}

/// Hexadecimal ones, two for each byte
pub fn digits<const BYTES: usize>() -> String {
    bytes::<BYTES>().iter().map(|byte| format!("{byte:02X}")).collect()
}

/// Has the first number behind it by the time that one is needed, in the time that nothing else wants
pub fn prepare() {
    thread::spawn(|| {
        linux::step_back();
        bytes::<1>();
    });
}

pub fn uuid() -> String {
    let digits = digits::<16>();

    [&digits[..8], &digits[8..12], &digits[12..16], &digits[16..20], &digits[20..]].join("-")
}
