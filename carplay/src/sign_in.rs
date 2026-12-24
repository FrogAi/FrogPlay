//! Signs the iPhone in on its CarPlay connection: the pairing on the first one, the short check on each, and the proof
//! that Apple's chip is here. The first two are HomeKit's (Apple's HomeKitADK, HAP/HAPPairing*.c), with a password that
//! never changes. The car proves that it has the chip in the same way, and then takes a key from us.

use std::mem;

use aws_lc_rs::agreement::{self, PrivateKey, X25519};
use aws_lc_rs::cipher::{AES_128, EncryptingKey, EncryptionContext, UnboundCipherKey};
use aws_lc_rs::digest::{self, Context, SHA1_FOR_LEGACY_USE_ONLY, SHA256};
use aws_lc_rs::rand;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

use crate::password::Password;
use crate::secrecy::{self, Cipher, KEY};

const PASSWORD: &str = "3939";
const USER: &str = "Pair-Setup";

// What a message is made of, each with its kind and length in front
const ENCRYPTED: u8 = 5;
const ERROR: u8 = 7;
const FLAGS: u8 = 19;
const ID: u8 = 1;
const METHOD: u8 = 0;
const PROOF: u8 = 4;
const PUBLIC: u8 = 3;
const SALT: u8 = 2;
const SIGNATURE: u8 = 10;
const STATE: u8 = 6;

const UNAVAILABLE: u8 = 6;
const WRONG: u8 = 2;

// As long as a UUID in letters, the longest that HomeKit takes
const LONGEST_ID: usize = 36;

/// As long as the key of a session with the car
pub const SESSION_KEY: usize = 16;

/// What the car is asked for its proof with
pub struct Asking {
    key: PrivateKey,
    ours: [u8; KEY],
}

pub struct Iphone {
    id: Vec<u8>,
    key: [u8; KEY],
}

pub struct SignIn {
    id: String,
    iphone: Option<Iphone>,
    key: Ed25519KeyPair,
}

/// How far one connection has come
pub struct Steps {
    may_pair: bool,

    check: Option<Check>,
    pairing: Pairing,
}

// Between the two halves of the short check
struct Check {
    ours: [u8; KEY],
    secret: [u8; KEY],
    theirs: [u8; KEY],
}

enum Pairing {
    Asked(Box<Password>),
    Nothing,
    Proven([u8; 64]),
}

impl Iphone {
    /// As `kept` gave it
    pub fn new(kept: &[u8]) -> Option<Self> {
        let (&key, id) = kept.split_first_chunk()?;

        Some(Self { id: id.to_vec(), key })
    }

    fn kept(&self) -> Vec<u8> {
        [&self.key, self.id.as_slice()].concat()
    }

    fn signed(&self, parts: [&[u8]; 3], signature: &[u8]) -> Option<()> {
        UnparsedPublicKey::new(&ED25519, self.key).verify(&parts.concat(), signature).ok()
    }
}

impl SignIn {
    /// `id` is our UUID, and `key` the 32 random bytes that all our signatures come from
    pub fn new(id: &str, key: &[u8], iphone: Option<Iphone>) -> Self {
        Self { id: id.to_owned(), iphone, key: Ed25519KeyPair::from_seed_unchecked(key).unwrap() }
    }

    /// The answer in the short check, and with the last one the secret that the connection's keys come from
    pub fn check(&self, steps: &mut Steps, message: &[u8]) -> (Vec<u8>, Option<[u8; KEY]>) {
        let mut secret = None;
        let answer = match (step(message), steps.check.take()) {
            (1, _) => self.show(steps, message),
            (3, Some(check)) => self.checked(&check, message).map(|()| {
                secret = Some(check.secret);
                vec![]
            }),
            _ => None,
        };

        (answered(message, answer.ok_or(WRONG)), secret)
    }

    /// The answer in the pairing
    pub fn pair(&mut self, steps: &mut Steps, message: &[u8]) -> Vec<u8> {
        if !steps.may_pair {
            return answered(message, Err(UNAVAILABLE));
        }

        let answer = match (step(message), mem::replace(&mut steps.pairing, Pairing::Nothing)) {
            (1, _) => return answered(message, steps.offer(message).ok_or(UNAVAILABLE)),
            (3, Pairing::Asked(password)) => steps.prove(&password, message),
            (5, Pairing::Proven(secret)) => self.exchange(&secret, message),
            _ => None,
        };

        answered(message, answer.ok_or(WRONG))
    }

    // Whether it's our iPhone that ends the short check
    fn checked(&self, check: &Check, message: &[u8]) -> Option<()> {
        let mut sealed = item(message, ENCRYPTED)?;
        let inside = Cipher::new(check.key(), *b"PV-Msg03").open(&[], &mut sealed)?;

        let iphone = self.iphone.as_ref().filter(|iphone| item(inside, ID).as_ref() == Some(&iphone.id))?;
        iphone.signed([&check.theirs, &iphone.id, &check.ours], &item(inside, SIGNATURE)?)
    }

    // Both sides give their long-term keys
    fn exchange(&mut self, secret: &[u8], message: &[u8]) -> Option<Vec<u8>> {
        let key = secrecy::key(secret, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
        let mut sealed = item(message, ENCRYPTED)?;
        let inside = Cipher::new(key, *b"PS-Msg05").open(&[], &mut sealed)?;

        let id = item(inside, ID).filter(|id| id.len() <= LONGEST_ID)?;
        let iphone = Iphone { id, key: item(inside, PUBLIC)?.try_into().ok()? };
        let theirs = secrecy::key(secret, "Pair-Setup-Controller-Sign-Salt", "Pair-Setup-Controller-Sign-Info");
        iphone.signed([&theirs, &iphone.id, &iphone.key], &item(inside, SIGNATURE)?)?;

        let ours = secrecy::key(secret, "Pair-Setup-Accessory-Sign-Salt", "Pair-Setup-Accessory-Sign-Info");
        let public = self.key.public_key().as_ref();
        let signature = self.key.sign(&[&ours, self.id.as_bytes(), public].concat());
        let mut answer = items(&[(ID, self.id.as_bytes()), (PUBLIC, public), (SIGNATURE, signature.as_ref())]);
        Cipher::new(key, *b"PS-Msg06").seal(&[], &mut answer);

        // Until there's storage, the PC keeps it
        let kept: String = iphone.kept().iter().map(|byte| format!("{byte:02x}")).collect();
        println!("paired for CarPlay {kept}");
        self.iphone = Some(iphone);

        Some(items(&[(ENCRYPTED, &answer)]))
    }

    // Our half of the short check
    fn show(&self, steps: &mut Steps, message: &[u8]) -> Option<Vec<u8>> {
        let theirs = item(message, PUBLIC)?.try_into().ok()?;
        let (ours, secret) = agree(&theirs)?;
        let check = Check { ours, secret, theirs };

        let signature = self.key.sign(&[&ours, self.id.as_bytes(), &theirs].concat());
        let mut answer = items(&[(ID, self.id.as_bytes()), (SIGNATURE, signature.as_ref())]);
        Cipher::new(check.key(), *b"PV-Msg02").seal(&[], &mut answer);
        steps.check = Some(check);

        Some(items(&[(PUBLIC, &ours), (ENCRYPTED, &answer)]))
    }
}

impl Steps {
    pub fn new(may_pair: bool) -> Self {
        Self { may_pair, check: None, pairing: Pairing::Nothing }
    }

    // Only the pairing with a password, and all of it
    fn offer(&mut self, message: &[u8]) -> Option<Vec<u8>> {
        let is_zero = |kind| item(message, kind).unwrap_or_default().iter().all(|&byte| byte == 0);
        if !is_zero(METHOD) || !is_zero(FLAGS) {
            return None;
        }

        let salt = random();
        let mut password = Password::new(USER, PASSWORD, salt, random());
        // Whether zeros in front count is where Apple's code and other projects differ
        while password.public[0] == 0 {
            password = Password::new(USER, PASSWORD, salt, random());
        }

        let answer = items(&[(PUBLIC, &password.public), (SALT, &password.salt)]);
        self.pairing = Pairing::Asked(password.into());

        Some(answer)
    }

    fn prove(&mut self, password: &Password, message: &[u8]) -> Option<Vec<u8>> {
        let (secret, proof) = password.check(&item(message, PUBLIC)?, &item(message, PROOF)?)?;
        self.pairing = Pairing::Proven(secret);

        Some(items(&[(PROOF, &proof)]))
    }
}

impl Asking {
    pub fn new() -> Self {
        PrivateKey::generate(&X25519).unwrap().into()
    }

    pub fn message(&self) -> Vec<u8> {
        [&[1], self.ours.as_slice()].concat()
    }

    /// The session's `key` in the form that the car takes it in, from its `answer`. Its certificate and its signature
    /// aren't checked, and only count for where the key's encryption begins, right behind theirs
    pub fn wrap(&self, answer: &[u8], key: [u8; SESSION_KEY]) -> Option<Vec<u8>> {
        let (theirs, rest) = answer.split_first_chunk::<KEY>()?;
        let (size, rest) = rest.split_first_chunk()?;
        let (size, _) = rest.get(u32::from_be_bytes(*size) as usize..)?.split_first_chunk()?;
        let size = u32::from_be_bytes(*size) as usize;
        if size > answer.len() {
            return None;
        }

        let mut data = vec![0; size];
        data.extend(key);
        wrap(&self.secret(theirs)?, &mut data);

        Some(data.split_off(size))
    }

    fn secret(&self, theirs: &[u8; KEY]) -> Option<[u8; KEY]> {
        let theirs = agreement::UnparsedPublicKey::new(&X25519, theirs);

        agreement::agree(&self.key, theirs, (), |secret| Ok(secret.try_into().unwrap())).ok()
    }
}

impl From<PrivateKey> for Asking {
    fn from(key: PrivateKey) -> Self {
        let ours = key.compute_public_key().unwrap().as_ref().try_into().unwrap();

        Self { key, ours }
    }
}

impl Check {
    fn key(&self) -> [u8; KEY] {
        secrecy::key(&self.secret, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info")
    }
}

/// What the chip signs of `data`. An old one takes the older hash
pub fn hashed(data: &[u8], old: bool) -> Vec<u8> {
    if old {
        return digest::digest(&SHA1_FOR_LEGACY_USE_ONLY, data).as_ref().to_vec();
    }

    digest::digest(&SHA256, data).as_ref().to_vec()
}

/// Shows that Apple's chip is here. `sign` has it sign a hash of what it's given
pub fn proof(message: &[u8], certificate: &[u8], sign: impl FnOnce(&[u8]) -> Vec<u8>) -> Option<Vec<u8>> {
    let theirs = message.strip_prefix(&[1])?.try_into().ok()?;
    let (ours, secret) = agree(&theirs)?;

    let mut signature = sign(&[ours, theirs].concat());
    wrap(&secret, &mut signature);

    let sizes = [certificate, &signature].map(|part| (part.len() as u32).to_be_bytes());
    Some([&ours, sizes[0].as_slice(), certificate, &sizes[1], &signature].concat())
}

// A new public key of ours, and the secret that comes from it and theirs
fn agree(theirs: &[u8; KEY]) -> Option<([u8; KEY], [u8; KEY])> {
    let asking = Asking::new();

    Some((asking.ours, asking.secret(theirs)?))
}

fn answered(message: &[u8], answer: Result<Vec<u8>, u8>) -> Vec<u8> {
    let step = step(message);
    let state = items(&[(STATE, &[step.wrapping_add(1)])]);
    let rest = answer.unwrap_or_else(|error| {
        println!("message {step} of the sign-in got error {error}");
        items(&[(ERROR, &[error])])
    });

    [state, rest].concat()
}

// The first of a kind. One of over 255 bytes comes as several
fn item(message: &[u8], kind: u8) -> Option<Vec<u8>> {
    let mut found: Option<Vec<u8>> = None;
    let mut rest = message;
    while let Some((&[this, size], after)) = rest.split_first_chunk() {
        let (value, after) = after.split_at_checked(size.into())?;
        if this == kind {
            found.get_or_insert_default().extend(value);
        } else if found.is_some() {
            break;
        }
        rest = after;
    }

    found
}

fn items(parts: &[(u8, &[u8])]) -> Vec<u8> {
    let mut message = Vec::new();
    for (kind, value) in parts {
        for part in value.chunks(255) {
            message.extend([*kind, part.len() as u8]);
            message.extend(part);
        }
    }

    message
}

fn random<const SIZE: usize>() -> [u8; SIZE] {
    let mut bytes = [0; SIZE];
    rand::fill(&mut bytes).unwrap();

    bytes
}

fn step(message: &[u8]) -> u8 {
    item(message, STATE).and_then(|state| state.first().copied()).unwrap_or_default()
}

// Encrypts what goes along with the proof
fn wrap(secret: &[u8; KEY], data: &mut [u8]) {
    let [key, start] = ["AES-KEY", "AES-IV"].map(|name| {
        let mut hash = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
        hash.update(name.as_bytes());
        hash.update(secret);
        *hash.finish().as_ref().first_chunk::<16>().unwrap()
    });

    EncryptingKey::ctr(UnboundCipherKey::new(&AES_128, &key).unwrap()).unwrap()
        .less_safe_encrypt(data, EncryptionContext::Iv128(start.into())).unwrap();
}

#[cfg(test)]
pub mod tests {
    use aws_lc_rs::cipher::{DecryptingKey, DecryptionContext};

    use super::*;
    use crate::password;
    use crate::secrecy::tests::hex;

    const OUR_ID: &str = "00000000-0000-4000-8000-000000000001";
    pub const THEIR_ID: &[u8] = b"00000000-0000-4000-8000-000000000002";

    /// An iPhone's side of the short check. It gives the secret of both sides and the last answer
    pub fn check(key: &Ed25519KeyPair, mut ask: impl FnMut(&[u8]) -> Vec<u8>) -> ([u8; KEY], Vec<u8>) {
        let private = PrivateKey::generate(&X25519).unwrap();
        let ours = private.compute_public_key().unwrap();
        let shown = ask(&items(&[(STATE, &[1]), (PUBLIC, ours.as_ref())]));
        assert_eq!(shown.len(), 159);

        let theirs = item(&shown, PUBLIC).unwrap();
        let peer = agreement::UnparsedPublicKey::new(&X25519, &theirs);
        let secret: [u8; KEY] = agreement::agree(&private, peer, (), |bytes| Ok(bytes.try_into().unwrap())).unwrap();
        let encrypt = secrecy::key(&secret, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info");
        let mut sealed = item(&shown, ENCRYPTED).unwrap();
        let inside = Cipher::new(encrypt, *b"PV-Msg02").open(&[], &mut sealed).unwrap();
        let signed = [&theirs, OUR_ID.as_bytes(), ours.as_ref()].concat();
        let public = Ed25519KeyPair::from_seed_unchecked(&[1; KEY]).unwrap();
        UnparsedPublicKey::new(&ED25519, public.public_key())
            .verify(&signed, &item(inside, SIGNATURE).unwrap()).unwrap();

        let signature = key.sign(&[ours.as_ref(), THEIR_ID, &theirs].concat());
        let mut inside = items(&[(ID, THEIR_ID), (SIGNATURE, signature.as_ref())]);
        Cipher::new(encrypt, *b"PV-Msg03").seal(&[], &mut inside);

        (secret, ask(&items(&[(ENCRYPTED, &inside), (STATE, &[3])])))
    }

    pub fn dongle(iphone: Option<Iphone>) -> SignIn {
        SignIn::new(OUR_ID, &[1; KEY], iphone)
    }

    fn error(answer: &[u8]) -> Option<Vec<u8>> {
        item(answer, ERROR)
    }

    // An iPhone's side of the pairing, up to its last message
    fn pair(dongle: &mut SignIn, key: &Ed25519KeyPair) -> Vec<u8> {
        let mut steps = Steps::new(true);
        let asked = dongle.pair(&mut steps, &items(&[(METHOD, &[0]), (STATE, &[1])]));
        assert_eq!((asked.len(), &asked[..3]), (409, [STATE, 1, 2].as_slice()));

        let (public, proof, secret) =
            password::tests::iphone(USER, PASSWORD, &item(&asked, SALT).unwrap(), &item(&asked, PUBLIC).unwrap());
        let proven = dongle.pair(&mut steps, &items(&[(STATE, &[3]), (PUBLIC, &public), (PROOF, &proof)]));
        assert_eq!((proven.len(), error(&proven)), (69, None));

        let sign = secrecy::key(&secret, "Pair-Setup-Controller-Sign-Salt", "Pair-Setup-Controller-Sign-Info");
        let signature = key.sign(&[&sign, THEIR_ID, key.public_key().as_ref()].concat());
        let mut inside =
            items(&[(ID, THEIR_ID), (PUBLIC, key.public_key().as_ref()), (SIGNATURE, signature.as_ref())]);
        let encrypt = secrecy::key(&secret, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
        Cipher::new(encrypt, *b"PS-Msg05").seal(&[], &mut inside);
        let answer = dongle.pair(&mut steps, &items(&[(STATE, &[5]), (ENCRYPTED, &inside)]));

        let mut sealed = item(&answer, ENCRYPTED).unwrap();
        let inside = Cipher::new(encrypt, *b"PS-Msg06").open(&[], &mut sealed).unwrap();
        assert_eq!(item(inside, ID).unwrap(), OUR_ID.as_bytes());

        let public = item(inside, PUBLIC).unwrap();
        let sign = secrecy::key(&secret, "Pair-Setup-Accessory-Sign-Salt", "Pair-Setup-Accessory-Sign-Info");
        let signed = [&sign, OUR_ID.as_bytes(), &public].concat();
        UnparsedPublicKey::new(&ED25519, &public).verify(&signed, &item(inside, SIGNATURE).unwrap()).unwrap();

        answer
    }

    #[test]
    fn a_hash_is_the_kind_that_the_chip_takes() {
        assert_eq!(hashed(b"abc", true), hex("a9993e364706816aba3e25717850c26c9cd0d89d"));
        assert_eq!(
            hashed(b"abc", false), hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    }

    #[test]
    fn a_stranger_gets_nothing() {
        let [ours, stranger] = [2, 3].map(|seed| Ed25519KeyPair::from_seed_unchecked(&[seed; KEY]).unwrap());
        let kept = [ours.public_key().as_ref(), THEIR_ID].concat();

        for iphone in [None, Iphone::new(&kept)] {
            let (dongle, mut steps, mut given) = (dongle(iphone), Steps::new(false), None);
            let (_, answer) = check(&stranger, |message| {
                let (answer, secret) = dongle.check(&mut steps, message);
                given = secret;
                answer
            });
            assert_eq!((answer, given), (vec![STATE, 1, 4, ERROR, 1, WRONG], None));
        }
    }

    #[test]
    fn an_iphone_pairs_and_comes_back() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[2; KEY]).unwrap();
        let mut dongle = dongle(None);
        assert_eq!(pair(&mut dongle, &key).len(), 159);

        let kept = dongle.iphone.as_ref().unwrap().kept();
        let later = SignIn::new(OUR_ID, &[1; KEY], Iphone::new(&kept));
        for dongle in [&dongle, &later] {
            let (mut steps, mut given) = (Steps::new(false), None);
            let (secret, answer) = check(&key, |message| {
                let (answer, secret) = dongle.check(&mut steps, message);
                given = secret;
                answer
            });
            assert_eq!((answer, given), (vec![STATE, 1, 4], Some(secret)));
        }
    }

    #[test]
    fn pairing_is_only_open_when_it_may_be() {
        let unavailable = [STATE, 1, 2, ERROR, 1, UNAVAILABLE];
        let asked = items(&[(METHOD, &[0]), (STATE, &[1])]);

        let mut dongle = dongle(None);
        // With the chip, and the short kind
        for asked in [
            items(&[(METHOD, &[1]), (STATE, &[1])]), items(&[(METHOD, &[0]), (STATE, &[1]), (FLAGS, &[0x10])])] {
            assert_eq!(dongle.pair(&mut Steps::new(true), &asked), unavailable);
        }
        assert_eq!(dongle.pair(&mut Steps::new(false), &asked), unavailable);
    }

    #[test]
    fn steps_that_were_left_out_get_nothing() {
        let mut dongle = dongle(None);
        let mut steps = Steps::new(true);

        for step in [0, 3, 5, 255] {
            assert_eq!(error(&dongle.pair(&mut steps, &items(&[(STATE, &[step])]))), Some(vec![WRONG]));
        }
        let (answer, given) = dongle.check(&mut steps, &items(&[(STATE, &[3])]));
        assert_eq!((error(&answer), given), (Some(vec![WRONG]), None));
    }

    #[test]
    fn the_chip_signs_both_keys() {
        let private = PrivateKey::generate(&X25519).unwrap();
        let ours = private.compute_public_key().unwrap();
        let mut signed = Vec::new();
        let answer = proof(&[&[1], ours.as_ref()].concat(), &[9; 607], |data| {
            signed = data.to_vec();
            vec![8; 64]
        }).unwrap();

        assert_eq!(answer.len(), 711);
        assert_eq!(signed, [&answer[..KEY], ours.as_ref()].concat());
        assert_eq!(answer[KEY..KEY + 5], [0, 0, 2, 0x5f, 9]);
        assert_eq!(answer[643..647], [0, 0, 0, 64]);

        // As the iPhone opens the signature
        let ours = agreement::UnparsedPublicKey::new(&X25519, &answer[..KEY]);
        let secret = agreement::agree(&private, ours, (), |secret| Ok(secret.to_vec())).unwrap();
        let [key, start] = [b"AES-KEY".as_slice(), b"AES-IV"]
            .map(|name| *hashed(&[name, &secret].concat(), true).first_chunk::<16>().unwrap());
        let mut signature = answer[647..].to_vec();
        DecryptingKey::ctr(UnboundCipherKey::new(&AES_128, &key).unwrap()).unwrap()
            .decrypt(&mut signature, DecryptionContext::Iv128(start.into())).unwrap();
        assert_eq!(signature, [8; 64]);

        assert!(proof(&[2; 33], &[], |_| vec![]).is_none());
    }

    #[test]
    fn wraps_the_key_for_the_car() {
        // Made with another program, from X25519's own test numbers (RFC 7748)
        let private = hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let theirs = hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
        let answer = [&theirs, [0, 0, 0, 3, 9, 9, 9].as_slice(), &[0, 0, 0, 128], &[7; 128]].concat();
        let asking = Asking::from(PrivateKey::from_private_key(&X25519, &private).unwrap());
        let key = std::array::from_fn(|at| 0xa0 + at as u8);

        assert_eq!(
            asking.message(), hex("018520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"));
        assert_eq!(asking.wrap(&answer, key).unwrap(), hex("f9146b5b60fbcee630885fe2bc728933"));
        assert_eq!(asking.wrap(&answer[..40], key), None);
    }
}
