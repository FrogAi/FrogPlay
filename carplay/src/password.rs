//! The password step of pairing over Wi-Fi: each side shows the other that it knows the password without sending it,
//! and both get the same secret. It's SRP-6a with the group of 3,072 bits (RFC 5054), SHA-512, and the proofs that
//! Apple's own code makes (HomeKitADK, PAL/Crypto/OpenSSL/HAPOpenSSL.c). The dongle has the car's side of it.

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{Context, SHA512};
use crypto_bigint::modular::{ConstMontyForm, ConstMontyParams};
use crypto_bigint::{U256, U512, U3072, const_monty_params};

const_monty_params!(Group, U3072, "\
    ffffffffffffffffc90fdaa22168c234c4c6628b80dc1cd129024e088a67cc74020bbea63b139b22514a08798e3404ddef9519b3cd3a431b\
    302b0a6df25f14374fe1356d6d51c245e485b576625e7ec6f44c42e9a637ed6b0bff5cb6f406b7edee386bfb5a899fa5ae9f24117c4b1fe6\
    49286651ece45b3dc2007cb8a163bf0598da48361c55d39a69163fa8fd24cf5f83655d23dca3ad961c62f356208552bb9ed529077096966d\
    670c354e4abc9804f1746c08ca18217c32905e462e36ce3be39e772c180e86039b2783a2ec07a28fb5c55df06f4c52c9de2bcbf695581718\
    3995497cea956ae515d2261898fa051015728e5a8aaac42dad33170d04507a33a85521abdf1cba64ecfb850458dbef0a8aea71575d060c7d\
    b3970f85a6e1e4c7abf5ae8cdb0933d71e8c94e04a25619dcee3d2261ad2ee6bf12ffa06d98a0864d87602733ec86a64521f2b18177b200c\
    bbe117577a615d6c770988c0bad946e208e24fa074e5ab3143db5bfce0fd108e4b82d120a93ad2caffffffffffffffff");

type Number = ConstMontyForm<Group, { U3072::LIMBS }>;

const GENERATOR: u8 = 5;
// What a number takes in a message, zeros in front included
const LONG: usize = U3072::BYTES;

pub struct Password {
    /// What the iPhone gets, with the salt
    pub public: [u8; LONG],
    pub salt: [u8; 16],
    secret: U256,
    user: &'static str,
    verifier: Number,
}

impl Password {
    /// `salt` and `secret` are new random bytes for each pairing
    pub fn new(user: &'static str, password: &str, salt: [u8; 16], secret: [u8; 32]) -> Password {
        let secret = U256::from_be_slice(&secret);

        let generator = number(&[GENERATOR]);
        let known = hash(&[&salt, &hash(&[format!("{user}:{password}").as_bytes()])]);
        let verifier = generator.pow(&U512::from_be_slice(&known));
        let multiplier = hash(&[&modulus(), &long(&[GENERATOR])]);
        let public = number(&multiplier) * verifier + generator.pow(&secret);

        Password { public: bytes(&public), salt, secret, user, verifier }
    }

    /// The secret that both sides have now, and the proof for the iPhone. Nothing, when the iPhone's proof is wrong
    pub fn check(&self, public: &[u8], proof: &[u8]) -> Option<([u8; 64], [u8; 64])> {
        if public.len() > LONG {
            return None;
        }
        // With zero, or the modulus, anyone could name the secret without the password (RFC 5054, chapter 2.5.4)
        if number(public) == Number::ZERO {
            return None;
        }

        let theirs = long(public);
        let mixed = U512::from_be_slice(&hash(&[&theirs, &self.public]));
        let shared = bytes(&(number(&theirs) * self.verifier.pow(&mixed)).pow(&self.secret));
        let secret = hash(&[short(&shared)]);

        // Apple's code leaves the zeros in front out, other projects don't
        [short(&theirs), &theirs].into_iter().find(|theirs| {
            verify_slices_are_equal(&proven(self.user, &self.salt, theirs, &self.public, &secret), proof).is_ok()
        })?;

        Some((secret, hash(&[&theirs, proof, &secret])))
    }
}

fn bytes(number: &Number) -> [u8; LONG] {
    number.retrieve().to_be_bytes().into()
}

fn hash(parts: &[&[u8]]) -> [u8; 64] {
    let mut hash = Context::new(&SHA512);
    for part in parts {
        hash.update(part);
    }

    hash.finish().as_ref().try_into().unwrap()
}

fn long(short: &[u8]) -> [u8; LONG] {
    let mut long = [0; LONG];
    long[LONG - short.len()..].copy_from_slice(short);

    long
}

fn modulus() -> [u8; LONG] {
    Group::PARAMS.modulus().get().to_be_bytes().into()
}

// Of at most LONG bytes
fn number(value: &[u8]) -> Number {
    Number::new(&U3072::from_be_slice(&long(value)))
}

// The iPhone's proof
fn proven(user: &str, salt: &[u8], theirs: &[u8], ours: &[u8], secret: &[u8]) -> [u8; 64] {
    let mut group = hash(&[&modulus()]);
    for (byte, other) in group.iter_mut().zip(hash(&[&[GENERATOR]])) {
        *byte ^= other;
    }

    hash(&[&group, &hash(&[user.as_bytes()]), salt, theirs, short(ours), secret])
}

// Without the zeros in front, as Apple's code has it in some places and not in others
fn short(long: &[u8]) -> &[u8] {
    &long[long.iter().take_while(|&&byte| byte == 0).count()..]
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::secrecy::tests::hex;

    // The numbers of Apple's own test (HomeKitADK, Tests/HAPCryptoTest.c)
    const SALT: &str = "beb25379d1a8581eb5a727673a2441ee";
    const SECRET: &str = "e487cb59d31ac550471e81f00f6928e01dda08e974a004f49e61f5d105284d20";

    const ANSWER: &str = "\
        2fa0e81f5cb73b88fa0964270f321dd641f2227a5d805c40f1bfe96aaf6a19ffce8e23287965a39eab9d5a02215f89e128177ed2\
        c4f103e655a045531bcbf7ad";
    const OURS: &str = "\
        40f57088a482d4c7733384fe0d301fddca9080ad7d4f6fdf09a01006c3cb6d562e41639ae8fa21de3b5dba7585b275589bdb2798\
        63c562807b2b99083cd1429cdbe89e25bfbd7e3cad3173b2e3c5a0b174da6d5391e6a06e465f037a4006254839a56bf76da84b1c\
        94e0ae208576156fe5c140a4ba4ffc9e38c3b07b88845fc6f7ddda93381fe0ca6084c4cd2d336e5451c464ccb6ec65e7d16e548a\
        273e826284af2559b6264274215960fff47bdd63d3aff064d6137af769661c9d4fee47382603c88eaa0980581d07758461b777e4\
        356dda5835198b51feea308d70f75450b71675c08c7d8302fd7539dd1ff2a11cb4258aa70d234436aa42b6a0615f3f915d55cc3b\
        966b2716b36e4d1a06ce5e5d2ea3bee5a1270e8751da45b60b997b0ffdb0f9962fee4f03bee780ba0a845b1d9271421783ae6601\
        a61ea2e342e4f2e8bc935a409ead19f221bd1b74e2964dd19fc845f60efc09338b60b6b256d8cac889cca306cc370a0b18c8b886\
        e95da0af5235fef4393020d2b7f3056904759042";
    const PROOF: &str = "\
        5f7c14ab57ed0e94fd1d78c6b4dd09ed7e340b7e05d419a9fd760f6b35e523d1310777a1ae1d2826f596f3a85116cc457c7c964d\
        4f44ded5559da818c88b617f";
    const SHARED: &str = "\
        5cbc219db052138ee1148c71cd4498963d682549ce91ca24f098468f06015beb6af245c2093f98c3651bca83ab8cab2b580bbf02\
        184fefdf26142f73df95ac50";
    const THEIRS: &str = "\
        fab6f5d2615d1e323512e7991cc37443f487da604ca8c9230fcb04e541dce6280b27ca4680b0374f179dc3bdc7553fe62459798c\
        701ad864a91390a28c93b644adbf9c00745b942b79f9012a21b9b78782319d83a1f8362866fbd6f46bfc0ddb2e1ab6e4b45a9906\
        b82e37f05d6f97f6a3eb6e182079759c4f6847837b62321ac1b4fa68641fcb4bb98dd697a0c73641385f4bab25b793584cc39fc8\
        d48d4bd867a9a3c10f8ea12170268e34fe3bbe6ff89998d60da2f3e4283cbec1393d52af724a57230c604e9fbce583d7613e6bff\
        d67596ad121a8707eec46944957033686a155f644d5c5863b48f61bdbf19a53eab6dad0a186b8c152e5f5d8cad4b0ef8aa4ea500\
        8834c3cd342e5e0f167ad04592cd8bd279639398ef9e114dfaaab919e14e850989224ddd98576d79385d2210902e9f9b1f2d86cf\
        a47ee244635465f71058421a0184be51dd10cc9d079e6f1604e7aa9b7cf7883c7d4ce12b06ebe16081e23f27a231d18432d7d1bb\
        55c28ae21ffcf005f57528d15a88881bb3bbb7fe";

    /// The iPhone's side of it: its public number, its proof, and the secret that both sides have then
    pub fn iphone(user: &str, password: &str, salt: &[u8], public: &[u8]) -> ([u8; LONG], [u8; 64], [u8; 64]) {
        let own = U256::from_u8(200);
        let ours = bytes(&number(&[GENERATOR]).pow(&own));

        let known = U512::from_be_slice(&hash(&[salt, &hash(&[format!("{user}:{password}").as_bytes()])]));
        let mixed = U512::from_be_slice(&hash(&[&ours, public]));
        let multiplier = number(&hash(&[&modulus(), &long(&[GENERATOR])]));
        let base = number(public) - multiplier * number(&[GENERATOR]).pow(&known);
        let secret = hash(&[short(&bytes(&(base.pow(&own) * base.pow(&known).pow(&mixed))))]);

        (ours, proven(user, salt, &ours, public, &secret), secret)
    }

    fn password() -> Password {
        Password::new("alice", "password123", hex(SALT).try_into().unwrap(), hex(SECRET).try_into().unwrap())
    }

    #[test]
    fn a_number_that_gives_the_secret_away_gets_nothing() {
        let password = password();
        // The secret of someone who doesn't know the password, but knows that both sides get zero
        let secret = hash(&[]);
        for public in [vec![0], modulus().to_vec()] {
            let proof = proven("alice", &hex(SALT), &long(&public), &password.public, &secret);
            assert!(password.check(&public, &proof).is_none());
        }

        assert!(password.check(&[1; LONG + 1], &hex(PROOF)).is_none());
    }

    #[test]
    fn a_wrong_proof_gets_nothing() {
        let mut proof = hex(PROOF);
        proof[63] ^= 1;

        assert!(password().check(&hex(THEIRS), &proof).is_none());
    }

    #[test]
    fn it_gives_apples_numbers() {
        let password = password();
        assert_eq!(password.public.to_vec(), hex(OURS));

        let (shared, answer) = password.check(&hex(THEIRS), &hex(PROOF)).unwrap();
        assert_eq!(shared.to_vec(), hex(SHARED));
        assert_eq!(answer.to_vec(), hex(ANSWER));
    }

    #[test]
    fn it_takes_a_proof_with_zeros_in_front_and_without() {
        let password = password();
        let (public, proof, secret) = iphone("alice", "password123", &hex(SALT), &password.public);
        assert_eq!(public[0], 0);

        let short = proven("alice", &hex(SALT), short(&public), &password.public, &secret);
        assert_ne!(proof, short);
        for proof in [proof, short] {
            assert_eq!(password.check(&public, &proof).unwrap().0, secret);
        }
    }
}
