//! The launcher on the dongle, run by its page for each request as `launch KEY FOLDER`. A GET answers a new nonce, and
//! a POST runs the program the PC signed with the last one. `docs/launcher.md` has the rest.

use std::env;
use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};

use ed25519_dalek::{SIGNATURE_LENGTH, VerifyingKey};

use launcher::NONCE;

// Several times the size of a program of ours (chosen)
const LARGEST_PROGRAM: usize = 4 << 20;

const NONCE_FILE: &str = "launch-nonce";

fn give_nonce(folder: &Path) -> Result<(), Box<dyn Error>> {
    let mut nonce = [0; NONCE];
    File::open("/dev/urandom")?.read_exact(&mut nonce)?;

    fs::write(folder.join(NONCE_FILE), nonce)?;
    println!("{}", hex(&nonce));

    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn launch(key: &Path, folder: &Path) -> Result<(), Box<dyn Error>> {
    // Taken under a name of its own first, so no two requests can both use it
    let taken = folder.join(format!("{NONCE_FILE}-{}", process::id()));
    fs::rename(folder.join(NONCE_FILE), &taken)?;
    let mut signed = fs::read(&taken)?;
    fs::remove_file(&taken)?;
    // A request for a nonce empties the file before writing it, and a full folder leaves it so
    if signed.len() != NONCE {
        return Err("The nonce wasn't whole".into());
    }

    let length: usize = env::var("CONTENT_LENGTH")?.parse()?;
    if length > SIGNATURE_LENGTH + LARGEST_PROGRAM {
        return Err(format!("A program can have up to {LARGEST_PROGRAM} bytes").into());
    }

    signed.resize(NONCE + length, 0);
    io::stdin().read_exact(&mut signed[NONCE..])?;

    let key = VerifyingKey::try_from(fs::read(key)?.as_slice())?;
    let program = launcher::check(&key, &signed).ok_or("It isn't signed with this dongle's key")?;

    let path = folder.join(format!("launch-{}", hex(&signed[..8])));
    let written = OpenOptions::new().create_new(true).mode(0o700).write(true).open(&path)?.write_all(program);
    // Frees the body before the program runs, which can be for a whole drive
    drop(signed);

    let status = written.and_then(|()| Command::new(&path).current_dir(folder).stdin(Stdio::null()).status());
    fs::remove_file(&path)?;
    println!("{}", status?);

    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();

    match env::var("REQUEST_METHOD")?.as_str() {
        "GET" => give_nonce(&arguments[1]),
        "POST" => launch(&arguments[0], &arguments[1]),
        method => Err(format!("{method} isn't answered, only GET and POST").into()),
    }
}
