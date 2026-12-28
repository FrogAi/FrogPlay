//! Gives each device on the hotspot an address, by RFC 2131. It names no router and no name server, so the iPhone keeps
//! its own way to the internet. And how the dongle asks for an address of its own on another network.

use std::net::{IpAddr, Ipv4Addr};

/// The dongle's own address there. Nobody's home is likely to use the same ones (chosen)
pub const DONGLE: Ipv4Addr = Ipv4Addr::new(192, 168, 47, 1);
/// How many of its bits all addresses there share
pub const SHARED: u8 = 24;

/// The bytes of a device's Wi-Fi address
pub const DEVICE: usize = 6;

/// The ports of who asks for an address, and of who gives one
pub const ASKER: u16 = 68;
pub const GIVER: u16 = 67;

// What a request has before its options, which begin with the cookie
const HEAD: usize = 240;
const COOKIE: [u8; 4] = [99, 130, 83, 99];

// The options, by RFC 2132
const ADDRESS_WANTED: u8 = 50;
const END: u8 = 255;
const KIND: u8 = 53;
const LEASE: u8 = 51;
const MASK: u8 = 1;
const NAMES: u8 = 6;
const PAD: u8 = 0;
const ROUTER: u8 = 3;
const SERVER: u8 = 54;
const WISHES: u8 = 55;

// The kinds of messages
const DECLINE: u8 = 4;
const DISCOVER: u8 = 1;
const NO: u8 = 6;
const OFFER: u8 = 2;
const REQUEST: u8 = 3;
const YES: u8 = 5;

// A week in seconds, as LIVI has it, so that nobody has to ask again on the way
const LEASE_TIME: u32 = 7 * 24 * 60 * 60;
// The shortest message that every device has to take
const SHORTEST: usize = 300;

// Has an address that a device found in use by another
const NOBODY: [u8; DEVICE] = [0; DEVICE];

#[derive(Default)]
pub struct Addresses {
    given: Vec<([u8; DEVICE], Ipv4Addr)>,
}

#[derive(Debug, PartialEq)]
pub struct Answer {
    /// Whether the device has its address with this
    pub settled: bool,

    /// The device, where Linux has to be told that it's the one behind `to`
    pub device: Option<[u8; DEVICE]>,

    pub message: Vec<u8>,

    pub to: Ipv4Addr,
}

/// What another network gives the dongle
#[derive(Debug, PartialEq)]
pub struct Given {
    pub address: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub names: Vec<Ipv4Addr>,
    pub router: Ipv4Addr,

    server: Ipv4Addr,
}

impl Addresses {
    /// What a device gets for its `request`, if that calls for an answer
    pub fn answer(&mut self, request: &[u8]) -> Option<Answer> {
        let (head, options) = request.split_first_chunk::<HEAD>()?;
        // A question, from a device with an address of Wi-Fi's kind
        if head[..3] != [1, 1, DEVICE as u8] || head[236..] != COOKIE {
            return None;
        }

        let device = part(head, 28);
        if device == NOBODY {
            return None;
        }

        // One that has an address already names it here
        let current = Ipv4Addr::from(part(head, 12));
        let wanted = match option(options, ADDRESS_WANTED) {
            Some(wanted) => Some(Ipv4Addr::from(<[u8; 4]>::try_from(wanted).ok()?)),
            None => Some(current).filter(|current| !current.is_unspecified()),
        };

        let kind = match option(options, KIND)? {
            [DECLINE] => {
                if let Some(given) = self.given.iter_mut().find(|(owner, _)| *owner == device) {
                    given.0 = NOBODY;
                }
                return None;
            }
            [DISCOVER] => OFFER,
            // Somebody else's offer was the better one
            [REQUEST] if option(options, SERVER).is_some_and(|server| server != DONGLE.octets()) => return None,
            [REQUEST] if wanted? == self.address(device, wanted)? => YES,
            [REQUEST] => NO,
            _ => return None,
        };

        let mut message = vec![0; HEAD];
        message[..3].copy_from_slice(&[2, 1, DEVICE as u8]);
        // Its number, its flags, the relay's place, and the device
        for place in [4..8, 10..12, 24..44, 236..HEAD] {
            message[place.clone()].copy_from_slice(&head[place]);
        }
        message.extend([KIND, 1, kind, SERVER, 4]);
        message.extend(DONGLE.octets());

        let mut answer = Answer { settled: kind == YES, device: None, message, to: Ipv4Addr::BROADCAST };
        if kind != NO {
            let address = self.address(device, wanted)?;
            answer.message[12..16].copy_from_slice(&current.octets());
            answer.message[16..20].copy_from_slice(&address.octets());
            answer.message.extend([LEASE, 4]);
            answer.message.extend(LEASE_TIME.to_be_bytes());
            answer.message.extend([MASK, 4]);
            answer.message.extend((u32::MAX << (32 - SHARED)).to_be_bytes());

            if !current.is_unspecified() {
                answer.to = current;
            } else if head[10] & 0x80 == 0 {
                // It can take an answer at the address that it doesn't have yet
                answer.to = address;
                answer.device = Some(device);
            }
        }
        answer.message.push(END);
        answer.message.resize(answer.message.len().max(SHORTEST), PAD);

        Some(answer)
    }

    /// The device that has an `address`
    pub fn device(&self, address: IpAddr) -> Option<&[u8; DEVICE]> {
        self.given.iter().find(|(_, given)| *given == address).map(|(device, _)| device)
    }

    /// The address that a `device` has, which is written as hostapd does it
    pub fn of(&self, device: &str) -> Option<Ipv4Addr> {
        let written = |owner: &[u8; DEVICE]| owner.map(|byte| format!("{byte:02x}")).join(":");

        self.given.iter().find(|(owner, _)| written(owner) == device).map(|(_, address)| *address)
    }

    // The device's address: the one it wants, or else the one it has, or else the first, of those that nobody else has.
    // So an iPhone gets its old one back after the dongle has started again
    fn address(&mut self, device: [u8; DEVICE], wanted: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
        let [a, b, c, own] = DONGLE.octets();
        let free: Vec<_> = (own + 1..u8::MAX)
            .map(|last| Ipv4Addr::new(a, b, c, last))
            .filter(|address| self.given.iter().all(|(owner, given)| given != address || *owner == device))
            .collect();
        let current = self.given.iter().find(|(owner, _)| *owner == device).map(|(_, address)| *address);
        let address = wanted.filter(|wanted| free.contains(wanted)).or(current).or(free.first().copied())?;

        self.given.retain(|(owner, _)| *owner != device);
        self.given.push((device, address));

        Some(address)
    }
}

/// The question of `device` for an address, or for the one it was offered. Its answer has the same `number`
pub fn ask(number: [u8; 4], device: [u8; DEVICE], offer: Option<&Given>) -> Vec<u8> {
    let mut message = vec![0; HEAD];
    message[..3].copy_from_slice(&[1, 1, DEVICE as u8]);
    message[4..8].copy_from_slice(&number);
    // The answer has to go to everyone, since the dongle has no address yet
    message[10] = 0x80;
    message[28..28 + DEVICE].copy_from_slice(&device);
    message[236..].copy_from_slice(&COOKIE);

    if let Some(offer) = offer {
        message.extend([KIND, 1, REQUEST, ADDRESS_WANTED, 4]);
        message.extend(offer.address.octets());
        message.extend([SERVER, 4]);
        message.extend(offer.server.octets());
    } else {
        message.extend([KIND, 1, DISCOVER]);
    }
    message.extend([WISHES, 3, MASK, ROUTER, NAMES, END]);
    message.resize(SHORTEST, PAD);

    message
}

/// What an answer to `ask` gives, and whether that's settled and not just an offer
pub fn given(number: [u8; 4], answer: &[u8]) -> Option<(bool, Given)> {
    let (head, options) = answer.split_first_chunk::<HEAD>()?;
    if head[0] != 2 || head[4..8] != number || head[236..] != COOKIE {
        return None;
    }

    let settled = match option(options, KIND)? {
        [OFFER] => false,
        [YES] => true,
        _ => return None,
    };
    let [mask, names, router, server] = [MASK, NAMES, ROUTER, SERVER].map(|wanted| {
        let (all, _) = option(options, wanted).unwrap_or_default().as_chunks::<4>();
        all.iter().map(|address| Ipv4Addr::from(*address)).collect::<Vec<_>>()
    });

    Some((settled, Given {
        address: part(head, 16).into(), mask: *mask.first()?, names, router: *router.first()?, server: *server.first()?,
    }))
}

fn option(mut options: &[u8], wanted: u8) -> Option<&[u8]> {
    loop {
        match options {
            [PAD, rest @ ..] => options = rest,
            [id, size, rest @ ..] if *id != END => {
                let (value, rest) = rest.split_at_checked((*size).into())?;
                if *id == wanted {
                    return Some(value);
                }
                options = rest;
            }
            _ => return None,
        }
    }
}

fn part<const SIZE: usize>(head: &[u8; HEAD], place: usize) -> [u8; SIZE] {
    head[place..place + SIZE].try_into().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IPHONE: [u8; DEVICE] = [2, 3, 4, 5, 6, 7];
    const LAPTOP: [u8; DEVICE] = [2, 9, 9, 9, 9, 9];

    fn asked(addresses: &mut Addresses, device: [u8; DEVICE], kind: u8, wanted: Option<u8>) -> Option<Answer> {
        let mut request = vec![0; HEAD];
        request[..3].copy_from_slice(&[1, 1, 6]);
        request[4..8].copy_from_slice(b"this");
        request[28..34].copy_from_slice(&device);
        request[236..].copy_from_slice(&COOKIE);
        request.extend([PAD, KIND, 1, kind]);
        if let Some(last) = wanted {
            request.extend([ADDRESS_WANTED, 4, 192, 168, 47, last]);
        }
        request.push(END);

        addresses.answer(&request)
    }

    fn said(answer: &Answer) -> (u8, u8) {
        (option(&answer.message[HEAD..], KIND).unwrap()[0], answer.message[19])
    }

    #[test]
    fn asks_for_what_it_was_offered() {
        let mut home = Addresses::default();
        let number = *b"this";
        let mut answered = |offer: Option<&Given>| {
            let mut answer = home.answer(&ask(number, LAPTOP, offer)).unwrap();
            // The hotspot has none of these, and other networks have more than one name server
            let end = answer.message.iter().rposition(|byte| *byte == END).unwrap();
            answer.message.splice(end..end, [ROUTER, 4, 10, 0, 0, 1, NAMES, 8, 10, 0, 0, 2, 10, 0, 0, 3]);
            (answer.to, answer.message)
        };

        let (to, offer) = answered(None);
        assert_eq!(to, Ipv4Addr::BROADCAST);
        assert_eq!(given(*b"that", &offer), None);
        let (settled, offer) = given(number, &offer).unwrap();
        assert!(!settled);
        assert_eq!(offer.address, Ipv4Addr::new(192, 168, 47, 2));
        assert_eq!(offer.mask, Ipv4Addr::new(255, 255, 255, 0));
        assert_eq!(offer.names, [Ipv4Addr::new(10, 0, 0, 2), Ipv4Addr::new(10, 0, 0, 3)]);
        assert_eq!(offer.router, Ipv4Addr::new(10, 0, 0, 1));

        assert_eq!(given(number, &answered(Some(&offer)).1), Some((true, offer)));
    }

    #[test]
    fn gives_an_old_one_back_unless_its_taken() {
        let mut addresses = Addresses::default();
        assert_eq!(said(&asked(&mut addresses, IPHONE, REQUEST, Some(9)).unwrap()), (YES, 9));

        let refused = asked(&mut addresses, LAPTOP, REQUEST, Some(9)).unwrap();
        assert_eq!(said(&refused), (NO, 0));
        assert_eq!((refused.to, refused.device), (Ipv4Addr::BROADCAST, None));
        assert_eq!(said(&asked(&mut addresses, LAPTOP, DISCOVER, Some(9)).unwrap()), (OFFER, 2));
        // Also when it has got another one by now
        assert_eq!(said(&asked(&mut addresses, LAPTOP, REQUEST, Some(77)).unwrap()), (YES, 77));
    }

    #[test]
    fn gives_each_device_its_own() {
        let mut addresses = Addresses::default();

        let answer = asked(&mut addresses, IPHONE, DISCOVER, None).unwrap();
        assert_eq!(said(&answer), (OFFER, 2));
        assert_eq!((answer.to, answer.device, answer.settled), (Ipv4Addr::new(192, 168, 47, 2), Some(IPHONE), false));
        assert_eq!(&answer.message[4..8], b"this");
        let options = &answer.message[HEAD..];
        assert_eq!(option(options, MASK), Some([255, 255, 255, 0].as_slice()));
        assert_eq!(option(options, SERVER), Some([192, 168, 47, 1].as_slice()));
        assert_eq!((option(options, ROUTER), option(options, NAMES)), (None, None));

        assert_eq!(said(&asked(&mut addresses, LAPTOP, DISCOVER, None).unwrap()), (OFFER, 3));
        let answer = asked(&mut addresses, IPHONE, REQUEST, Some(2)).unwrap();
        assert_eq!((said(&answer), answer.settled), ((YES, 2), true));

        assert_eq!(addresses.of("02:03:04:05:06:07"), Some(Ipv4Addr::new(192, 168, 47, 2)));
        assert_eq!(addresses.of("02:03:04:05:06:08"), None);
        assert_eq!(addresses.device(Ipv4Addr::new(192, 168, 47, 3).into()), Some(&LAPTOP));
    }

    #[test]
    fn passes_over_one_thats_in_use() {
        let mut addresses = Addresses::default();
        asked(&mut addresses, IPHONE, REQUEST, Some(2));

        assert_eq!(asked(&mut addresses, IPHONE, DECLINE, Some(2)), None);
        // Nobody can ask as the one that has it
        assert_eq!(asked(&mut addresses, NOBODY, DISCOVER, None), None);
        assert_eq!(said(&asked(&mut addresses, IPHONE, DISCOVER, None).unwrap()), (OFFER, 3));
    }
}
