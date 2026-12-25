//! Linux's messages about networks, by its rtnetlink.h: what they are, and how it takes them. And its own list of the
//! addresses that it has on them.

use std::fs::{self, File};
use std::io::{self, Write};
use std::net::Ipv6Addr;

use crate::linux::{self, Kind, Waits};

/// The one that the hotspot is on, and the home Wi-Fi in its place. The only other one that ever comes leads to the car
pub const HOTSPOT: &str = "wlan0";

/// What a message is about
const ALL_NETWORKS: u16 = 18;
const ERROR: u16 = 2;
pub const NEW_NEIGHBOR: u16 = 28;
pub const NEW_NETWORK: u16 = 16;
pub const NEW_WAY: u16 = 24;

/// What Linux does with one of ours
const CHANGED: u16 = 1;
const EACH: u16 = 0x301;
pub const NEW_OR_CHANGED: u16 = 0x501;

/// The kind of address there is on the hotspot
pub const IPV4: u8 = 2;
/// Where networks and IPv6 addresses that come and go are told
pub const ADDRESS_NEWS: [u8; 12] = [16, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0];

// The bytes before what a message says
const HEAD: usize = 16;
/// The bytes before the parts of a message about a network
pub const NETWORK_HEAD: usize = 16;
const NAME_PART: u16 = 3;

/// The network that the car brings with it
pub struct CarNetwork {
    news: File,
    number: Option<u32>,
}

impl CarNetwork {
    pub fn new() -> Self {
        let mut news = linux::open_at(Kind::Networks, &ADDRESS_NEWS);
        // It may be there by now
        news.write_all(&all()).unwrap();

        Self { news, number: None }
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.news);
    }

    /// Has Linux use it, and gives its number and our address there once it has one
    pub fn work(&mut self) -> io::Result<Option<(u32, Ipv6Addr)>> {
        while let Some(news) = linux::read(&mut self.news)? {
            for (kind, body) in each(&news)? {
                if kind == NEW_NETWORK && self.number.is_none() && let Some((number, name)) = named(body)
                    && ![HOTSPOT.as_bytes(), b"lo"].contains(&name) {
                    self.news.write_all(&switch_on(number))?;
                    self.number = Some(number);
                }
            }
        }

        let Some((number, here, name)) = car() else {
            return Ok(None);
        };
        // Linux gathers small packets into one transfer before the car gets them, and by its code it can lose one then.
        // With no time for that each goes out by itself. Each time it also gets memory for the longest transfer, 32 KB
        // in one piece, which may not be there, so that's made shorter. A car that takes even less refuses the second,
        // and another driver than the cable's has neither
        for (setting, value) in [("tx_timer_usecs", "0"), ("tx_max", "3500")] {
            let _ = fs::write(format!("/sys/class/net/{name}/cdc_ncm/{setting}"), value);
        }

        Ok(Some((number, here)))
    }
}

/// Asks for the networks that are there already
pub fn all() -> Vec<u8> {
    message(ALL_NETWORKS, EACH, &[0; NETWORK_HEAD])
}

/// All that's in `messages`, each with what it's about, or what went wrong with one of ours
pub fn each(mut messages: &[u8]) -> io::Result<Vec<(u16, &[u8])>> {
    let mut all = Vec::new();
    while !messages.is_empty() {
        let size = u32::from_ne_bytes(messages[..4].try_into().unwrap()) as usize;
        let kind = u16::from_ne_bytes([messages[4], messages[5]]);
        let body = &messages[HEAD..size];
        if kind == ERROR {
            let code = i32::from_ne_bytes(body[..4].try_into().unwrap());
            return Err(io::Error::from_raw_os_error(-code));
        }

        all.push((kind, body));
        messages = &messages[size.next_multiple_of(4).min(messages.len())..];
    }

    Ok(all)
}

/// What the part `wanted` of a message holds
pub fn find(mut parts: &[u8], wanted: u16) -> Option<&[u8]> {
    while let [a, b, c, d, ..] = *parts {
        let size = usize::from(u16::from_ne_bytes([a, b]));
        if u16::from_ne_bytes([c, d]) == wanted {
            return Some(&parts[4..size]);
        }
        parts = &parts[size.next_multiple_of(4).min(parts.len())..];
    }

    None
}

// The network that leads to the car, once Linux has given itself an address there: its number, the address and its name
fn car() -> Option<(u32, Ipv6Addr, String)> {
    listed(&fs::read_to_string("/proc/net/if_inet6").unwrap())
}

pub fn message(kind: u16, how: u16, body: &[u8]) -> Vec<u8> {
    let mut message = ((HEAD + body.len()) as u32).to_ne_bytes().to_vec();
    message.extend(kind.to_ne_bytes());
    message.extend(how.to_ne_bytes());
    message.extend([0; 8]);
    message.extend(body);

    message
}

/// The number and the name of the network that `body` is about. Linux ends a name with a zero
pub fn named(body: &[u8]) -> Option<(u32, &[u8])> {
    let name = find(&body[NETWORK_HEAD..], NAME_PART)?.strip_suffix(b"\0")?;

    Some((u32::from_ne_bytes(body[4..8].try_into().unwrap()), name))
}

/// A part of a message, filled up to four bytes
pub fn part(id: u16, value: &[u8]) -> Vec<u8> {
    let mut part = (4 + value.len() as u16).to_ne_bytes().to_vec();
    part.extend(id.to_ne_bytes());
    part.extend(value);
    part.resize(part.len().next_multiple_of(4), 0);

    part
}

/// Has Linux use the network with that number
pub fn switch_on(number: u32) -> Vec<u8> {
    // Linux's IFF_UP is the first bit, and it's the only one that changes
    let body = [0, number, 1, 1].map(u32::to_ne_bytes).concat();

    message(NEW_NETWORK, CHANGED, &body)
}

/// On every network that comes from here on. Linux would look for a second for someone else with the same address, and
/// the car's network has nobody else
pub fn use_addresses_at_once() {
    fs::write("/proc/sys/net/ipv6/conf/default/accept_dad", "0").unwrap();
}

// Each line has an address, its network's number, how much of it is the network's, how far it reaches, its state, and
// the network's name. One that reaches only its own network is what counts, once Linux doesn't try it out anymore
fn listed(addresses: &str) -> Option<(u32, Ipv6Addr, String)> {
    addresses.lines().find_map(|line| {
        let [address, number, _, reach, state, name] = line.split_whitespace().collect::<Vec<_>>().try_into().ok()?;
        let [reach, state] = [reach, state].map(|number| u8::from_str_radix(number, 16));
        if name == HOTSPOT || reach != Ok(0x20) || state.is_ok_and(|state| state & 0x40 != 0) {
            return None;
        }

        let address = u128::from_str_radix(address, 16).ok()?.into();
        Some((u32::from_str_radix(number, 16).ok()?, address, name.into()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_cars_network_counts() {
        let lines = [
            "00000000000000000000000000000001 01 80 10 80       lo",
            "fe800000000000000000000000000005 02 40 20 80    wlan0",
            "fe800000000000000000000000000006 0b 40 20 c0     usb0",
            "fd000000000000000000000000000007 0b 40 00 80     usb0"];
        assert_eq!(listed(&lines.join("\n")), None);

        let usable = lines[2].replace("c0", "80");
        assert_eq!(listed(&usable), Some((11, Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 6), "usb0".into())));
    }
}
