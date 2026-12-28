//! The hotspot: opens it with hostapd, says when it's open, and answers those who ask there for an address or for our
//! CarPlay.

use std::fs::File;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::num::NonZeroU32;
use std::os::fd::OwnedFd;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use aws_lc_rs::pbkdf2;

use crate::addresses::{ASKER, Addresses, Answer, DEVICE, DONGLE, GIVER, SHARED};
use crate::linux::{self, Kind, Waits};
use crate::names::{self, EVERYONE};
use crate::networks::{self, HOTSPOT, IPV4, NETWORK_HEAD};
use crate::pairing::NAME;
use crate::signal;

// Those that are always the same
const SETTINGS: &str = include_str!("../../radio/hostapd.conf");

// How long a device that left may take to be back. An iPhone that only joined anew took 0.02 s (measured), so with a
// lot of room (chosen)
const BACK: Duration = Duration::from_secs(1);
// The part of a message about a network that has its Wi-Fi's address
const DEVICE_PART: u16 = 1;
// How often a password is hashed to a Wi-Fi's key (IEEE 802.11, annex J.4)
const ROUNDS: NonZeroU32 = NonZeroU32::new(4096).unwrap();

pub struct Hotspot {
    addresses: Addresses,
    id: String,
    networks: File,
    // Once Linux has the Wi-Fi's driver ready
    running: Option<Running>,
    settings: String,
}

struct Running {
    open: bool,

    number: u32,

    device: String,

    // Those that left and may still come back, each until when
    left: Vec<(String, Instant)>,
    records: Vec<u8>,

    // What hostapd prints, which ends when it does
    said: File,

    hostapd: Child,

    names: UdpSocket,
    requests: UdpSocket,
}

impl Hotspot {
    /// It keeps the rules of `country`, which is two letters. `id` is the one that our CarPlay pairs with
    pub fn new(country: &str, password: &str, id: &str) -> Self {
        let mut networks = linux::open_at(Kind::Networks, &linux::NEWS);
        // It hears of every change from here on, and now of what there is
        networks.write_all(&networks::all()).unwrap();

        Self {
            addresses: Addresses::default(),
            id: id.into(),
            networks,
            running: None,
            settings: format!("{SETTINGS}country_code={country}\nssid={NAME}\nwpa_psk={}\n", key(NAME, password)),
        }
    }

    /// The dongle's own Wi-Fi address, once the hotspot is open
    pub fn device(&self) -> Option<&str> {
        self.running.as_ref().filter(|running| running.open).map(|running| running.device.as_str())
    }

    /// The address of a device that left and didn't come back, once
    pub fn gone(&mut self) -> Option<Ipv4Addr> {
        let left = &mut self.running.as_mut()?.left;
        let (device, _) = left.extract_if(.., |(_, until)| *until <= Instant::now()).next()?;

        self.addresses.of(&device)
    }

    /// How strong the signal of the device at an `address` is, and how fast packets go both ways
    pub fn signal(&self, address: IpAddr) -> Option<String> {
        signal::ask(self.running.as_ref()?.number, self.addresses.device(address)?)
    }

    /// What `work` and `gone` have something to do for
    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.networks);
        if let Some(running) = &self.running {
            running.left.iter().for_each(|(_, until)| waits.until(*until));
            waits.readable(&running.names);
            waits.readable(&running.requests);
            waits.readable(&running.said);
        }
    }

    /// Does all that can be done without waiting
    pub fn work(&mut self) {
        while let Some(messages) = linux::read(&mut self.networks).unwrap() {
            self.take(&messages);
        }

        if let Some(running) = &mut self.running {
            while let Some(said) = linux::read(&mut running.said)
                .unwrap_or_else(|_| panic!("hostapd ended with {}", running.hostapd.wait().unwrap())) {
                hear(&String::from_utf8_lossy(&said), &mut running.left);
            }
            while let Some((request, _)) = linux::received(&running.requests) {
                if let Some(answer) = self.addresses.answer(&request) {
                    running.give(&mut self.networks, &answer);
                }
            }
            while let Some((question, from)) = linux::received(&running.names) {
                if let Some(straight) = names::asked(&question, &names::dongle()) {
                    println!("asked for our CarPlay");
                    if straight {
                        linux::send(&running.names, &running.records, from);
                    } else {
                        running.announce();
                    }
                }
            }
        }
    }

    fn changed(&mut self, number: u32, device: [u8; DEVICE], open: bool) {
        if self.running.is_none() {
            self.running = Some(self.start(number, device));
        }

        let running = self.running.as_mut().unwrap();
        if open && !running.open {
            println!("the hotspot is open");
            running.announce();
        } else if !open && running.open {
            println!("the hotspot closed");
        }
        running.open = open;
    }

    fn start(&mut self, number: u32, device: [u8; DEVICE]) -> Running {
        println!("the hotspot can start");
        linux::set_address(HOTSPOT, DONGLE).unwrap();
        linux::set_mask(HOTSPOT, Ipv4Addr::from(u32::MAX << (32 - SHARED))).unwrap();

        let requests = linux::port(GIVER, HOTSPOT);
        requests.set_broadcast(true).unwrap();

        let (everyone, port) = EVERYONE;
        let names = linux::port(port, HOTSPOT);
        names.join_multicast_v4(&everyone, &DONGLE).unwrap();
        names.set_multicast_loop_v4(false).unwrap();
        // The highest one, which says that it's from this network (RFC 6762, chapter 11)
        names.set_multicast_ttl_v4(255).unwrap();
        names.set_ttl(255).unwrap();

        // Its settings go in directly, so that the password is in no file. Only into a file it prints each line at once
        let mut hostapd = Command::new("/files/hostapd")
            .args(["-f", "/proc/self/fd/1", "/proc/self/fd/0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        hostapd.stdin.take().unwrap().write_all(self.settings.as_bytes()).unwrap();
        let said = OwnedFd::from(hostapd.stdout.take().unwrap()).into();

        let device = device.map(|byte| format!("{byte:02X}")).join(":");
        let records = names::records(&device, &self.id);

        Running { open: false, number, device, left: vec![], records, said, hostapd, names, requests }
    }

    // What Linux says about its networks, of which one can hold several messages
    fn take(&mut self, messages: &[u8]) {
        // Our settings are the only thing that can go wrong here, and nothing works without them
        for (kind, body) in networks::each(messages).expect("a network's setting failed") {
            if kind == networks::NEW_NETWORK && let Some((number, name)) = networks::named(body)
                && name == HOTSPOT.as_bytes() {
                let device = networks::find(&body[NETWORK_HEAD..], DEVICE_PART).unwrap().try_into().unwrap();
                // Linux's IFF_LOWER_UP is bit 16: mac80211 sets it when the first beacon goes out
                self.changed(number, device, body[10] & 1 != 0);
            }
        }
    }
}

impl Running {
    // Says it to everyone
    fn announce(&self) {
        linux::send(&self.names, &self.records, EVERYONE);
    }

    fn give(&self, networks: &mut File, answer: &Answer) {
        println!("a device asked for an address");
        if let Some(device) = answer.device {
            // Good until something else is heard of it, Linux's NUD_STALE
            let mut neighbor = vec![IPV4, 0, 0, 0];
            neighbor.extend(self.number.to_ne_bytes());
            neighbor.extend(4_u16.to_ne_bytes());
            neighbor.extend([0, 0]);
            neighbor.extend(networks::part(1, &answer.to.octets()));
            neighbor.extend(networks::part(2, &device));
            networks.write_all(
                &networks::message(networks::NEW_NEIGHBOR, networks::NEW_OR_CHANGED, &neighbor)).unwrap();
        }
        linux::send(&self.requests, &answer.message, (answer.to, ASKER));
        if answer.settled {
            println!("a device has its address, {}", answer.to);
            self.announce();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        linux::end(&mut self.hostapd);
    }
}

/// The one that the hotspot is on
pub fn channel() -> u8 {
    SETTINGS.lines().find_map(|line| line.strip_prefix("channel=")).unwrap().parse().unwrap()
}

// Who left and who came back, by what hostapd `said`
fn hear(said: &str, left: &mut Vec<(String, Instant)>) {
    for line in said.lines() {
        println!("{line}");
        match line.split_whitespace().collect::<Vec<_>>()[..] {
            [_, "AP-STA-CONNECTED", device, ..] => left.retain(|(other, _)| other != device),
            [_, "AP-STA-DISCONNECTED", device, ..] => left.push((device.into(), Instant::now() + BACK)),
            _ => {}
        }
    }
}

/// A Wi-Fi's key by its name and password. hostapd takes 0.13 seconds for it, and only when all else is ready
fn key(name: &str, password: &str) -> String {
    let mut key = [0; 32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA1, ROUNDS, name.as_bytes(), password.as_bytes(), &mut key);

    key.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_iphone_that_joins_anew_never_left() {
        let mut left = Vec::new();

        hear("wlan0: AP-STA-DISCONNECTED 02:03:04:05:06:07\n", &mut left);
        hear("wlan0: STA 02:03:04:05:06:07 WPA: authenticated\nwlan0: AP-STA-CONNECTED 02:09:09:09:09:09\n", &mut left);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0, "02:03:04:05:06:07");

        hear("wlan0: AP-STA-CONNECTED 02:03:04:05:06:07\n", &mut left);
        assert!(left.is_empty());
    }

    #[test]
    fn the_standards_own_example() {
        // IEEE 802.11-2020, J.4.2
        assert_eq!(key("IEEE", "password"), "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e");
    }
}
