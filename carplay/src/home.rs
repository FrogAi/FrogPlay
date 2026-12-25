//! The home Wi-Fi, where the dongle looks for updates: what `wpa_supplicant` gets told to join it, and the address and
//! the way to the internet that the dongle gets there.

use std::fs;
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use crate::addresses::{self, ASKER, DEVICE, GIVER, Given};
use crate::linux::{self, Kind};
use crate::networks::{self, HOTSPOT, IPV4};
use crate::random;

// How long it takes at most to join and to get an address, and when to ask again (chosen)
const LIMIT: Duration = Duration::from_secs(30);
const AGAIN: Duration = Duration::from_secs(2);

/// The bytes of a Wi-Fi's key. tools/recovery/home.py makes it out of the name and the password
const KEY: usize = 32;

/// Asks for an address until one comes, and uses it
pub fn enter() -> io::Result<()> {
    let device: Vec<_> = fs::read_to_string(format!("/sys/class/net/{HOTSPOT}/address"))?.trim().split(':')
        .map(|byte| u8::from_str_radix(byte, 16).unwrap()).collect();
    let device: [u8; DEVICE] = device.try_into().unwrap();
    let number = random::bytes();

    // The hotspot's isn't one of the home's
    linux::set_address(HOTSPOT, Ipv4Addr::UNSPECIFIED)?;
    let port = linux::port(ASKER, HOTSPOT);
    port.set_broadcast(true)?;
    port.set_nonblocking(false)?;
    port.set_read_timeout(Some(AGAIN))?;

    let end = Instant::now() + LIMIT;
    let mut answer = [0; 2048];
    let mut offer = None;
    while Instant::now() < end {
        // It doesn't go out before the Wi-Fi is joined
        let _ = port.send_to(&addresses::ask(number, device, offer.as_ref()), (Ipv4Addr::BROADCAST, GIVER));
        let size = port.recv(&mut answer).unwrap_or(0);
        match addresses::given(number, &answer[..size]) {
            Some((true, given)) => return live(&given),
            Some((false, given)) => offer = Some(given),
            None => {}
        }
    }

    Err(io::Error::other("the home Wi-Fi is out of reach, or its password is another one"))
}

fn live(given: &Given) -> io::Result<()> {
    linux::set_address(HOTSPOT, given.address)?;
    linux::set_mask(HOTSPOT, given.mask)?;

    // To everywhere else, in the main table, set by a program, and to one other end at a time
    let mut way = vec![IPV4, 0, 0, 0, 254, 3, 0, 1, 0, 0, 0, 0];
    way.extend(networks::part(5, &given.router.octets()));
    linux::open_at(Kind::Networks, &linux::NEWS)
        .write_all(&networks::message(networks::NEW_WAY, networks::NEW_OR_CHANGED, &way))?;

    fs::create_dir_all("/etc")?;
    fs::write("/etc/resolv.conf", given.names.iter().map(|name| format!("nameserver {name}\n")).collect::<String>())
}

/// The Wi-Fi's, out of what the storage has
pub fn name(home: &[u8]) -> String {
    String::from_utf8_lossy(&home[KEY..]).into()
}

/// For `wpa_supplicant`, out of what the storage has: the Wi-Fi's key, and its name behind it
pub fn settings(country: &str, home: &[u8]) -> String {
    let [key, name] = <[&[u8]; 2]>::from(home.split_at(KEY)).map(|part| {
        part.iter().map(|byte| format!("{byte:02x}")).collect::<String>()
    });

    format!("country={country}\nnetwork={{\nkey_mgmt=WPA-PSK\nproto=RSN\npsk={key}\nssid={name}\n}}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_anything_in_it_goes_in_whole() {
        let settings = settings("US", &[[7; KEY].as_slice(), b"a\"\n"].concat());

        assert!(settings.contains(&format!("\npsk={}\nssid=61220a\n", "07".repeat(KEY))), "{settings}");
    }
}
