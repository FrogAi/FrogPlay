//! The encryption of CarPlay over Wi-Fi: the keys, which all come from a secret that both sides have, and the pieces
//! that a connection carries. The names in the keys are HomeKit's (Apple's HomeKitADK) and LIVI's, which agree.

use std::io;

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::hkdf::{HKDF_SHA512, Salt};

/// As long as every key and secret here
pub const KEY: usize = 32;

const COUNT: usize = 8;
// The name of the key for what the iPhone sends in a stream
const FROM_IPHONE: &str = "DataStream-Output-Encryption-Key";
// And for what it gets there
const TO_IPHONE: &str = "DataStream-Input-Encryption-Key";
const LENGTH: usize = 2;
// The most in a piece of ours, as Apple's own code has it (HAP/HAPIPSecurityProtocol.h)
const PIECE: usize = 1024;

/// What's behind everything that's encrypted
pub const TAG: usize = 16;

/// What goes one way. Each part has a number, and only opens as the one it was
pub struct Cipher {
    /// Of the next part
    pub number: u64,

    key: LessSafeKey,
}

/// Both ways of a connection
pub struct Pieces {
    incoming: Cipher,
    outgoing: Cipher,
}

impl Cipher {
    /// The first number is zeros, or in the sign-in the message's name
    pub fn new(key: [u8; KEY], first: [u8; COUNT]) -> Self {
        let key = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key).unwrap());

        Self { number: u64::from_le_bytes(first), key }
    }

    /// Nothing, when `data` or `extra`, which goes along unencrypted, isn't what was sent
    pub fn open<'data>(&mut self, extra: &[u8], data: &'data mut [u8]) -> Option<&'data [u8]> {
        let number = self.next();

        self.key.open_in_place(number, Aad::from(extra), data).ok().map(|data| &*data)
    }

    /// The same for a part that says its own number
    pub fn open_as<'data>(&mut self, number: u64, extra: &[u8], data: &'data mut [u8]) -> Option<&'data [u8]> {
        self.number = number;

        self.open(extra, data)
    }

    pub fn seal(&mut self, extra: &[u8], data: &mut Vec<u8>) {
        let number = self.next();
        self.key.seal_in_place_append_tag(number, Aad::from(extra), data).unwrap();
    }

    fn next(&mut self) -> Nonce {
        let mut nonce = [0; NONCE_LEN];
        nonce[NONCE_LEN - COUNT..].copy_from_slice(&self.number.to_le_bytes());
        self.number = self.number.wrapping_add(1);

        Nonce::assume_unique_for_key(nonce)
    }
}

impl Pieces {
    /// For the connection that the iPhone asks on
    pub fn asked(secret: &[u8]) -> Self {
        Self::new(secret, "Control-Salt", ["Control-Write-Encryption-Key", "Control-Read-Encryption-Key"])
    }

    /// For the one that we ask on
    pub fn events(secret: &[u8]) -> Self {
        Self::new(secret, "Events-Salt", ["Events-Read-Encryption-Key", "Events-Write-Encryption-Key"])
    }

    /// Takes the whole pieces out of `data`, and gives what was in them
    pub fn open(&mut self, data: &mut Vec<u8>) -> io::Result<Vec<u8>> {
        let mut opened = Vec::new();
        while let Some((&length, rest)) = data.split_first_chunk::<LENGTH>() {
            let size = usize::from(u16::from_le_bytes(length)) + TAG;
            if rest.len() < size {
                break;
            }

            let piece = &mut data[LENGTH..LENGTH + size];
            let clear = self.incoming.open(&length, piece).ok_or(io::Error::other("a piece doesn't open"))?;
            opened.extend(clear);
            data.drain(..LENGTH + size);
        }

        Ok(opened)
    }

    pub fn seal(&mut self, data: &[u8]) -> Vec<u8> {
        let mut sealed = Vec::new();
        for part in data.chunks(PIECE) {
            let length = (part.len() as u16).to_le_bytes();
            let mut piece = part.to_vec();
            self.outgoing.seal(&length, &mut piece);
            sealed.extend(length);
            sealed.extend(piece);
        }

        sealed
    }

    /// For a stream with this number, both ways
    pub fn stream(secret: &[u8], number: i64) -> Self {
        Self::new(secret, &salt(number), [FROM_IPHONE, TO_IPHONE])
    }

    // The names are of the key for what comes in, and of the other
    fn new(secret: &[u8], salt: &str, names: [&str; 2]) -> Self {
        let [incoming, outgoing] = names.map(|name| Cipher::new(key(secret, salt, name), [0; COUNT]));

        Self { incoming, outgoing }
    }
}

pub fn key(secret: &[u8], salt: &str, name: &str) -> [u8; KEY] {
    let mut key = [0; KEY];
    let extracted = Salt::new(HKDF_SHA512, salt.as_bytes()).extract(secret);
    // Its length is what the cipher takes, so neither step can fail
    extracted.expand(&[name.as_bytes()], &CHACHA20_POLY1305).unwrap().fill(&mut key).unwrap();

    key
}

/// For what the car's microphone hears for the stream with this number
pub fn microphone_key(secret: &[u8], number: i64) -> [u8; KEY] {
    key(secret, &salt(number), TO_IPHONE)
}

/// For what the iPhone sends in the stream with this number
pub fn stream_key(secret: &[u8], number: i64) -> [u8; KEY] {
    key(secret, &salt(number), FROM_IPHONE)
}

// The number counts as one without a sign
fn salt(number: i64) -> String {
    format!("DataStream-Salt{}", number as u64)
}

#[cfg(test)]
impl Pieces {
    /// The iPhone's end
    pub fn turned(self) -> Self {
        Self { incoming: self.outgoing, outgoing: self.incoming }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    // RFC 7748, chapter 6.1. What follows from it was worked out by another program
    const SECRET: &str = "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742";

    const ANSWER: &[u8] = b"RTSP/1.0 200 OK\r\nCSeq: 2\r\n\r\n";

    pub fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
    }

    #[test]
    fn a_changed_piece_ends_it() {
        let mut ours = Pieces::asked(&hex(SECRET));
        let mut sealed = ours.seal(ANSWER);
        sealed[LENGTH] ^= 1;

        assert!(Pieces::asked(&hex(SECRET)).turned().open(&mut sealed).is_err());
    }

    #[test]
    fn keys_are_the_right_ones() {
        let secret = hex(SECRET);

        assert_eq!(
            key(&secret, "Control-Salt", "Control-Write-Encryption-Key").to_vec(),
            hex("55af022545eaa2dc8d998d047e055ec37025a759d96aef78d1523a832844b011"));
        assert_eq!(
            key(&secret, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info").to_vec(),
            hex("4088b4ce1491e289da3f5462e5faee3d061d2c3f8734cefeb0216982a7eb32a7"));
        // The iPhone writes half of the numbers as negative ones
        let number = 16383638551771759633_u64 as i64;
        assert_eq!(
            stream_key(&secret, number).to_vec(),
            hex("2fd26ad3ea352e8fec259b4f60d802c57014b9dd64b9aeeac117368119ec39f0"));
        assert_eq!(
            microphone_key(&secret, number).to_vec(),
            hex("b8eeb9b07d0cff31534e957d83926e4836100b961d9fc5bd07fc6d46d78e395f"));
    }

    #[test]
    fn long_answers_come_whole_from_any_parts() {
        let (mut ours, mut theirs) = (Pieces::asked(&hex(SECRET)), Pieces::asked(&hex(SECRET)).turned());
        let answer = vec![7; 3 * PIECE + 1];

        let (mut data, mut opened) = (Vec::new(), Vec::new());
        for part in ours.seal(&answer).chunks(700) {
            data.extend(part);
            opened.extend(theirs.open(&mut data).unwrap());
        }
        assert_eq!((opened, data), (answer, vec![]));
    }

    #[test]
    fn pieces_are_numbered() {
        let mut ours = Pieces::asked(&hex(SECRET));

        let first = "1c00c62e946db6a7a03c157ce7128cc507948326f1c18d49d4ee650978a1fe4ebefedffc38fab93b656a9c624795";
        assert_eq!(ours.seal(ANSWER), hex(first));
        let second = "1c00799d945160500cfb9ea6da08f61e51859d2e7dd092ad09c69b9222567daba338dbfddabbc6f3eb51b583b214";
        assert_eq!(ours.seal(ANSWER), hex(second));
    }
}
