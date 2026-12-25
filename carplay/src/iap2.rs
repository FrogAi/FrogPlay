//! Apple's accessory protocol (iAP2): the link over Bluetooth's serial connection or inside CarPlay, where we're the
//! accessory, or over a cable, where we're the car's iPhone, and the messages in it. None of them loses anything on the
//! way, so nothing but the link's start is sent twice.

use std::collections::VecDeque;
use std::mem;
use std::ops::Range;
use std::task::Poll;
use std::time::{Duration, Instant};

const MARKER: [u8; 6] = [0xff, 0x55, 2, 0, 0xee, 0x10];
// How often to say the marker and the start again, as LIVI, mhi2 and xcertplay do
const MARKER_PAUSE: Duration = Duration::from_millis(1000);
const START_PAUSE: Duration = Duration::from_millis(500);

const PACKET: [u8; 2] = [0xff, 0x5a];
const HEADER: usize = 9;

const ACKNOWLEDGED: u8 = 0x40;
const RESET: u8 = 0x10;
const START: u8 = 0x80;

const CONTROL: u8 = 10;
// As DiPlay sends them, which an iPhone with iOS 27.2.1 takes: version 1, at most 4 packets unanswered and 65,535 bytes
// in one, sent again after 4000 ms and answered within 500, at most 4 times and after 3 packets, and then what's
// carried, each with its number, kind and version: control, an app's data, and files
const VALUES: [u8; 19] = [1, 4, 0xff, 0xff, 0x0f, 0xa0, 1, 0xf4, 4, 3, CONTROL, 0, 2, 11, 2, 1, 12, 1, 2];
// The times and counts among them. Where they're all zero nobody acknowledges anything
const TIMES: Range<usize> = 4..10;
// How many packets an iPhone takes unanswered, as the original software told the Lexus
const IPHONE_WINDOW: u8 = 127;

const MESSAGE: [u8; 2] = [0x40, 0x40];
const MESSAGE_HEADER: usize = 6;
/// The number of the message that ends the check of an accessory's chip. CatPlay, LIVI and xcertplay agree on it
pub const SIGNED_IN: u16 = 0xaa05;

#[derive(PartialEq)]
enum State {
    Marking,
    Starting,
    Up,
}

pub struct Link {
    is_iphone: bool,
    is_quiet: bool,

    acknowledged: u8,
    // The number that messages have among what's carried
    control: u8,
    number: u8,
    theirs: u8,
    window: u8,

    largest: usize,

    again: Instant,
    state: State,

    incoming: Vec<u8>,
    message: Vec<u8>,
    outgoing: Vec<Vec<u8>>,
    values: Vec<u8>,
    // Messages, or what's left of the first one
    waiting: VecDeque<Vec<u8>>,
}

#[derive(Clone)]
pub struct Message {
    pub id: u16,
    pub parameters: Vec<u8>,
}

struct Packet {
    acknowledged: u8,
    control: u8,
    number: u8,
    session: u8,

    data: Vec<u8>,
}

impl Link {
    pub fn new(now: Instant) -> Self {
        Self {
            is_iphone: false,
            is_quiet: false,

            acknowledged: 0,
            control: CONTROL,
            number: 0,
            theirs: 0,
            window: 0,

            largest: 0,

            again: now + MARKER_PAUSE,
            state: State::Marking,

            incoming: Vec::new(),
            message: Vec::new(),
            outgoing: vec![MARKER.to_vec()],
            values: VALUES.to_vec(),
            waiting: VecDeque::new(),
        }
    }

    /// The iPhone's end, which only answers how the accessory starts
    pub fn iphone(now: Instant) -> Self {
        Self { is_iphone: true, outgoing: vec![], ..Self::new(now) }
    }

    /// One inside a CarPlay session, where LIVI and xcertplay leave the acknowledging to TCP
    pub fn quiet(now: Instant) -> Self {
        let mut link = Self::new(now);
        link.values[TIMES].fill(0);

        link
    }

    /// Whether the other end has said anything yet
    pub fn answered(&self) -> bool {
        self.state != State::Marking
    }

    /// When `repeat` has something to do, if nothing comes before that
    pub fn due(&self) -> Option<Instant> {
        (!self.is_iphone && self.state != State::Up).then_some(self.again)
    }

    /// What has to be written now, packet by packet
    pub fn outgoing(&mut self) -> Vec<Vec<u8>> {
        mem::take(&mut self.outgoing)
    }

    /// Takes what came from the other end, and gives back the messages that are whole by now
    pub fn receive(&mut self, now: Instant, data: &[u8]) -> Result<Vec<Message>, &'static str> {
        self.incoming.extend(data);

        let mut messages = Vec::new();
        while !self.incoming.is_empty() {
            if self.incoming.starts_with(&MARKER) {
                self.incoming.drain(..MARKER.len());
                if self.is_iphone {
                    self.outgoing.push(MARKER.to_vec());
                } else if self.state == State::Marking {
                    self.state = State::Starting;
                    self.start(now);
                }
            } else if MARKER.starts_with(&self.incoming) || PACKET.starts_with(&self.incoming) {
                break;
            } else {
                match self.packet() {
                    Poll::Ready(Some(packet)) => messages.extend(self.take(packet)?),
                    // Something else, up to where the next one starts
                    Poll::Ready(None) => {
                        self.incoming.remove(0);
                    }
                    Poll::Pending => break,
                }
            }
        }

        Ok(messages)
    }

    /// Says again what wasn't answered, once that's due
    pub fn repeat(&mut self, now: Instant) {
        if self.due().is_none_or(|due| now < due) {
            return;
        }

        if self.state == State::Marking {
            self.outgoing.push(MARKER.to_vec());
            self.again = now + MARKER_PAUSE;
        } else {
            self.start(now);
        }
    }

    /// Before the link has started, a message waits for that
    pub fn send(&mut self, message: &[u8]) {
        self.waiting.push_back(message.to_vec());
        self.send_waiting();
    }

    fn acknowledge(&mut self) {
        self.outgoing.push(packet(ACKNOWLEDGED, self.number, self.theirs, 0, &[]));
    }

    // To all that the accessory wants, but for how much it may send at once
    fn agree(&mut self, wanted: Vec<u8>) -> Result<(), &'static str> {
        let (carried, _) = wanted.get(TIMES.end..).unwrap_or_default().as_chunks();
        let Some([control, ..]) = carried.iter().find(|[_, kind, _]| *kind == 0) else {
            return Err("the car's link carries no messages");
        };

        self.control = *control;
        self.values = wanted;
        self.values[1] = IPHONE_WINDOW;
        self.state = State::Starting;
        self.outgoing.push(packet(START | ACKNOWLEDGED, self.number, self.theirs, 0, &self.values));

        Ok(())
    }

    // The packet at the front, once all of it is there, or none if it isn't one
    fn packet(&mut self) -> Poll<Option<Packet>> {
        if !self.incoming.starts_with(&PACKET) {
            return Poll::Ready(None);
        }
        let Some(header) = self.incoming.first_chunk::<HEADER>() else {
            return Poll::Pending;
        };

        let &[_, _, high, low, control, number, acknowledged, session, _] = header;
        let size = usize::from(u16::from_be_bytes([high, low]));
        if size < HEADER || sum(header) != 0 {
            return Poll::Ready(None);
        }
        let Some(data) = self.incoming.get(HEADER..size) else {
            return Poll::Pending;
        };
        if sum(data) != 0 {
            return Poll::Ready(None);
        }

        // Without its checksum
        let data = data[..data.len().saturating_sub(1)].to_vec();
        self.incoming.drain(..size);

        Poll::Ready(Some(Packet { acknowledged, control, number, session, data }))
    }

    fn send_waiting(&mut self) {
        while self.state == State::Up && self.number.wrapping_sub(self.acknowledged) < self.window
            && let Some(mut data) = self.waiting.pop_front() {
            // The packet's header and the checksum behind its data count too
            let most = self.largest - HEADER - 1;
            if data.len() > most {
                self.waiting.push_front(data.split_off(most));
            }

            self.number = self.number.wrapping_add(1);
            self.outgoing.push(packet(ACKNOWLEDGED, self.number, self.theirs, self.control, &data));
            if self.is_quiet {
                self.acknowledged = self.number;
            }
        }
    }

    fn start(&mut self, now: Instant) {
        self.outgoing.push(packet(START, self.number, 0, 0, &self.values));
        self.again = now + START_PAUSE;
    }

    fn take(&mut self, packet: Packet) -> Result<Vec<Message>, &'static str> {
        if packet.control & RESET != 0 {
            return Err("the other end closed the link");
        }
        if packet.control & START != 0 {
            // It comes again when our answer was too late, and then needs the same one
            let Some(&[_, window, high, low]) = packet.data.first_chunk() else {
                return Err("the other end's start is too short");
            };
            self.largest = u16::from_be_bytes([high, low]).into();
            if self.largest <= HEADER + 1 {
                return Err("the other end takes no data");
            }
            self.is_quiet = packet.data.get(TIMES).is_some_and(|times| times.iter().all(|&time| time == 0));
            self.window = window;
            self.theirs = packet.number;
            if self.is_iphone {
                self.agree(packet.data)?;
            } else {
                self.state = State::Up;
                self.acknowledge();
            }
            return Ok(Vec::new());
        }
        if self.is_iphone && self.state == State::Starting && packet.acknowledged == self.number {
            self.state = State::Up;
            self.send_waiting();
        }
        if self.state != State::Up {
            return Ok(Vec::new());
        }

        // Never more than was sent
        if self.number.wrapping_sub(packet.acknowledged) < self.number.wrapping_sub(self.acknowledged) {
            self.acknowledged = packet.acknowledged;
            self.send_waiting();
        }
        if packet.data.is_empty() {
            return Ok(Vec::new());
        }

        // One that came before is only answered again
        let mut messages = Vec::new();
        if packet.number == self.theirs.wrapping_add(1) {
            self.theirs = packet.number;
            if packet.session == self.control {
                self.message.extend(packet.data);
                messages = self.whole_messages()?;
            }
        } else {
            println!("packet {} came after {}", packet.number, self.theirs);
        }
        if !self.is_quiet {
            self.acknowledge();
        }

        Ok(messages)
    }

    fn whole_messages(&mut self) -> Result<Vec<Message>, &'static str> {
        let mut messages = Vec::new();
        while let Some(&[first, second, high, low, id_high, id_low]) = self.message.first_chunk() {
            let size = usize::from(u16::from_be_bytes([high, low]));
            if [first, second] != MESSAGE || size < MESSAGE_HEADER {
                return Err("something else came in place of a message");
            }
            let Some(parameters) = self.message.get(MESSAGE_HEADER..size) else {
                break;
            };
            messages.push(Message { id: u16::from_be_bytes([id_high, id_low]), parameters: parameters.to_vec() });
            self.message.drain(..size);
        }

        Ok(messages)
    }
}

impl Message {
    /// What's in the parameter `id`, if there is one
    pub fn parameter(&self, id: u16) -> Option<&[u8]> {
        let mut rest = self.parameters.as_slice();
        while let Some(&[high, low, id_high, id_low]) = rest.first_chunk() {
            let (parameter, others) = rest.split_at_checked(u16::from_be_bytes([high, low]).into())?;
            let value = parameter.get(4..)?;
            if u16::from_be_bytes([id_high, id_low]) == id {
                return Some(value);
            }
            rest = others;
        }

        None
    }
}

/// A message with parameters that `parameter` made
pub fn message(id: u16, parameters: &[Vec<u8>]) -> Vec<u8> {
    let parameters = parameters.concat();
    let size = (MESSAGE_HEADER + parameters.len()) as u16;

    [MESSAGE, size.to_be_bytes(), id.to_be_bytes()].concat().into_iter().chain(parameters).collect()
}

fn packet(control: u8, number: u8, acknowledged: u8, session: u8, data: &[u8]) -> Vec<u8> {
    let mut size = HEADER;
    if !data.is_empty() {
        size += data.len() + 1;
    }

    let [high, low] = (size as u16).to_be_bytes();
    let mut packet = vec![PACKET[0], PACKET[1], high, low, control, number, acknowledged, session];
    packet.push(sum(&packet).wrapping_neg());
    if !data.is_empty() {
        packet.extend(data);
        packet.push(sum(data).wrapping_neg());
    }

    packet
}

pub fn parameter(id: u16, value: &[u8]) -> Vec<u8> {
    [&(4 + value.len() as u16).to_be_bytes(), id.to_be_bytes().as_slice(), value].concat()
}

fn sum(data: &[u8]) -> u8 {
    data.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

/// Text ends with a zero
pub fn text(id: u16, value: &str) -> Vec<u8> {
    parameter(id, &[value.as_bytes(), &[0]].concat())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const ASK: [u8; 6] = [0x40, 0x40, 0, 6, 0x1d, 0];

    /// What an iPhone says inside a session, and what it gets for it. The last one is a message, and so is its answer
    pub fn iphone_inside() -> [(Vec<u8>, Vec<Vec<u8>>); 3] {
        let mut values = VALUES;
        values[TIMES].fill(0);
        let message = packet(ACKNOWLEDGED, 0xf6, 0, CONTROL, &[0x40, 0x40, 0, 6, 0x4e, 0x0d]);

        [
            (MARKER.to_vec(), vec![MARKER.to_vec(), packet(START, 0, 0, 0, &values)]),
            (packet(START | ACKNOWLEDGED, 0xf5, 0, 0, &values), vec![packet(ACKNOWLEDGED, 0, 0xf5, 0, &[])]),
            (message, vec![packet(ACKNOWLEDGED, 1, 0xf6, CONTROL, b"answer")]),
        ]
    }

    fn receive(link: &mut Link, data: &[u8]) -> Vec<(u16, Vec<u8>)> {
        let messages = link.receive(Instant::now(), data).unwrap();

        messages.into_iter().map(|message| (message.id, message.parameters)).collect()
    }

    // An iPhone's end: what it takes at most, its start, and its numbers go on from 0xf6
    fn started(window: u8, largest: u16) -> Link {
        let mut link = Link::new(Instant::now());
        let mut values = VALUES;
        values[1] = window;
        values[2..4].copy_from_slice(&largest.to_be_bytes());

        receive(&mut link, &MARKER);
        receive(&mut link, &packet(START | ACKNOWLEDGED, 0xf5, 0, 0, &values));
        link.outgoing();

        link
    }

    #[test]
    fn answers_a_repeated_packet_without_taking_it_twice() {
        let mut link = started(4, 0xffff);
        let ask = packet(ACKNOWLEDGED, 0xf6, 0, CONTROL, &ASK);

        assert_eq!(receive(&mut link, &ask), [(0x1d00, vec![])]);
        assert_eq!(receive(&mut link, &ask), []);
        assert_eq!(link.outgoing().concat(), packet(ACKNOWLEDGED, 0, 0xf6, 0, &[]).repeat(2));
    }

    #[test]
    fn answers_a_repeated_start_the_same_way() {
        let mut link = Link::new(Instant::now());
        receive(&mut link, &MARKER);
        link.outgoing();

        let start = packet(START | ACKNOWLEDGED, 144, 0, 0, &VALUES);
        receive(&mut link, &start);
        let answer = link.outgoing().concat();
        receive(&mut link, &start);

        assert_eq!(answer, packet(ACKNOWLEDGED, 0, 144, 0, &[]));
        assert_eq!(link.outgoing().concat(), answer);
        assert!(link.due().is_none());
    }

    #[test]
    fn ends_when_the_iphone_does() {
        let mut link = started(4, 0xffff);

        assert!(link.receive(Instant::now(), &packet(RESET, 0xf6, 0, 0, &[])).is_err());
    }

    #[test]
    fn finds_a_parameter() {
        let parameters = [parameter(2, &[7]), parameter(9, &[]), text(1, "Test")].concat();
        let message = Message { id: 0, parameters };

        assert_eq!(message.parameter(1), Some(b"Test\0".as_slice()));
        assert_eq!(message.parameter(9), Some([].as_slice()));
        assert_eq!(message.parameter(3), None);
    }

    #[test]
    fn finds_the_marker_behind_anything() {
        let packet = packet(ACKNOWLEDGED, 1, 0, CONTROL, &ASK);
        for before in [&[0, 0, 0], [0xff, 0x55, 0].as_slice(), &[0xff, 0x5a, 1], &packet] {
            let mut link = Link::new(Instant::now());
            receive(&mut link, &[before, &MARKER].concat());

            assert!(link.answered(), "{before:02x?}");
        }
    }

    #[test]
    fn is_the_iphone_that_a_car_wants() {
        let mut link = Link::iphone(Instant::now());
        link.send(&ASK);
        assert!(link.outgoing().is_empty());
        receive(&mut link, &MARKER);
        assert_eq!(link.outgoing().concat(), MARKER);

        // What the Lexus wants, by docs/lexus.md, and the original software's answer to it
        let mut wanted = [1, 5, 0xff, 0xff, 0x07, 0xd0, 0, 22, 2, 3, 1, 0, 2, 2, 1, 2];
        receive(&mut link, &packet(START, 0x2b, 0, 0, &wanted));
        wanted[1] = 127;
        assert_eq!(link.outgoing().concat(), packet(START | ACKNOWLEDGED, 0, 0x2b, 0, &wanted));
        assert!(link.due().is_none());

        receive(&mut link, &packet(ACKNOWLEDGED, 0x2b, 0, 0, &[]));
        assert_eq!(link.outgoing().concat(), packet(ACKNOWLEDGED, 1, 0x2b, 1, &ASK));
        assert_eq!(receive(&mut link, &packet(ACKNOWLEDGED, 0x2c, 1, 1, &ASK)), [(0x1d00, vec![])]);
        assert_eq!(link.outgoing().concat(), packet(ACKNOWLEDGED, 1, 0x2c, 0, &[]));
    }

    #[test]
    fn joins_messages_from_any_pieces() {
        let mut link = started(4, 0xffff);
        let long = message(0xaa02, &[parameter(0, &[0xff; 32])]);
        let data = [ASK.as_slice(), &long].concat();
        let packets = [
            // What isn't a packet, among it one whose header is wrong and one whose data is
            vec![0, 0xff, 0x55, 0xff, 0x5a, 0, 9, 0x40, 0, 0, 0, 0],
            packet(ACKNOWLEDGED, 0xf6, 0, CONTROL, &data[..20]),
            [&packet(ACKNOWLEDGED, 0xf7, 0, CONTROL, &data[20..])[..37], &[0]].concat(),
            packet(ACKNOWLEDGED, 0xf7, 0, CONTROL, &data[20..]),
        ].concat();

        let messages: Vec<_> = packets.iter().flat_map(|byte| receive(&mut link, &[*byte])).collect();

        assert_eq!(messages, [(0x1d00, vec![]), (0xaa02, long[6..].to_vec())]);
    }

    #[test]
    fn matches_known_bytes() {
        // Worked out by hand from the layouts, not with this code
        let wifi = message(0x5703, &[text(1, "Test"), text(2, "12345678"), parameter(3, &[2]), parameter(4, &[36])]);

        assert_eq!(
            wifi, b"@@\0\x26\x57\x03\0\x09\0\x01Test\0\0\x0d\0\x0212345678\0\0\x05\0\x03\x02\0\x05\0\x04\x24");
        assert_eq!(packet(ACKNOWLEDGED, 99, 144, 0, &[]), [0xff, 0x5a, 0, 9, 0x40, 0x63, 0x90, 0, 0x6b]);
        assert_eq!(
            packet(ACKNOWLEDGED, 246, 99, 10, &ASK),
            [0xff, 0x5a, 0, 16, 0x40, 0xf6, 0x63, 0x0a, 0xf4, 0x40, 0x40, 0, 6, 0x1d, 0, 0x5d]);
    }

    #[test]
    fn nobody_acknowledges_inside_a_session() {
        let mut link = Link::quiet(Instant::now());
        for (says, answer) in iphone_inside() {
            if !receive(&mut link, &says).is_empty() {
                link.send(b"answer");
            }
            assert_eq!(link.outgoing(), answer);
        }

        // More than fit in the window
        for _ in 0..6 {
            link.send(&[1]);
        }
        assert_eq!(link.outgoing(), [2, 3, 4, 5, 6, 7].map(|number| packet(ACKNOWLEDGED, number, 0xf6, CONTROL, &[1])));
    }

    #[test]
    fn repeats_its_start_until_its_answered() {
        let begin = Instant::now();
        let mut link = Link::new(begin);
        let start = packet(START, 0, 0, 0, &VALUES);
        assert_eq!(link.outgoing().concat(), MARKER);

        link.repeat(begin + MARKER_PAUSE - Duration::from_millis(1));
        assert_eq!(link.outgoing().concat(), []);
        link.repeat(begin + MARKER_PAUSE);
        assert_eq!(link.outgoing().concat(), MARKER);

        link.receive(begin, &MARKER).unwrap();
        assert_eq!(link.outgoing().concat(), start);
        link.repeat(begin + START_PAUSE);
        assert_eq!(link.outgoing().concat(), start);
    }

    #[test]
    fn sends_no_more_than_the_iphone_takes() {
        let mut link = started(2, 20);

        // Ten bytes fit in a packet of 20
        link.send(&[1; 25]);
        let first = [1, 2].map(|number| packet(ACKNOWLEDGED, number, 0xf5, CONTROL, &[1; 10]));
        assert_eq!(link.outgoing().concat(), first.concat());

        receive(&mut link, &packet(ACKNOWLEDGED, 0xf5, 1, 0, &[]));
        assert_eq!(link.outgoing().concat(), packet(ACKNOWLEDGED, 3, 0xf5, CONTROL, &[1; 5]));
    }
}
