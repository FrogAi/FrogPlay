//! Signs a program for the launcher on the PC, as `sign PRIVATE NONCE`, with the program on its input and the nonce
//! in hex as the launcher gave it. Writes what to send the launcher.

use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Read, Write};

use ed25519_dalek::SigningKey;

use launcher::NONCE;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();

    let key = SigningKey::try_from(fs::read(&arguments[0])?.as_slice())?;

    if arguments[1].len() != 2 * NONCE {
        return Err(format!("A nonce has {} hex digits, not {:?}", 2 * NONCE, arguments[1]).into());
    }
    let mut nonce = [0; NONCE];
    for (byte, pair) in nonce.iter_mut().zip(arguments[1].as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(str::from_utf8(pair)?, 16)?;
    }

    let mut program = Vec::new();
    io::stdin().read_to_end(&mut program)?;
    io::stdout().write_all(&launcher::sign(&key, &nonce, &program))?;

    Ok(())
}
