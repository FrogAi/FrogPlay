//! Makes the PC's key for the launcher, as `key PRIVATE PUBLIC`: the private key to sign with, which stays on the PC,
//! and its public half, which goes on the dongle. Never replaces a file.

use std::env;
use std::error::Error;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;

use ed25519_dalek::{SECRET_KEY_LENGTH, SigningKey};

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();

    let mut private = [0; SECRET_KEY_LENGTH];
    File::open("/dev/urandom")?.read_exact(&mut private)?;

    OpenOptions::new().create_new(true).mode(0o600).write(true).open(&arguments[0])?.write_all(&private)?;
    File::create_new(&arguments[1])?.write_all(SigningKey::from_bytes(&private).verifying_key().as_bytes())?;

    Ok(())
}
