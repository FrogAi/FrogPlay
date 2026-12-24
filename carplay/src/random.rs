//! What only has to be random. Linux makes a program wait for the first numbers of a start.

use aws_lc_rs::rand;

pub fn bytes<const SIZE: usize>() -> [u8; SIZE] {
    let mut bytes = [0; SIZE];
    rand::fill(&mut bytes).unwrap();

    bytes
}

/// Hexadecimal ones, two for each byte
pub fn digits<const BYTES: usize>() -> String {
    bytes::<BYTES>().iter().map(|byte| format!("{byte:02X}")).collect()
}

pub fn uuid() -> String {
    let digits = digits::<16>();

    [&digits[..8], &digits[8..12], &digits[12..16], &digits[16..20], &digits[20..]].join("-")
}
