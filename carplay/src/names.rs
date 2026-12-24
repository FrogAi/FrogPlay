//! What our CarPlay is called on the hotspot, and what we're called as an iPhone on the way to the car, and how others
//! there find it (RFC 6762 and 6763).

use std::net::{Ipv4Addr, Ipv6Addr};

use crate::addresses::DONGLE;
use crate::pairing::NAME;

/// Where questions and answers for everyone go, and the port for them on every device
pub const EVERYONE: (Ipv4Addr, u16) = (Ipv4Addr::new(224, 0, 0, 251), 5353);
pub const EVERYONE_THERE: (Ipv6Addr, u16) = (Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb), EVERYONE.1);

/// Where our CarPlay is. DiPlay's log shows an iPhone with iOS 27.2.1 coming to this port
pub const PORT: u16 = 7000;
/// What our CarPlay can do. The Lexus says the same by cable, and mhi2 without one to an iPhone with iOS 27
pub const FEATURES: i64 = 0x61_4454_0380;
/// Which one of Apple's it's like, from LIVI and mhi2 too
pub const VERSION: &str = "950.7.1";

/// Which iPhone we are for the car (chosen): a 13 Pro, by both of its names, with what the original software says of
/// its system. CatPlay has other models with the same system
pub const IPHONE: &str = "iPhone";
pub const IPHONE_MODEL: &str = "iPhone14,2";
pub const IPHONE_SYSTEM: &str = "19A404";
pub const IPHONE_VERSION: &str = "566.25.21";
const IPHONE_BOARD: &str = "D63AP";
/// Where the car asks for CarPlay, from CatPlay
pub const IPHONE_PORT: u16 = 60000;

const HOST: &str = "carplay-dongle";
const SERVICE: [&str; 3] = ["_airplay", "_tcp", "local"];
// What the car looks for, and what only tells which device it is
const IPHONE_DEVICE: [&str; 3] = ["_device-info", "_tcp", "local"];
const IPHONE_SERVICE: [&str; 3] = ["_carplay-ctrl", "_tcp", "local"];

// The kinds of records, the class of all of them, and the mark on one that nobody else has
const ADDRESS: u16 = 1;
const LONG_ADDRESS: u16 = 28;
const PLACE: u16 = 33;
const POINTER: u16 = 12;
const TEXT: u16 = 16;
const INTERNET: u16 = 1;
const OURS_ALONE: u16 = 0x8000;

// How many seconds they're good for: those with a host's name, and the others (RFC 6762, chapter 10)
const HOST_LIFETIME: u32 = 120;
const LIFETIME: u32 = 75 * 60;

const HEADER: usize = 12;

/// Whether `message` asks for one of our names, and if it does, whether the answer may also go straight to who asks
pub fn asked(message: &[u8], ours: &[Vec<u8>]) -> Option<bool> {
    // An answer has the first bit
    if message.get(2)? & 0x80 != 0 {
        return None;
    }

    let ours: Vec<_> = ours.iter().map(|name| name.to_ascii_lowercase()).collect();
    let mut straight = None;
    let mut place = HEADER;
    for _ in 0..number(message, 4)? {
        let (name, end) = name_at(message, place)?;
        if ours.contains(&name) {
            straight = Some(straight == Some(true) || number(message, end + 2)? & OURS_ALONE != 0);
        }
        place = end + 4;
    }

    straight
}

/// The port of the car's CarPlay, if `message` says that
pub fn car_port(message: &[u8]) -> Option<u16> {
    // Only an answer has the first bit
    if message.get(2)? & 0x80 == 0 {
        return None;
    }

    let mut place = HEADER;
    for _ in 0..number(message, 4)? {
        place = name_at(message, place)?.1 + 4;
    }
    // Answers, those with a name server's word, and what else is good to know
    for _ in 0..[6, 8, 10].iter().try_fold(0, |sum, &count| Some(sum + u32::from(number(message, count)?)))? {
        let (name, end) = name_at(message, place)?;
        let content = end + 10;
        if number(message, end)? == PLACE && name.ends_with(&service()) {
            // Behind its priority and its weight
            return number(message, content + 4);
        }
        place = content + usize::from(number(message, end + 8)?);
    }

    None
}

/// Asks everyone where the car's CarPlay is
pub fn car_wanted() -> Vec<u8> {
    let kinds = [POINTER, INTERNET].map(u16::to_be_bytes).concat();

    [&[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0], service().as_slice(), &kinds].concat()
}

/// Our names on the hotspot
pub fn dongle() -> Vec<Vec<u8>> {
    vec![host(), service(), instance()]
}

/// Our names on the way to the car
pub fn iphone() -> Vec<Vec<u8>> {
    let [device, service] = [IPHONE_DEVICE, IPHONE_SERVICE].map(|service| iphone_instance(&service));

    vec![name(&[IPHONE, "local"]), name(&IPHONE_SERVICE), device, service]
}

/// All there is to say there: that an iPhone is at `address`, and that it has CarPlay. `id` is its device's address
pub fn iphone_records(address: Ipv6Addr, id: &str) -> Vec<u8> {
    let [host, service, device, instance] = iphone().try_into().unwrap();
    let place = [&[0; 4], IPHONE_PORT.to_be_bytes().as_slice(), &host].concat();
    let texts = [label(&format!("id={id}")), label(&format!("srcvers={IPHONE_VERSION}"))].concat();

    answer(&[
        record(&service, POINTER, INTERNET, LIFETIME, &instance),
        record(&instance, PLACE, INTERNET | OURS_ALONE, HOST_LIFETIME, &place),
        record(&instance, TEXT, INTERNET | OURS_ALONE, LIFETIME, &texts),
        record(&host, LONG_ADDRESS, INTERNET | OURS_ALONE, HOST_LIFETIME, &address.octets()),
        record(&device, TEXT, INTERNET | OURS_ALONE, LIFETIME, &label(&format!("model={IPHONE_BOARD}")))])
}

/// All there is to say, for every question and without one: where our CarPlay is, and which one it is, by its device's
/// address and the ID it pairs with. The flags are what every one has that works
pub fn records(device: &str, id: &str) -> Vec<u8> {
    let mut place = vec![0; 4];
    place.extend(PORT.to_be_bytes());
    place.extend(host());
    let texts = [
        format!("deviceid={device}"),
        // The lower half comes first
        format!("features={:#x},{:#x}", FEATURES as u32, FEATURES >> 32),
        "flags=0x4".into(),
        format!("pi={id}"),
        format!("srcvers={VERSION}"),
    ];
    let texts: Vec<_> = texts.iter().flat_map(|text| label(text)).collect();

    answer(&[
        record(&service(), POINTER, INTERNET, LIFETIME, &instance()),
        record(&instance(), PLACE, INTERNET | OURS_ALONE, HOST_LIFETIME, &place),
        record(&instance(), TEXT, INTERNET | OURS_ALONE, LIFETIME, &texts),
        record(&host(), ADDRESS, INTERNET | OURS_ALONE, HOST_LIFETIME, &DONGLE.octets())])
}

// One that's sure of what it says
fn answer(records: &[Vec<u8>]) -> Vec<u8> {
    [&[0, 0, 0x84, 0, 0, 0, 0, records.len() as u8, 0, 0, 0, 0], records.concat().as_slice()].concat()
}

fn host() -> Vec<u8> {
    name(&[HOST, "local"])
}

fn instance() -> Vec<u8> {
    let [service, protocol, domain] = SERVICE;

    name(&[NAME, service, protocol, domain])
}

fn iphone_instance([service, protocol, domain]: &[&str; 3]) -> Vec<u8> {
    name(&[IPHONE, service, protocol, domain])
}

fn label(text: &str) -> Vec<u8> {
    [&[text.len() as u8], text.as_bytes()].concat()
}

fn name(labels: &[&str]) -> Vec<u8> {
    let mut name: Vec<_> = labels.iter().flat_map(|text| label(text)).collect();
    name.push(0);

    name
}

// In small letters and without shortcuts, and where it ends
fn name_at(message: &[u8], mut place: usize) -> Option<(Vec<u8>, usize)> {
    let mut end = None;
    let mut name = Vec::new();
    // A shortcut leads to a name that came before, so they come to an end
    let mut start = place;
    loop {
        let size = usize::from(*message.get(place)?);
        match size {
            0 => {
                name.push(0);
                return Some((name, end.unwrap_or(place + 1)));
            }
            1..64 => {
                // No length is a capital letter
                name.extend(message.get(place..=place + size)?.to_ascii_lowercase());
                place += 1 + size;
            }
            _ => {
                let before = usize::from(number(message, place)?.checked_sub(0xc000)?);
                if before >= start {
                    return None;
                }
                end.get_or_insert(place + 2);
                (place, start) = (before, before);
            }
        }
    }
}

fn number(message: &[u8], place: usize) -> Option<u16> {
    let bytes = message.get(place..place + 2)?;

    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn record(name: &[u8], kind: u16, class: u16, lifetime: u32, content: &[u8]) -> Vec<u8> {
    let mut record = name.to_vec();
    record.extend(kind.to_be_bytes());
    record.extend(class.to_be_bytes());
    record.extend(lifetime.to_be_bytes());
    record.extend((content.len() as u16).to_be_bytes());
    record.extend(content);

    record
}

fn service() -> Vec<u8> {
    name(&SERVICE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(name: &[u8], kind: u16, class: u16) -> Vec<u8> {
        [name, &kind.to_be_bytes(), &class.to_be_bytes()].concat()
    }

    fn questions(count: u8, questions: &[Vec<u8>]) -> Vec<u8> {
        [&[0, 0, 0, 0, 0, count, 0, 0, 0, 0, 0, 0], questions.concat().as_slice()].concat()
    }

    fn dongle_asked(message: &[u8]) -> Option<bool> {
        asked(message, &dongle())
    }

    // What a reader of its own finds in an answer: names, kinds and contents
    fn found(message: &[u8]) -> Vec<(Vec<u8>, u16, Vec<u8>)> {
        let mut found = Vec::new();
        let mut place = HEADER;
        while place < message.len() {
            let (name, end) = name_at(message, place).unwrap();
            let size = usize::from(number(message, end + 8).unwrap());
            found.push((name, number(message, end).unwrap(), message[end + 10..end + 10 + size].to_vec()));
            place = end + 10 + size;
        }
        assert_eq!(number(message, 6), Some(found.len() as u16));

        found
    }

    fn small(name: Vec<u8>) -> Vec<u8> {
        name.to_ascii_lowercase()
    }

    #[test]
    fn answers_only_questions_for_us() {
        let ours = question(&service(), POINTER, INTERNET);
        assert_eq!(dongle_asked(&questions(1, std::slice::from_ref(&ours))), Some(false));
        assert_eq!(
            dongle_asked(&questions(1, &[question(&name(&["_RAOP", "_tcp", "local"]), POINTER, INTERNET)])), None);

        let mut answer = questions(1, &[ours]);
        answer[2] = 0x84;
        assert_eq!(dongle_asked(&answer), None);
    }

    #[test]
    fn broken_questions_get_no_answer() {
        let whole = questions(1, &[question(&instance(), TEXT, INTERNET)]);
        assert_eq!(dongle_asked(&whole), Some(false));
        for size in 0..whole.len() {
            assert_eq!(dongle_asked(&whole[..size]), None, "{size}");
        }

        // A shortcut that leads to itself, and one of a kind that there isn't
        for shortcut in [[0xc0, 12], [0x80, 0]] {
            assert_eq!(dongle_asked(&questions(1, &[question(&shortcut, POINTER, INTERNET)])), None);
        }
    }

    #[test]
    fn finds_the_cars_port() {
        // The car's records are in ours' form. A question in front, and another service first
        let place = [0, 0, 0, 0, 0x1b, 0x58, 0];
        let car = name(&["My Car", "_AirPlay", "_tcp", "local"]);
        let records = [
            record(&name(&["My Car", "_raop", "_tcp", "local"]), PLACE, INTERNET, 1, &[9; 7]),
            record(&service(), POINTER, INTERNET, 1, &car), record(&car, PLACE, INTERNET, 1, &place)].concat();
        let said = [
            &[0, 0, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 2], question(&car, PLACE, INTERNET).as_slice(), &records].concat();

        assert_eq!(car_port(&said), Some(7000));
        for size in 0..said.len() - 1 {
            assert_eq!(car_port(&said[..size]), None, "{size}");
        }
        assert_eq!(car_port(&car_wanted()), None);
        assert_eq!(asked(&car_wanted(), &[service()]), Some(false));
    }

    #[test]
    fn follows_shortcuts_and_capital_letters() {
        // The second name goes on where the first one has "_tcp", 6 bytes behind its start
        let other = question(&name(&["_raop", "_tcp", "local"]), POINTER, INTERNET);
        let short = [label("_AirPlay"), vec![0xc0, HEADER as u8 + 6]].concat();

        let message = questions(2, &[other, question(&short, POINTER, INTERNET | OURS_ALONE)]);
        assert_eq!(dongle_asked(&message), Some(true));
    }

    #[test]
    fn says_everything_at_once() {
        let message = records("02:00:00:00:00:01", "ours");

        let texts = [
            &b"\x1adeviceid=02:00:00:00:00:01"[..], b"\x18features=0x44540380,0x61", b"\x09flags=0x4", b"\x07pi=ours",
            b"\x0fsrcvers=950.7.1"].concat();
        assert_eq!(found(&message), [
            (service(), POINTER, instance()),
            (small(instance()), PLACE, [vec![0, 0, 0, 0, 0x1b, 0x58], host()].concat()),
            (small(instance()), TEXT, texts),
            (host(), ADDRESS, DONGLE.octets().to_vec()),
        ]);
    }

    #[test]
    fn says_where_the_iphone_is() {
        let address = Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 7);
        let message = iphone_records(address, "02:00:00:00:00:01");

        let service = name(&["_carplay-ctrl", "_tcp", "local"]);
        let instance = name(&["iPhone", "_carplay-ctrl", "_tcp", "local"]);
        let host = name(&["iPhone", "local"]);
        assert_eq!(found(&message), [
            (service, POINTER, instance.clone()),
            (small(instance.clone()), PLACE, [vec![0, 0, 0, 0, 0xea, 0x60], host.clone()].concat()),
            (small(instance), TEXT, b"\x14id=02:00:00:00:00:01\x11srcvers=566.25.21".to_vec()),
            (small(host), LONG_ADDRESS, address.octets().to_vec()),
            (small(name(&["iPhone", "_device-info", "_tcp", "local"])), TEXT, b"\x0bmodel=D63AP".to_vec()),
        ]);
    }
}
