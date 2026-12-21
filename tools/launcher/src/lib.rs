//! What the PC sends the dongle's launcher: a program, then a signature by the PC's key over the nonce the launcher
//! handed out and the program. The nonce makes each signature good for one launch.

use ed25519_dalek::{SIGNATURE_LENGTH, Signature, Signer, SigningKey, VerifyingKey};

// 256 bits, as long as Ed25519's own keys (chosen)
pub const NONCE: usize = 32;

/// Gives back the program in `signed`, which is the nonce followed by what the PC sent, if the PC's key signed it
pub fn check<'a>(key: &VerifyingKey, signed: &'a [u8]) -> Option<&'a [u8]> {
    let (message, signature) = signed.split_last_chunk::<SIGNATURE_LENGTH>()?;
    key.verify_strict(message, &Signature::from_bytes(signature)).ok()?;

    message.get(NONCE..)
}

/// What the PC sends to have `program` launched with `nonce`
pub fn sign(key: &SigningKey, nonce: &[u8; NONCE], program: &[u8]) -> Vec<u8> {
    let signature = key.sign(&[nonce, program].concat());

    [program, &signature.to_bytes()].concat()
}

#[cfg(test)]
mod tests {
    use std::array;

    use ed25519_dalek::SECRET_KEY_LENGTH;

    use super::*;

    const NONCE_SENT: [u8; NONCE] = [7; NONCE];
    const PROGRAM: &[u8] = b"#!/bin/sh\necho launched\n";

    fn bytes<const LENGTH: usize>(hex: &str) -> [u8; LENGTH] {
        assert_eq!(hex.len(), 2 * LENGTH);

        array::from_fn(|index| u8::from_str_radix(&hex[2 * index..][..2], 16).unwrap())
    }

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; SECRET_KEY_LENGTH])
    }

    fn signed(nonce: &[u8; NONCE], body: &[u8]) -> Vec<u8> {
        [nonce.as_slice(), body].concat()
    }

    #[test]
    fn gives_back_a_signed_program() {
        let body = sign(&key(1), &NONCE_SENT, PROGRAM);

        assert_eq!(check(&key(1).verifying_key(), &signed(&NONCE_SENT, &body)), Some(PROGRAM));
    }

    #[test]
    fn matches_rfc_8032() {
        // TEST SHA(abc), from its section 7.1, with the message split into a nonce and a program
        let key = SigningKey::from_bytes(&bytes("833fe62409237b9d62ec77587520911e9a759cec1d19755b7da901b96dca3d42"));

        let nonce: [u8; NONCE] = bytes("ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a");
        let program: [u8; 32] = bytes("2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f");
        let public: [u8; 32] = bytes("ec172b93ad5e563bf4932c70e1245034c35467ef2efd4d64ebf819683467e2bf");
        let signature: [u8; SIGNATURE_LENGTH] = bytes(concat!(
            "dc2a4459e7369633a52b1bf277839a00201009a3efbf3ecb69bea2186c26b589",
            "09351fc9ac90b3ecfdfbc7c66431e0303dca179c138ac17ad9bef1177331a704"));

        let body = sign(&key, &nonce, &program);

        assert_eq!(key.verifying_key().to_bytes(), public);
        assert_eq!(body, [program.as_slice(), &signature].concat());
        assert_eq!(check(&key.verifying_key(), &signed(&nonce, &body)), Some(program.as_slice()));
    }

    #[test]
    fn refuses_another_key() {
        let body = sign(&key(2), &NONCE_SENT, PROGRAM);

        assert_eq!(check(&key(1).verifying_key(), &signed(&NONCE_SENT, &body)), None);
    }

    #[test]
    fn refuses_another_nonce() {
        let body = sign(&key(1), &[8; NONCE], PROGRAM);

        assert_eq!(check(&key(1).verifying_key(), &signed(&NONCE_SENT, &body)), None);
    }

    #[test]
    fn refuses_any_changed_byte() {
        let body = sign(&key(1), &NONCE_SENT, PROGRAM);

        let public = key(1).verifying_key();

        for index in 0..body.len() {
            let mut changed = body.clone();
            changed[index] ^= 1;

            assert_eq!(check(&public, &signed(&NONCE_SENT, &changed)), None, "byte {index}");
        }
    }

    #[test]
    fn refuses_too_short() {
        let public = key(1).verifying_key();

        for length in 0..NONCE + SIGNATURE_LENGTH {
            assert_eq!(check(&public, &vec![0; length]), None, "{length} bytes");
        }
    }
}
