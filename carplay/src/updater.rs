//! Looks for an update over the home Wi-Fi while no car is there. That's two more programs, which can end at any
//! moment, since that's no worse than a loss of power: `wpa_supplicant`, which joins the Wi-Fi, and `carplay update`,
//! which does the rest.

use std::fs;
use std::io::{self, Write};
use std::process::{Child, Command, Stdio};

use crate::clock_chip::{ClockChip, START};
use crate::copies::Copies;
use crate::fetch::WebFile;
use crate::flash::{BLOCK, Part};
use crate::networks::HOTSPOT;
use crate::update::{HEAD, Update};
use crate::{home, linux};

// The address of the newest version, and below it the key that it's signed with
const PUBLISHER: &str = "/files/publisher";
// Where `carplay update` leaves for `carplay` what `looked` gives
const LOOKED: &str = "/looked";

pub struct Updater {
    carplay: Child,
    wpa_supplicant: Child,
}

impl Updater {
    /// `home` is what the storage has of the home Wi-Fi. The hotspot has to be closed
    pub fn new(country: &str, home: &[u8]) -> Self {
        println!("looking for an update");
        // Its settings go in directly, so that the password is in no file, and it only says what failed, since the rest
        // has the Wi-Fi's name
        let mut wpa_supplicant = Command::new("/files/wpa_supplicant")
            .args(["-c", "/proc/self/fd/0", "-f", "/dev/kmsg", "-i", HOTSPOT, "-q", "-q"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        wpa_supplicant.stdin.take().unwrap().write_all(home::settings(country, home).as_bytes()).unwrap();

        Self { carplay: Command::new("/files/carplay").arg("update").spawn().unwrap(), wpa_supplicant }
    }

    /// Whether a new version is in, once it's over. That one runs from the next start on
    pub fn ended(&mut self) -> Option<bool> {
        Some(self.carplay.try_wait().unwrap()?.success())
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.carplay.kill().unwrap();
        self.carplay.wait().unwrap();
        linux::end(&mut self.wpa_supplicant);
    }
}

/// The newest version that there was, and when the dongle looked, in seconds since 1970, once it has
pub fn looked() -> Option<[u32; 2]> {
    let looked: [[u8; 4]; 2] = fs::read(LOOKED).ok()?.as_chunks().0.try_into().ok()?;

    Some(looked.map(u32::from_le_bytes))
}

/// All that `carplay update` does
pub fn run() -> io::Result<()> {
    let publisher = fs::read_to_string(PUBLISHER)?;
    let (address, key) = publisher.trim_end().split_once('\n').unwrap();
    let key: Vec<_> = (0..key.len()).step_by(2).map(|place| u8::from_str_radix(&key[place..place + 2], 16).unwrap())
        .collect();
    let start = ClockChip::open().get(START);

    let copies = Copies::open(Part::open("records"), start)?;
    let Some(highest) = copies.highest() else {
        return Err(io::Error::other("the other copy is the only one that CarPlay ran on"));
    };
    drop(copies);

    home::enter()?;
    let mut file = WebFile::new(address);
    let head = file.read(0, HEAD)?;
    let update = Update::new(head.first_chunk().unwrap(), &key).map_err(io::Error::other)?;
    if let Some(time) = file.time {
        fs::write(LOOKED, [update.version, time].map(u32::to_le_bytes).concat())?;
    }
    if update.version <= highest {
        return Err(io::Error::other("there's no newer version"));
    }
    println!("version {} comes", update.version);
    update.install(start, Part::open, |place| file.read(place, BLOCK))?;
    println!("version {} is in", update.version);

    Ok(())
}
