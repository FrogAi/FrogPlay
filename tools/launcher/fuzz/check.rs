//! Fuzzes the launcher's check of the body the PC sends, with cargo-fuzz: it never fails on any input, refuses what
//! the key didn't sign, and gives back whole any program the key signed.

#![no_main]

use ed25519_dalek::{SECRET_KEY_LENGTH, SigningKey};
use libfuzzer_sys::fuzz_target;

use launcher::NONCE;

fuzz_target!(|data: &[u8]| {
    let key = SigningKey::from_bytes(&[1; SECRET_KEY_LENGTH]);
    let public = key.verifying_key();

    let nonce = [7; NONCE];
    let signed = [nonce.as_slice(), &launcher::sign(&key, &nonce, data)].concat();

    assert_eq!(launcher::check(&public, data), None);
    assert_eq!(launcher::check(&public, &signed), Some(data));
});
