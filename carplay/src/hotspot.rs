//! The hotspot: opens it with hostapd, says when it's open, and answers those who ask there for an address or for our
//! CarPlay.

use std::fs::File;
use std::io::Write;
use std::net::UdpSocket;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};

use crate::addresses::{Addresses, Answer, DEVICE, DONGLE, SHARED};
use crate::linux::{self, Kind, Waits};
use crate::names::{self, EVERYONE};
use crate::networks::{self, HOTSPOT, IPV4, NETWORK_HEAD, find, message, part};
use crate::pairing::NAME;

// Those that are always the same
const SETTINGS: &str = include_str!("../../radio/hostapd.conf");

// The ports of who asks for an address, and of who gives one
const ASKER: u16 = 68;
const GIVER: u16 = 67;

// The part of a message about a network that has its Wi-Fi's address
const DEVICE_PART: u16 = 1;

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
            settings: format!("{SETTINGS}country_code={country}\nssid={NAME}\nwpa_passphrase={password}\n"),
        }
    }

    /// The dongle's own Wi-Fi address, once the hotspot is open
    pub fn device(&self) -> Option<&str> {
        self.running.as_ref().filter(|running| running.open).map(|running| running.device.as_str())
    }

    /// What `work` has something to do for
    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.networks);
        if let Some(running) = &self.running {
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
                print!("{}", String::from_utf8_lossy(&said));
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
        let mut address = vec![IPV4, SHARED, 0, 0];
        address.extend(number.to_ne_bytes());
        address.extend(part(2, &DONGLE.octets()));
        self.networks.write_all(&message(networks::NEW_ADDRESS, networks::NEW_OR_CHANGED, &address)).unwrap();

        let requests = linux::port(GIVER, HOTSPOT);
        requests.set_broadcast(true).unwrap();

        let (everyone, port) = EVERYONE;
        let names = linux::port(port, HOTSPOT);
        names.join_multicast_v4(&everyone, &DONGLE).unwrap();
        names.set_multicast_loop_v4(false).unwrap();
        // The highest one, which says that it's from this network (RFC 6762, chapter 11)
        names.set_multicast_ttl_v4(255).unwrap();
        names.set_ttl(255).unwrap();

        // Its settings go in directly, so that the password is in no file
        let (said, its) = UnixStream::pair().unwrap();
        said.set_nonblocking(true).unwrap();
        let mut hostapd = Command::new("/files/hostapd")
            .args(["-f", "/dev/kmsg", "/proc/self/fd/0"])
            .stdin(Stdio::piped())
            .stdout(OwnedFd::from(its))
            .spawn()
            .unwrap();
        hostapd.stdin.take().unwrap().write_all(self.settings.as_bytes()).unwrap();

        let device = device.map(|byte| format!("{byte:02X}")).join(":");
        let records = names::records(&device, &self.id);

        let said = OwnedFd::from(said).into();

        Running { open: false, number, device, records, said, hostapd, names, requests }
    }

    // What Linux says about its networks, of which one can hold several messages
    fn take(&mut self, messages: &[u8]) {
        // Our settings are the only thing that can go wrong here, and nothing works without them
        for (kind, body) in networks::each(messages).expect("a network's setting failed") {
            if kind == networks::NEW_NETWORK && let Some((number, name)) = networks::named(body)
                && name == HOTSPOT.as_bytes() {
                let device = find(&body[NETWORK_HEAD..], DEVICE_PART).unwrap().try_into().unwrap();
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
            neighbor.extend(part(1, &answer.to.octets()));
            neighbor.extend(part(2, &device));
            networks.write_all(&message(networks::NEW_NEIGHBOR, networks::NEW_OR_CHANGED, &neighbor)).unwrap();
        }
        linux::send(&self.requests, &answer.message, (answer.to, ASKER));
        if answer.settled {
            println!("a device has its address, {}", answer.to);
            self.announce();
        }
    }
}

/// The one that the hotspot is on
pub fn channel() -> u8 {
    SETTINGS.lines().find_map(|line| line.strip_prefix("channel=")).unwrap().parse().unwrap()
}
