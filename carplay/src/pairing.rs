//! Bluetooth's settings, and who may pair and connect, in Linux's management messages. Their numbers and layouts are
//! from BlueZ's doc/mgmt-protocol.rst.

use std::collections::VecDeque;

use crate::services;

pub const ADDRESS: usize = 6;
/// The iPhone's address with its kind, the key's kind, the key, and a length that only old devices use
pub const KEY: usize = 25;

pub const NAME: &str = "CarPlay Dongle";
/// What tells an iPhone that this is a car with CarPlay (from CatPlay, LIVI and a captured dongle, which all agree)
const CARPLAY: u128 = 0xec884348_cd41_40a2_9727_575d50bf1fd3;

// Commands
const ADD_DEVICE: u16 = 0x33;
const ADD_SERVICE: u16 = 0x10;
const DONT_PAIR: u16 = 0x1d;
const HANG_UP: u16 = 0x14;
const LOAD_KEYS: u16 = 0x12;
const PAIR: u16 = 0x1c;
const READ_INFORMATION: u16 = 0x04;
const REMOVE_DEVICE: u16 = 0x34;
const REMOVE_SERVICE: u16 = 0x11;
const SET_ABILITIES: u16 = 0x18;
const SET_CALLABLE: u16 = 0x07;
const SET_CLASS: u16 = 0x0e;
const SET_DEFAULTS: u16 = 0x4c;
const SET_FOUND: u16 = 0x06;
const SET_LOW_ENERGY: u16 = 0x0d;
const SET_NAME: u16 = 0x0f;
const SET_NEWER_ENCRYPTION: u16 = 0x2d;
const SET_PAIRABLE: u16 = 0x09;
const SET_POWER: u16 = 0x05;
const SET_SIMPLE_PAIRING: u16 = 0x0b;

// Events
const CHIP_THERE: u16 = 0x04;
const CONNECTED: u16 = 0x0b;
const DISCONNECTED: u16 = 0x0c;
const DONE: u16 = 0x01;
const FAILED: u16 = 0x02;
const KEY_REFUSED: u16 = 0x11;
const MAY_PAIR: u16 = 0x0f;
const NEW_KEY: u16 = 0x09;
const SETTINGS: u16 = 0x06;

// Answers
const NOT_SUPPORTED: u8 = 0x0c;
const NO_CHIP: u8 = 0x11;
const NO_POWER: u8 = 0x0f;
const WRONG_KEY: u8 = 0x05;

// Of the settings
const POWERED: u8 = 1;

type Command = (u16, Vec<u8>);

pub struct Pairing {
    listens: bool,
    ready: bool,

    /// This dongle's own, and the only one here that isn't backwards
    pub address: [u8; ADDRESS],
    /// The paired one's key, which has to outlive a loss of power. Gone once it has forgotten this dongle, and then the
    /// next one may pair
    pub iphone: Option<[u8; KEY]>,

    asked: Option<u16>,
    waiting: VecDeque<Command>,
}

impl Pairing {
    pub fn new(iphone: Option<[u8; KEY]>) -> Self {
        Self {
            listens: true,
            ready: false,

            address: [0; ADDRESS],
            iphone,

            asked: None,
            waiting: [(READ_INFORMATION, Vec::new())].into(),
        }
    }

    /// The address to call, while there's an iPhone
    pub fn callable(&self) -> Option<[u8; ADDRESS]> {
        if !self.ready {
            return None;
        }

        self.iphone()
    }

    /// The paired iPhone's address
    pub fn iphone(&self) -> Option<[u8; ADDRESS]> {
        self.iphone.and_then(|key| key.first_chunk().copied())
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Whether Linux listens for calls, which takes the radio away from the Wi-Fi each time
    pub fn listen(&mut self, wanted: bool) {
        if self.listens == wanted {
            return;
        }

        self.listens = wanted;
        let calls = self.callers();
        if !wanted {
            // As long as one is allowed to call, Linux goes on
            self.waiting.push_back((REMOVE_DEVICE, vec![0; 7]));
        }
        self.waiting.extend(calls);
    }

    /// The next message to Linux. It takes one at a time
    pub fn next(&mut self) -> Option<Vec<u8>> {
        if self.asked.is_some() {
            return None;
        }

        let (command, data) = self.waiting.pop_front()?;
        // Always for the first chip, 0
        let message = [&command.to_le_bytes(), [0, 0].as_slice(), &(data.len() as u16).to_le_bytes(), &data].concat();
        self.asked = Some(command);

        Some(message)
    }

    /// Takes a message from Linux
    pub fn take(&mut self, message: &[u8]) {
        let event = u16::from_le_bytes([message[0], message[1]]);
        let data = &message[6..];
        match event {
            DONE | FAILED => self.take_answer(u16::from_le_bytes([data[0], data[1]]), data[2], &data[3..]),
            CHIP_THERE => self.start_over(),
            CONNECTED => {
                println!("{} is connected", self.who(data));
                if self.iphone.is_some() && !self.is_iphone(data) {
                    self.waiting.push_back((HANG_UP, data[..7].to_vec()));
                }
            }
            DISCONNECTED => println!("{} is disconnected, for reason {}", self.who(data), data[7]),
            KEY_REFUSED if self.is_iphone(data) => {
                println!("the iPhone's key failed, with {:#04x}", data[7]);
                if data[7] == WRONG_KEY {
                    self.iphone = None;
                    self.start_over();
                }
            }
            MAY_PAIR => {
                // Linux only asks about one that it still has a key for
                let answer = match self.iphone {
                    Some(_) => DONT_PAIR,
                    None => PAIR,
                };
                self.waiting.push_back((answer, data[..7].to_vec()));
            }
            NEW_KEY => self.take_key(data[0], *data[1..].first_chunk().unwrap()),
            // Linux switches a new chip off by itself, and that can come right behind our start
            SETTINGS if data[0] & POWERED == 0 => self.start_over(),
            _ => {}
        }
    }

    // Who may call
    fn callers(&self) -> Vec<Command> {
        let callable = (SET_CALLABLE, vec![self.listens.into()]);

        self.iphone.filter(|_| self.listens).map(|key| allow(&key)).into_iter().chain([callable]).collect()
    }

    // Whether new devices find the dongle. Linux refuses that while nobody may call, and then none finds it either
    fn findable(&self) -> Option<Command> {
        let wanted = u8::from(self.iphone.is_none());

        self.listens.then(|| (SET_FOUND, vec![wanted, 0, 0]))
    }

    // `data` begins with an address
    fn is_iphone(&self, data: &[u8]) -> bool {
        self.iphone().is_some_and(|iphone| data.starts_with(&iphone))
    }

    // What's sent before the power goes on goes to the chip at once then
    fn start(&mut self) {
        let mut name = [0; 260];
        name[..NAME.len()].copy_from_slice(NAME.as_bytes());
        let keys = [
            [0, u8::from(self.iphone.is_some()), 0].as_slice(), self.iphone.as_slice().as_flattened()].concat();

        self.waiting = [
            (SET_POWER, vec![0]),
            // What a program before this one left there, all of it. Linux doesn't take the iPhone twice
            (REMOVE_DEVICE, vec![0; 7]),
            (REMOVE_SERVICE, vec![0; 16]),
            (SET_SIMPLE_PAIRING, vec![1]),
            (SET_NEWER_ENCRYPTION, vec![1]),
            (SET_LOW_ENERGY, vec![0]),
            // No display and no buttons, so there's no number to compare
            (SET_ABILITIES, vec![3]),
            (SET_PAIRABLE, vec![u8::from(self.iphone.is_none())]),
            // A car's audio
            (SET_CLASS, vec![4, 0x20]),
            (SET_NAME, name.to_vec()),
            (ADD_SERVICE, service(services::OURS)),
            (ADD_SERVICE, service(CARPLAY)),
            // How long a call looks for the iPhone, in 0.625 ms: 5.12 s, since a shorter one can end before it has
            // tried half of the frequencies (Bluetooth Core 5.4, volume 2, part B, 8.3.2)
            (SET_DEFAULTS, vec![7, 0, 2, 0, 0x20]),
            (LOAD_KEYS, keys)].into();
        self.waiting.extend(self.callers());
        self.waiting.extend(self.findable());
        self.waiting.push_back((SET_POWER, vec![1]));
    }

    fn start_over(&mut self) {
        self.ready = false;
        self.waiting = [(READ_INFORMATION, Vec::new())].into();
    }

    fn take_answer(&mut self, command: u16, answer: u8, data: &[u8]) {
        if self.asked.take_if(|asked| *asked == command).is_none() {
            return;
        }

        match answer {
            0 if command == READ_INFORMATION => {
                self.address = *data.first_chunk().unwrap();
                // Linux has it backwards
                self.address.reverse();
                self.start();
            }
            // A start begins with it, where it goes off, and ends with it
            0 if command == SET_POWER && data[0] & POWERED != 0 => {
                println!("Bluetooth is ready, with settings {:#x}", u32::from_le_bytes(*data.first_chunk().unwrap()));
                self.ready = true;
            }
            0 => {}
            NOT_SUPPORTED if command == SET_NEWER_ENCRYPTION => println!("the chip lacks the newer encryption"),
            // Whoever it's about can be gone by now, or the power
            _ if [DONT_PAIR, HANG_UP, PAIR].contains(&command) => {
                println!("command {command:#04x} came too late, with {answer:#04x}");
            }
            // An event comes behind this: that there is one, or that it went off
            NO_CHIP | NO_POWER => self.waiting.clear(),
            _ => panic!("Bluetooth answered {answer:#04x} to command {command:#04x}"),
        }
    }

    fn take_key(&mut self, lasting: u8, key: [u8; KEY]) {
        let first = self.iphone.is_none();
        // Linux keeps pairings that weren't meant to last out of what it says is worth saving
        if lasting == 0 || !(first || self.is_iphone(&key)) {
            println!("a key came that isn't kept");
            return;
        }

        println!("paired");
        self.iphone = Some(key);
        if first {
            self.waiting.extend([(SET_PAIRABLE, vec![0]), allow(&key)]);
            self.waiting.extend(self.findable());
        }
    }

    fn who(&self, data: &[u8]) -> &str {
        if self.is_iphone(data) {
            return "the iPhone";
        }

        "another device"
    }
}

// Linux then takes its call even while one of ours to it fails
fn allow(key: &[u8; KEY]) -> Command {
    (ADD_DEVICE, [&key[..7], &[1]].concat())
}

// Backwards, and with the class's bit for audio
fn service(uuid: u128) -> Vec<u8> {
    [uuid.to_le_bytes().as_slice(), &[0x20]].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IPHONE: [u8; KEY] = [
        0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa, 0, 4, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 0];
    const OTHER: [u8; 7] = [6, 5, 4, 3, 2, 1, 0];

    // What Linux sends, for the first chip
    fn event(code: u16, data: &[u8]) -> Vec<u8> {
        [&code.to_le_bytes(), [0, 0].as_slice(), &(data.len() as u16).to_le_bytes(), data].concat()
    }

    // Answers all that Linux is asked, as a chip that's on, and gives it back
    fn run(pairing: &mut Pairing) -> Vec<Vec<u8>> {
        let mut asked = Vec::new();
        while let Some(message) = pairing.next() {
            assert_eq!(pairing.next(), None);
            pairing.take(&event(DONE, &[&message[..2], &[0, POWERED], &[0; 280]].concat()));
            asked.push(message);
        }

        asked
    }

    fn started(iphone: Option<[u8; KEY]>) -> Pairing {
        let mut pairing = Pairing::new(iphone);
        run(&mut pairing);

        pairing
    }

    #[test]
    fn goes_on_when_the_other_one_left_first() {
        let mut pairing = started(Some(IPHONE));
        pairing.take(&event(CONNECTED, &[OTHER.as_slice(), &[0; 6]].concat()));
        pairing.next();

        // "Disconnected"
        pairing.take(&event(DONE, &[[HANG_UP as u8, 0, 0x0e].as_slice(), &OTHER].concat()));

        assert!(pairing.callable().is_some());
    }

    #[test]
    fn hangs_up_on_others_once_paired() {
        let connected = event(CONNECTED, &[OTHER.as_slice(), &[0; 6]].concat());

        let mut open = started(None);
        open.take(&connected);
        assert_eq!(open.next(), None);

        let mut paired = started(Some(IPHONE));
        paired.take(&connected);
        assert_eq!(paired.next(), Some(event(HANG_UP, &OTHER)));
    }

    #[test]
    fn keeps_the_first_that_pairs_and_closes() {
        let mut pairing = started(None);
        assert_eq!(pairing.callable(), None);

        // The first isn't meant to last
        pairing.take(&event(NEW_KEY, &[[0].as_slice(), &OTHER, &[0; 18]].concat()));
        assert_eq!(pairing.callable(), None);

        pairing.take(&event(NEW_KEY, &[[1].as_slice(), &IPHONE].concat()));
        assert_eq!(pairing.callable(), Some([0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa]));
        assert_eq!(run(&mut pairing), [
            event(SET_PAIRABLE, &[0]), event(ADD_DEVICE, &[0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa, 0, 1]),
            event(SET_FOUND, &[0, 0, 0])]);

        pairing.take(&event(NEW_KEY, &[[1].as_slice(), &OTHER, &[0; 18]].concat()));
        assert_eq!(pairing.callable(), Some([0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa]));
    }

    #[test]
    fn nobody_can_call_after_a_restart_of_the_chip_either() {
        let mut pairing = started(Some(IPHONE));
        pairing.listen(false);
        run(&mut pairing);

        pairing.take(&event(CHIP_THERE, &[]));

        let asked = run(&mut pairing);
        assert!(asked.contains(&event(SET_CALLABLE, &[0])));
        for refused in [ADD_DEVICE, SET_FOUND] {
            assert!(!asked.iter().any(|message| message.starts_with(&refused.to_le_bytes())));
        }
    }

    #[test]
    fn nobody_can_call_while_it_doesnt_listen() {
        let mut pairing = started(Some(IPHONE));
        pairing.listen(true);
        assert_eq!(run(&mut pairing), Vec::<Vec<u8>>::new());

        pairing.listen(false);
        assert_eq!(run(&mut pairing), [event(REMOVE_DEVICE, &[0; 7]), event(SET_CALLABLE, &[0])]);

        pairing.listen(true);
        let [again, callable] = run(&mut pairing).try_into().unwrap();
        assert!(again.starts_with(&ADD_DEVICE.to_le_bytes()));
        assert_eq!(callable, event(SET_CALLABLE, &[1]));
    }

    #[test]
    fn opens_once_the_iphone_has_forgotten_it() {
        let mut pairing = started(Some(IPHONE));

        // Another failure doesn't say that, and nor does another device
        pairing.take(&event(KEY_REFUSED, &[&IPHONE[..7], &[3]].concat()));
        pairing.take(&event(KEY_REFUSED, &[OTHER.as_slice(), &[WRONG_KEY]].concat()));
        assert!(pairing.callable().is_some());

        pairing.take(&event(KEY_REFUSED, &[&IPHONE[..7], &[WRONG_KEY]].concat()));
        let asked = run(&mut pairing);
        for wanted in [event(LOAD_KEYS, &[0; 3]), event(SET_FOUND, &[1, 0, 0]), event(SET_PAIRABLE, &[1])] {
            assert!(asked.contains(&wanted), "{wanted:02x?}");
        }
        assert_eq!(pairing.callable(), None);

        pairing.take(&event(NEW_KEY, &[[1].as_slice(), &OTHER, &[0; 18]].concat()));
        assert_eq!(pairing.callable(), Some([6, 5, 4, 3, 2, 1]));
    }

    #[test]
    fn pairs_again_only_while_its_open() {
        let question = event(MAY_PAIR, &[IPHONE[..7].to_vec(), vec![1, 0, 0, 0, 0]].concat());

        for (iphone, answer) in [(None, PAIR), (Some(IPHONE), DONT_PAIR)] {
            let mut pairing = started(iphone);
            pairing.take(&question);

            assert_eq!(pairing.next(), Some(event(answer, &IPHONE[..7])));
        }
    }

    #[test]
    fn sets_all_before_the_power_goes_on() {
        // As the protocol's own layouts have them, for no iPhone and for one
        let open = run(&mut Pairing::new(None));
        let paired = run(&mut Pairing::new(Some(IPHONE)));

        assert_eq!(open[0], [4, 0, 0, 0, 0, 0]);
        assert_eq!(open[1], [5, 0, 0, 0, 1, 0, 0]);
        assert_eq!(open[2], event(REMOVE_DEVICE, &[0; 7]));
        assert_eq!(open[3], event(REMOVE_SERVICE, &[0; 16]));
        for wanted in [
            b"\x18\0\0\0\x01\0\x03".as_slice(), b"\x09\0\0\0\x01\0\x01", b"\x0e\0\0\0\x02\0\x04\x20",
            b"\x10\0\0\0\x11\0\xff\xca\xca\xde\xaf\xde\xca\xde\xde\xfa\xca\xde\0\0\0\0\x20",
            b"\x10\0\0\0\x11\0\xd3\x1f\xbf\x50\x5d\x57\x27\x97\xa2\x40\x41\xcd\x48\x43\x88\xec\x20",
            b"\x12\0\0\0\x03\0\0\0\0"] {
            assert!(open.iter().any(|message| message == wanted), "{wanted:02x?}");
        }
        assert_eq!(open[open.len() - 2..], [vec![6, 0, 0, 0, 3, 0, 1, 0, 0], vec![5, 0, 0, 0, 1, 0, 1]]);

        assert!(paired.contains(&event(LOAD_KEYS, &[[0, 1, 0].as_slice(), &IPHONE].concat())));
        assert!(paired.contains(&event(SET_PAIRABLE, &[0])));
        assert_eq!(paired[paired.len() - 2..], [vec![6, 0, 0, 0, 3, 0, 0, 0, 0], vec![5, 0, 0, 0, 1, 0, 1]]);
    }

    #[test]
    fn starts_over_when_the_power_goes() {
        let mut pairing = started(Some(IPHONE));
        pairing.take(&event(SETTINGS, &[POWERED, 0, 0, 0]));
        assert_eq!(pairing.next(), None);

        pairing.take(&event(SETTINGS, &[0; 4]));

        assert_eq!(pairing.callable(), None);
        run(&mut pairing);
        assert!(pairing.callable().is_some());
    }

    #[test]
    #[should_panic = "Bluetooth answered 0x0c to command 0x04"]
    fn stops_when_linux_refuses() {
        let mut pairing = Pairing::new(None);
        pairing.next();

        pairing.take(&event(FAILED, &[4, 0, NOT_SUPPORTED]));
    }

    #[test]
    fn turns_its_address_around() {
        // Of what `run` answers, the first six bytes are the address, as Linux has it
        assert_eq!(started(None).address, [0, 0, 0, 0, 0, POWERED]);
    }

    #[test]
    fn waits_for_the_chip() {
        let mut pairing = Pairing::new(None);
        let message = pairing.next();
        pairing.take(&event(FAILED, &[4, 0, NO_CHIP]));
        assert_eq!(pairing.next(), None);

        pairing.take(&event(CHIP_THERE, &[]));
        assert_eq!(pairing.next(), message);
    }
}
