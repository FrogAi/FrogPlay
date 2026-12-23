//! The lists of services that Bluetooth devices ask each other for (SDP): ours, for the iPhone's questions, and the
//! place of Apple's accessory service in the iPhone's. The layouts are from the Bluetooth Core Specification 5.4,
//! volume 3, part B.

/// Where our serial connection is, of the 30 channels there are (chosen)
pub const CHANNEL: u8 = 3;

/// Apple's accessory service on an iPhone, by its usual name and by the one that CarPlay's hosts know (from two
/// captures of iPhones: OCBM's, and BlueZ's issue 963)
pub const IPHONE: [u128; 2] = [0x00000000_deca_fade_deca_deafdecacafe, 0x02030302_1d19_415f_86f2_22a2106a0a77];

const ATTRIBUTES: u8 = 4;
const ERROR: u8 = 1;
const SEARCH: u8 = 2;
const SEARCH_ATTRIBUTES: u8 = 6;

const WRONG_CONTINUATION: u16 = 5;
const WRONG_HANDLE: u16 = 2;
const WRONG_QUESTION: u16 = 3;
const WRONG_SIZE: u16 = 4;

// The kinds of element, which are the upper five bits of its first byte
const NUMBER: u8 = 1;
const SEQUENCE: u8 = 6;
const UUID: u8 = 3;

// What the short forms of a UUID go into
const BASE: u128 = 0x00000000_0000_1000_8000_00805f9b34fb;
const RFCOMM: u128 = BASE | 3 << 96;

const HANDLE: [u8; 4] = [0, 1, 0, 0];
const PROTOCOLS: u16 = 4;
/// Our one record, by its attributes' numbers
const RECORD: [(u16, &[u8]); 6] = [
    // Its handle
    (0, &[0x0a, HANDLE[0], HANDLE[1], HANDLE[2], HANDLE[3]]),
    // What it is: Apple's accessory service, on the accessory's side
    (1, b"\x35\x11\x1c\0\0\0\0\xde\xca\xfa\xde\xde\xca\xde\xaf\xde\xca\xca\xff"),
    // L2CAP, and RFCOMM on our channel
    (PROTOCOLS, &[0x35, 12, 0x35, 3, 0x19, 1, 0, 0x35, 5, 0x19, 0, 3, 0x08, CHANNEL]),
    // In the public list
    (5, &[0x35, 3, 0x19, 0x10, 2]),
    // A serial port, 1.0
    (9, &[0x35, 8, 0x35, 6, 0x19, 0x11, 1, 0x09, 1, 0]),
    // Its name
    (0x100, b"\x25\x0eWireless iAPv2"),
];

/// The service that our record is about
pub const OURS: u128 = u128::from_be_bytes(*RECORD[1].1.last_chunk().unwrap());

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    // Its kind and what's in it
    fn element(&mut self) -> Option<(u8, &'a [u8])> {
        let [first] = self.take()?;
        let size = match first & 7 {
            5 => u8::from_be_bytes(self.take()?).into(),
            6 => u16::from_be_bytes(self.take()?).into(),
            7 => u32::from_be_bytes(self.take()?) as usize,
            power => 1 << power,
        };
        let (data, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;

        Some((first >> 3, data))
    }

    fn sequence(&mut self) -> Option<Vec<(u8, &'a [u8])>> {
        let (SEQUENCE, data) = self.element()? else {
            return None;
        };
        let mut inner = Reader(data);
        let mut elements = Vec::new();
        while !inner.0.is_empty() {
            elements.push(inner.element()?);
        }

        Some(elements)
    }

    fn take<const SIZE: usize>(&mut self) -> Option<[u8; SIZE]> {
        let (data, rest) = self.0.split_first_chunk()?;
        self.0 = rest;

        Some(*data)
    }
}

/// What goes back for an iPhone's `question`, in at most `limit` bytes
pub fn answer(question: &[u8], limit: usize) -> Vec<u8> {
    let Some((&[kind, first, second, high, low], body)) = question.split_first_chunk() else {
        return message(ERROR, [0, 0], &WRONG_SIZE.to_be_bytes());
    };

    let result = if usize::from(u16::from_be_bytes([high, low])) == body.len() {
        answer_body(kind, &mut Reader(body), limit)
    } else {
        Err(WRONG_SIZE)
    };
    match result {
        Ok(body) => message(kind + 1, [first, second], &body),
        Err(code) => message(ERROR, [first, second], &code.to_be_bytes()),
    }
}

fn answer_body(kind: u8, question: &mut Reader, limit: usize) -> Result<Vec<u8>, u16> {
    let matches = match kind {
        ATTRIBUTES if question.take().ok_or(WRONG_QUESTION)? != HANDLE => return Err(WRONG_HANDLE),
        ATTRIBUTES => true,
        SEARCH | SEARCH_ATTRIBUTES => fits(&question.sequence().ok_or(WRONG_QUESTION)?),
        _ => return Err(WRONG_QUESTION),
    };
    let most = usize::from(u16::from_be_bytes(question.take().ok_or(WRONG_QUESTION)?));

    if kind == SEARCH {
        let handles = &HANDLE[..HANDLE.len() * usize::from(matches)];
        // One record at most, which always fits
        return Ok([&[0, matches.into(), 0, matches.into()], handles, &[0]].concat());
    }

    let wanted = question.sequence().ok_or(WRONG_QUESTION)?;
    let mut list = Vec::new();
    if matches {
        list = attributes(&wanted).ok_or(WRONG_QUESTION)?;
    }
    if kind == SEARCH_ATTRIBUTES {
        list = sequence(&list);
    }

    let start = match question.0 {
        [0] => 0,
        [2, high, low] => u16::from_be_bytes([*high, *low]).into(),
        _ => return Err(WRONG_CONTINUATION),
    };
    let left = list.get(start..).ok_or(WRONG_CONTINUATION)?;
    // The message's own five bytes, two for the size and three to go on with come on top
    let size = left.len().min(most).min(limit - 10);
    let mut body = [&(size as u16).to_be_bytes(), &left[..size]].concat();
    if size == left.len() {
        body.push(0);
    } else {
        body.push(2);
        body.extend(((start + size) as u16).to_be_bytes());
    }

    Ok(body)
}

// Our record, with only the attributes that were asked for, by number or from one number to another
fn attributes(wanted: &[(u8, &[u8])]) -> Option<Vec<u8>> {
    let mut ranges = Vec::new();
    for element in wanted {
        ranges.push(match *element {
            (NUMBER, &[high, low]) => {
                let number = u16::from_be_bytes([high, low]);
                number..=number
            }
            (NUMBER, &[a, b, c, d]) => u16::from_be_bytes([a, b])..=u16::from_be_bytes([c, d]),
            _ => return None,
        });
    }

    let list: Vec<_> = RECORD
        .iter()
        .filter(|(number, _)| ranges.iter().any(|range| range.contains(number)))
        .flat_map(|(number, value)| [&[0x09], number.to_be_bytes().as_slice(), value].concat())
        .collect();

    Some(sequence(&list))
}

/// The channel of the service in the iPhone's answer to `question`, if it has one
pub fn channel(answer: &[u8]) -> Option<u8> {
    let (&[kind, _, _, _, _, _, _], list) = answer.split_first_chunk()?;
    if kind != SEARCH_ATTRIBUTES + 1 {
        return None;
    }

    // The records, in each the one attribute asked for, and in that a sequence for each protocol
    let (_, record) = *Reader(list).sequence()?.first()?;
    let mut record = Reader(record);
    record.element()?;
    for (_, protocol) in record.sequence()? {
        let mut protocol = Reader(protocol);
        if uuid(protocol.element()?) == Some(RFCOMM) {
            let (NUMBER, &[channel]) = protocol.element()? else {
                return None;
            };
            return Some(channel);
        }
    }

    None
}

// Whether each service that's asked for is somewhere in our record
fn fits(pattern: &[(u8, &[u8])]) -> bool {
    let ours: Vec<_> = RECORD.iter().flat_map(|(_, value)| uuids(value)).collect();

    pattern.iter().all(|element| uuid(*element).is_some_and(|wanted| ours.contains(&wanted)))
}

fn message(kind: u8, number: [u8; 2], body: &[u8]) -> Vec<u8> {
    [&[kind], number.as_slice(), &(body.len() as u16).to_be_bytes(), body].concat()
}

/// Asks an iPhone where `service` is
pub fn question(service: u128) -> Vec<u8> {
    let [high, low] = PROTOCOLS.to_be_bytes();
    let pattern = sequence(&[&[0x1c], service.to_be_bytes().as_slice()].concat());

    let wanted = sequence(&[0x09, high, low]);
    message(SEARCH_ATTRIBUTES, [0, 1], &[&pattern, [0xff, 0xff].as_slice(), &wanted, &[0]].concat())
}

// All of ours are shorter than 256 bytes
fn sequence(data: &[u8]) -> Vec<u8> {
    [&[0x35, data.len() as u8], data].concat()
}

fn uuid((kind, data): (u8, &[u8])) -> Option<u128> {
    match *data {
        _ if kind != UUID => None,
        [a, b] => Some(BASE | u128::from(u16::from_be_bytes([a, b])) << 96),
        [a, b, c, d] => Some(BASE | u128::from(u32::from_be_bytes([a, b, c, d])) << 96),
        _ => Some(u128::from_be_bytes(data.try_into().ok()?)),
    }
}

// All that's in one of our own values, at any depth
fn uuids(value: &[u8]) -> Vec<u128> {
    let mut found = Vec::new();
    let mut value = Reader(value);
    while let Some((kind, data)) = value.element() {
        if kind == SEQUENCE {
            found.extend(uuids(data));
        } else {
            found.extend(uuid((kind, data)));
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYTHING: &str = "35050a0000ffff";
    // What an iPhone looks for, as a pattern of one service
    const OURS: &str = "35111c00000000decafadedecadeafdecacaff";
    const LIMIT: usize = 672;
    // As a real dongle's was captured, but for the channel, its place 48 in it (OCBM, commit 1173ebb120cb)
    const RECORD: &str = concat!(
        "35570900000a000100000900013511", "1c00000000decafadedecadeafdecacaff", "090004350c3503190100", "350519000308",
        "03", "0900053503191002", "09000935083506191101090100", "090100250e576972656c657373206941507632");

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|place| u8::from_str_radix(&hex[place..][..2], 16).unwrap()).collect()
    }

    // A question or an answer, with its header in front of what's in it
    fn full(kind: u8, body: &str) -> Vec<u8> {
        message(kind, [0, 9], &bytes(body))
    }

    #[test]
    fn answers_a_part_at_a_time() {
        let mut joined: Vec<u8> = Vec::new();
        let mut going_on = "00".to_string();
        while joined.is_empty() || going_on != "00" {
            let answer = answer(&full(ATTRIBUTES, &format!("000100000007{EVERYTHING}{going_on}")), LIMIT);
            let size = usize::from(answer[6]);
            assert!(answer[0] == 5 && size <= 7, "{answer:02x?}");

            joined.extend(&answer[7..][..size]);
            going_on = answer[7 + size..].iter().map(|byte| format!("{byte:02x}")).collect();
        }

        assert_eq!(joined, bytes(RECORD));
    }

    #[test]
    fn answers_no_longer_than_the_connection_takes() {
        // The least that Bluetooth allows a connection
        let answer = answer(&full(SEARCH_ATTRIBUTES, &format!("{OURS}ffff{EVERYTHING}00")), 48);

        assert_eq!(answer.len(), 48);
        assert_eq!(answer[45..], [2, 0, 38]);
    }

    #[test]
    fn answers_nothing_for_another_service() {
        let other = "350319110e";

        assert_eq!(answer(&full(SEARCH, &format!("{other}000a00")), LIMIT), full(3, "0000000000"));
        assert_eq!(
            answer(&full(SEARCH_ATTRIBUTES, &format!("{other}ffff{EVERYTHING}00")), LIMIT), full(7, "0002350000"));
    }

    #[test]
    fn answers_only_the_attributes_asked_for() {
        // The first by its number, and the last by a range that starts behind the others
        let answer = answer(&full(ATTRIBUTES, "00010000ffff35080900000a0010ffff00"), LIMIT);

        assert_eq!(answer, full(5, "001d351b0900000a00010000090100250e576972656c65737320694150763200"));
    }

    #[test]
    fn answers_with_the_whole_record() {
        assert_eq!(answer(&full(SEARCH, &format!("{OURS}000a00")), LIMIT), full(3, "000100010001000000"));
        assert_eq!(
            answer(&full(ATTRIBUTES, &format!("0001000002a0{EVERYTHING}00")), LIMIT),
            full(5, &format!("0059{RECORD}00")));
        assert_eq!(
            answer(&full(SEARCH_ATTRIBUTES, &format!("{OURS}ffff{EVERYTHING}00")), LIMIT),
            full(7, &format!("005b3559{RECORD}00")));
    }

    #[test]
    fn finds_an_iphones_channel() {
        // As its record has them, with L2CAP in front of RFCOMM
        let record = "35133511090004350c3503190100350519000308";

        assert_eq!(channel(&full(7, &format!("0015{record}0100"))), Some(1));
        assert_eq!(channel(&full(7, "0002350000")), None);
        assert_eq!(channel(&full(ERROR, "0003")), None);
    }

    #[test]
    fn knows_a_service_by_its_short_forms() {
        for short in ["3503190003", "35051a00000003", "3506190003190100"] {
            let answer = answer(&full(SEARCH, &format!("{short}000a00")), LIMIT);

            assert_eq!(answer, full(3, "000100010001000000"), "{short}");
        }
    }

    #[test]
    fn says_what_is_wrong() {
        for (kind, body, error) in [
            (ATTRIBUTES, format!("00010001ffff{EVERYTHING}00"), WRONG_HANDLE),
            (SEARCH, "35".into(), WRONG_QUESTION),
            (SEARCH_ATTRIBUTES, format!("{OURS}ffff350319000100"), WRONG_QUESTION),
            (8, String::new(), WRONG_QUESTION),
            (ATTRIBUTES, format!("00010000ffff{EVERYTHING}02ffff"), WRONG_CONTINUATION),
        ] {
            assert_eq!(answer(&full(kind, &body), LIMIT), full(ERROR, &format!("{error:04x}")), "{body}");
        }

        let mut cut = full(SEARCH, &format!("{OURS}000a00"));
        cut.pop();
        assert_eq!(answer(&cut, LIMIT), full(ERROR, "0004"));
    }
}
