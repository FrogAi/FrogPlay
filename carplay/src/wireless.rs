//! The CarPlay session, which the iPhone opens once it's on the hotspot: signs it in, tells it about the car, and opens
//! the streams that it asks for. Any device there can call, but only the iPhone gets past the sign-in.

use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::time::{Duration, Instant};
use std::{io, mem};

use crate::car;
use crate::iap2::Message;
use crate::line::{self, Line};
use crate::linux::Waits;
use crate::modes;
use crate::names::PORT;
use crate::plist;
use crate::requests::{self, PLIST, Request};
use crate::secrecy::{KEY, Pieces};
use crate::sign_in::{self, SignIn, Steps};
use crate::sound::Format;
use crate::streams::Streams;
use crate::wired::Said;

// How many devices can be at the sign-in (chosen)
const CALLERS: usize = 8;
// How long the iPhone gets to sign in. One that still had to join the hotspot took 6.5 s to come (DiPlay's pull request
// 1250), so it's a bit longer than that (chosen)
const LIMIT: Duration = Duration::from_secs(10);

const OK: &str = "200 OK";
const WRONG: &str = "400 Bad Request";

pub struct Session {
    // Whether the iPhone wants Bluetooth
    needs_bluetooth: bool,

    callers: Vec<Connection>,
    pub calls: TcpListener,
    certificate: Vec<u8>,
    // Until when the iPhone has to sign in, once it was told to come
    expected: Option<Instant>,
    iphone: Option<Connection>,
    // Of the accessory protocol
    messages: Vec<Message>,
    said: Vec<Said>,
    sign_in: SignIn,
    streams: Option<Streams>,
}

struct Connection {
    from: IpAddr,
    line: Line,
    // Of the latest request
    number: Option<u32>,
    // Of the finished sign-in. All other keys come from it
    secret: Option<[u8; KEY]>,
    steps: Steps,
}

impl Session {
    /// `certificate` is the one of Apple's chip
    pub fn new(sign_in: SignIn, certificate: Vec<u8>) -> Self {
        Self {
            needs_bluetooth: true,

            callers: vec![],
            calls: line::listener((Ipv4Addr::UNSPECIFIED, PORT)).unwrap(),
            certificate,
            expected: None,
            iphone: None,
            messages: vec![],
            said: vec![],
            sign_in,
            streams: None,
        }
    }

    /// Whoever is here has to come again, and nothing is left of what the iPhone said
    pub fn end(&mut self) {
        self.callers.clear();
        self.expected = None;
        self.iphone = None;
        self.close();
        self.said.clear();
    }

    /// A button of the car's ends the song that plays
    pub fn end_song(&mut self) {
        if let Some(streams) = &mut self.streams {
            streams.end_song();
        }
    }

    /// The iPhone has all that it needs to come
    pub fn expect(&mut self) {
        self.expected = Some(Instant::now() + LIMIT);
    }

    /// The iPhone's address on the hotspot, while it's there
    pub fn address(&self) -> Option<IpAddr> {
        Some(self.iphone.as_ref()?.from)
    }

    /// The iPhone's messages of the accessory protocol that are for the car
    pub fn for_car(&mut self) -> Vec<Message> {
        self.messages.extract_if(.., |message| car::FOR_CAR.contains(&message.id)).collect()
    }

    pub fn is_idle(&self) -> bool {
        self.expected.is_none() && self.iphone.is_none()
    }

    /// Whether the next `count` samples of all channels for the car's stream of a `kind` are late
    pub fn is_late(&mut self, kind: i64, count: usize) -> bool {
        self.streams.as_mut().is_some_and(|streams| streams.is_late(kind, count))
    }

    /// Whether the iPhone is there and takes the car's messages of the accessory protocol
    pub fn is_signed_in(&self) -> bool {
        self.streams.as_ref().is_some_and(Streams::is_signed_in)
    }

    /// The device at an `address` has left the hotspot. Says whether that was the iPhone, and then Bluetooth has to
    /// start over
    pub fn leave(&mut self, address: Ipv4Addr) -> bool {
        let is_iphone = self.iphone.take_if(|iphone| iphone.from == address).is_some();
        if is_iphone {
            println!("CarPlay ended: the iPhone left the Wi-Fi");
            self.close();
        }

        is_iphone
    }

    /// Something on the iPhone's screen was pressed, which may pause the song that plays
    pub fn may_end_song(&mut self) {
        if let Some(streams) = &mut self.streams {
            streams.may_end_song();
        }
    }

    /// The iPhone's messages of the accessory protocol
    pub fn messages(&mut self) -> Vec<Message> {
        mem::take(&mut self.messages)
    }

    /// The iPhone's name, as its owner has it
    pub fn name(&self) -> String {
        self.streams.as_ref().map(|streams| streams.name.clone()).unwrap_or_default()
    }

    /// Whether the iPhone wants Bluetooth, which it does until it says that it goes on without
    pub fn needs_bluetooth(&self) -> bool {
        self.needs_bluetooth
    }

    /// What the iPhone gave when it paired for CarPlay
    pub fn paired(&self) -> Option<Vec<u8>> {
        self.sign_in.paired()
    }

    /// The next packet of the iPhone's screen. While one waits here, the iPhone has to
    pub fn picture(&mut self) -> Option<Vec<u8>> {
        self.streams.as_mut()?.picture()
    }

    /// What the iPhone has for the car, in its order
    pub fn said(&mut self) -> Vec<Said> {
        mem::take(&mut self.said)
    }

    /// Gives the iPhone a message of the accessory protocol
    pub fn send(&mut self, message: &[u8]) {
        if let Some(streams) = &mut self.streams {
            streams.send(message);
        }
    }

    /// The next `count` samples of each channel for the car's stream of a `kind`, once something plays there
    pub fn sound(&mut self, kind: i64, count: usize, format: Format, due: Instant) -> Option<Vec<i16>> {
        self.streams.as_mut()?.sound(kind, count, format, due)
    }

    /// Gives the iPhone the `samples` that the car's microphone heard next, with `rate` of them a second, if it listens
    pub fn speak(&mut self, samples: &[i16], rate: usize) {
        if let Some(streams) = &mut self.streams {
            streams.speak(samples, rate);
        }
    }

    /// Gives the iPhone a command, which is a property list, and says whether it's there to hear it. `is_waited` is
    /// whether the car waits for the answer
    pub fn tell(&mut self, command: &[u8], is_waited: bool) -> bool {
        self.streams.as_mut().is_some_and(|streams| streams.tell(command, is_waited))
    }

    /// What `work` has something to do for
    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.calls);
        if let Some(limit) = self.expected {
            waits.until(limit);
        }
        for connection in self.callers.iter().chain(&self.iphone) {
            connection.line.wait(waits);
        }
        if let Some(streams) = &self.streams {
            streams.wait(waits);
        }
    }

    /// Does all that can be done without waiting, and says whether Bluetooth has to start over: the iPhone hung up
    /// here, or never signed in. `sign` has Apple's chip sign a hash of what it's given, and `describe` gives what the
    /// iPhone is told about the car, once that's known
    pub fn work(
        &mut self, sign: impl FnMut(&[u8]) -> Vec<u8>, describe: impl Fn() -> Option<Vec<u8>>) -> bool {
        while let Some((stream, from)) = line::called(&self.calls) {
            println!("a device opened CarPlay");
            if self.callers.len() == CALLERS {
                self.callers.remove(0);
            }
            // Only while the iPhone is expected, which Bluetooth has just told to come, may one pair
            let steps = Steps::new(self.expected.is_some());
            self.callers.push(Connection { from, line: Line::new(stream, None), number: None, secret: None, steps });
        }

        for mut caller in mem::take(&mut self.callers) {
            match caller.sign_in(&mut self.sign_in) {
                // Its newest connection is the one that counts
                Ok(()) if caller.secret.is_some() => {
                    self.expected = None;
                    self.iphone = Some(caller);
                    self.close();
                }
                Ok(()) => self.callers.push(caller),
                Err(error) => println!("a device left without signing in: {error}"),
            }
        }

        if self.expected.is_some_and(|limit| limit <= Instant::now()) {
            println!("the iPhone didn't sign in for CarPlay in time");
            self.expected = None;
            return true;
        }

        let Some(mut iphone) = self.iphone.take() else {
            return false;
        };
        match self.serve(&mut iphone, sign, describe) {
            Ok(()) => {
                self.iphone = Some(iphone);
                false
            }
            Err(error) => {
                println!("CarPlay ended: {error}");
                self.close();
                true
            }
        }
    }

    // The answer to the signed-in iPhone, with what kind of thing it is. None is for what it shouldn't ask
    fn answer(
        &mut self, asked: &Request, from: IpAddr, secret: [u8; KEY], sign: impl FnMut(&[u8]) -> Vec<u8>,
        describe: impl Fn() -> Option<Vec<u8>>) -> Option<(&'static str, Vec<u8>)> {
        let mut body = Vec::new();
        match (asked.method.as_str(), asked.path.as_str()) {
            (_, "/auth-setup") => {
                return Some(("application/octet-stream", sign_in::proof(&asked.body, &self.certificate, sign)?));
            }
            (_, "/command") => self.hear(&asked.body)?,
            // It asks this every two seconds, and only wants an answer
            (_, "/feedback") => {}
            ("FLUSH", _) => {
                println!("the iPhone wants none of its sound any more");
                self.streams.as_mut()?.flush();
            }
            // One that came without having been told to has to go and wait for that
            (_, "/info") => body = describe()?,
            ("SETUP", _) => {
                let said = plist::read(&asked.body)?;
                let answer = match said.get("streams") {
                    Some(wanted) => self.streams.as_mut()?.add(wanted.list(), &mut self.said),
                    None => {
                        let (streams, answer) = Streams::new(&said, from, secret)?;
                        self.streams = Some(streams);
                        answer
                    }
                };
                body = plist::write(&answer);
            }
            ("TEARDOWN", _) => match plist::read(&asked.body).as_ref().and_then(|said| said.get("streams")) {
                Some(unwanted) => self.streams.as_mut()?.remove(unwanted.list(), &mut self.said),
                None => self.close(),
            },
            (method, path) => println!("the iPhone asks {method} {path}"),
        }

        Some((PLIST, body))
    }

    // All that's open for the iPhone, but for the connection where it asks
    fn close(&mut self) {
        self.needs_bluetooth = true;
        if self.streams.take().is_some() {
            self.said.push(Said::Gone);
        }
    }

    // The log gets none of the addresses in it
    fn hear(&mut self, body: &[u8]) -> Option<()> {
        let command = plist::read(body)?;
        let kind = command.get("type")?.text()?;
        if let Some([screen, sound]) = modes::has(&command) {
            println!("the iPhone says that it has the screen for good: {screen}, and the sound: {sound}");
        // It says so at each step of a finger on the touchpad
        } else if kind != "performHapticFeedback" {
            println!("the iPhone says {kind}");
        }

        // This one is about our Bluetooth, and all others are for the car
        if kind == "disableBluetooth" {
            self.needs_bluetooth = false;
        } else {
            self.said.push(Said::Command(body.into()));
        }

        Some(())
    }

    // Does what the signed-in iPhone wants
    fn serve(
        &mut self, iphone: &mut Connection, mut sign: impl FnMut(&[u8]) -> Vec<u8>,
        describe: impl Fn() -> Option<Vec<u8>>) -> io::Result<()> {
        loop {
            while let Some(asked) = requests::take(&mut iphone.line.received)? {
                let number = asked.number.parse().ok();
                if let Some(latest) = iphone.number && number != latest.checked_add(1) {
                    println!("the iPhone's request {} came after {latest}", asked.number);
                }
                iphone.number = number;

                let answer = self.answer(&asked, iphone.from, iphone.secret.unwrap(), &mut sign, &describe);
                let (status, (kind, body)) = match answer {
                    Some(answer) => (OK, answer),
                    None => (WRONG, (PLIST, vec![])),
                };
                iphone.line.send(&requests::answer(status, &asked.number, kind, &body));

                if asked.method == "TEARDOWN" && self.streams.is_none() {
                    iphone.line.write()?;
                    return Err(io::Error::other("the iPhone wanted that"));
                }
            }
            if !iphone.line.read()? {
                break;
            }
        }
        iphone.line.write()?;
        if let Some(streams) = &mut self.streams {
            self.messages.extend(streams.work(&mut self.said)?);
        }

        Ok(())
    }
}

impl Connection {
    // Goes on with it until the secret is there
    fn sign_in(&mut self, sign_in: &mut SignIn) -> io::Result<()> {
        while self.secret.is_none() && self.line.read()? {
            while self.secret.is_none() && let Some(asked) = requests::take(&mut self.line.received)? {
                let mut status = OK;
                let mut body = Vec::new();
                match asked.path.as_str() {
                    "/pair-setup" => body = sign_in.pair(&mut self.steps, &asked.body),
                    "/pair-verify" => (body, self.secret) = sign_in.check(&mut self.steps, &asked.body),
                    _ => status = "470 Connection Authorization Required",
                }
                self.line.send(&requests::answer(status, &asked.number, "application/pairing+tlv8", &body));
            }
        }
        // The last answer still goes out as it is, and what came behind the iPhone's last message is encrypted already
        if let Some(secret) = &self.secret {
            println!("the iPhone is signed in for CarPlay");
            self.line.encrypt(Pieces::asked(secret))?;
        }

        self.line.write()
    }
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;
    use std::io::{Read, Write};
    use std::net::{TcpStream, UdpSocket};
    use std::{iter, thread};

    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    use super::*;
    use crate::accessory::{self, tests::part};
    use crate::iap2::tests::iphone_inside;
    use crate::plist::{Value, map};
    use crate::sign_in::Iphone;
    use crate::sign_in::tests::{THEIR_ID, check, dongle};
    use crate::speaker::Wish;

    /// The iPhone's
    pub fn key() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[2; KEY]).unwrap()
    }

    pub fn session() -> Session {
        let iphone = Iphone::new(&[key().public_key().as_ref(), THEIR_ID].concat());

        Session {
            needs_bluetooth: true, callers: vec![], calls: line::listener((Ipv4Addr::LOCALHOST, 0)).unwrap(),
            certificate: vec![9; 607], expected: None, iphone: None, messages: vec![], said: vec![],
            sign_in: dongle(iphone), streams: None }
    }

    fn ask(session: &mut Session, device: &mut TcpStream, data: &[u8]) -> Vec<u8> {
        device.write_all(data).unwrap();
        assert!(!work(session));

        let mut answer = vec![0; 4096];
        let size = device.read(&mut answer).unwrap();
        answer.truncate(size);
        answer
    }

    fn body(answer: &[u8]) -> &[u8] {
        &answer[answer.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4..]
    }

    fn call(port: u16) -> TcpStream {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        // Several small ones in a row don't wait for each other
        stream.set_nodelay(true).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();

        stream
    }

    fn come(session: &mut Session) -> TcpStream {
        let stream = call(session.calls.local_addr().unwrap().port());
        assert!(!work(session));

        stream
    }

    fn is_closed(device: &mut TcpStream) -> bool {
        // The news takes a moment on a busy PC, at times more than a tenth of a second (chosen)
        device.set_read_timeout(Some(Duration::from_secs(1))).unwrap();

        matches!(device.read(&mut [0]), Ok(0))
    }

    fn port(value: &Value, name: &str) -> u16 {
        value.get(name).unwrap().number().unwrap() as u16
    }

    fn request(path: &str, body: &[u8]) -> Vec<u8> {
        requests::ask("POST", path, 1, body)
    }

    fn sign_in(session: &mut Session, device: &mut TcpStream) -> [u8; KEY] {
        let (secret, _) = check(&key(), |message| {
            body(&ask(session, device, &request("/pair-verify", message))).to_vec()
        });
        assert!(session.iphone.is_some());

        secret
    }

    fn work(session: &mut Session) -> bool {
        thread::sleep(Duration::from_millis(5));

        session.work(|_| vec![8; 64], || Some(b"the car".into()))
    }

    #[test]
    fn a_ninth_device_takes_the_place_of_the_first() {
        let mut session = session();
        let mut devices: Vec<_> = (0..=CALLERS).map(|_| come(&mut session)).collect();

        let closed: Vec<_> = devices.iter_mut().map(is_closed).collect();
        assert_eq!(closed, [vec![true], vec![false; CALLERS]].concat());
    }

    #[test]
    fn a_whole_session() {
        let mut session = session();
        let mut iphone = come(&mut session);
        let secret = sign_in(&mut session, &mut iphone);
        let mut pieces = Pieces::asked(&secret).turned();
        let mut say = |session: &mut Session, method: &str, path: &str, said: &Value| {
            let sealed = pieces.seal(&requests::ask(method, path, 7, &plist::write(said)));
            let answer = pieces.open(&mut ask(session, &mut iphone, &sealed)).unwrap();
            assert!(answer.starts_with(b"RTSP/1.0 200 OK\r\nCSeq: 7\r\n"), "{}", String::from_utf8_lossy(&answer));
            body(&answer).to_vec()
        };

        let clock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let asked = map([
            ("features", vec!["iAPChannel".into(), "viewAreas".into()].into()),
            ("timingPort", i64::from(clock.local_addr().unwrap().port()).into()),
        ]);
        let opened = plist::read(&say(&mut session, "SETUP", "/1", &asked)).unwrap();
        assert_eq!(opened.get("enabledFeatures").unwrap().list(), ["iAPChannel".into()]);
        let events = RefCell::new(call(port(&opened, "eventPort")));
        let told = RefCell::new(Pieces::events(&secret).turned());
        let hear = || {
            let mut data = vec![0; 4096];
            let size = events.borrow_mut().read(&mut data).unwrap();
            data.truncate(size);
            let mut commands = told.borrow_mut().open(&mut data).unwrap();
            let commands = iter::from_fn(|| requests::take(&mut commands).unwrap());
            // Each has its own name for an answer
            commands.map(|command| {
                let command = plist::read(&command.body).unwrap();
                let name = command.get("type").unwrap().text().unwrap().as_bytes();
                let answer = told.borrow_mut().seal(&requests::answer("200 OK", "0", PLIST, name));
                events.borrow_mut().write_all(&answer).unwrap();
                command
            }).collect::<Vec<_>>()
        };
        assert_eq!(say(&mut session, "GET", "/info", &Value::Nothing), b"the car");
        assert!(say(&mut session, "RECORD", "/1", &Value::Nothing).is_empty());
        assert!(say(&mut session, "POST", "/feedback", &Value::Nothing).is_empty());

        // The accessory protocol
        let asked = map([("clientTypeUUID", accessory::KIND.into()), ("seed", (-5).into()), ("type", 130.into())]);
        let opened = plist::read(&say(&mut session, "SETUP", "/1", &map([("streams", vec![asked].into())]))).unwrap();
        let mut inside = call(port(&opened.get("streams").unwrap().list()[0], "dataPort"));
        let mut theirs = Pieces::stream(&secret, -5).turned();
        for (says, answer) in iphone_inside() {
            inside.write_all(&theirs.seal(&part(b"comm", &says))).unwrap();
            assert!(!work(&mut session));
            for message in session.messages() {
                assert_eq!(message.id, 0x4e0d);
                session.send(b"answer");
            }
            assert!(!work(&mut session));
            let packets: Vec<_> = hear().iter().map(|command| {
                assert_eq!(command.get("type"), Some(&"iAPSendMessage".into()));
                command.get("params").unwrap().get("data").cloned().unwrap()
            }).collect();
            assert_eq!(packets, answer.into_iter().map(Value::Data).collect::<Vec<_>>());
        }

        // The screen, with a sound beside it
        let streams = |kinds: [i64; 2]| {
            let streams = kinds.map(|kind| map([
                ("audioFormat", 0x4000_0000.into()),
                ("audioType", "alert".into()),
                ("streamConnectionID", (-3).into()),
                ("type", kind.into()),
            ]));
            map([("streams", streams.to_vec().into())])
        };
        let opened = plist::read(&say(&mut session, "SETUP", "/1", &streams([110, 100]))).unwrap();
        let [screen, sound] = opened.get("streams").unwrap().list() else {
            panic!("{opened:?}");
        };
        assert_eq!((sound.get("type"), sound.get("streamConnectionID")), (Some(&100.into()), Some(&(-3).into())));
        assert_ne!(port(sound, "controlPort"), port(sound, "dataPort"));
        let settings = [[4, 0, 0, 0, 1].as_slice(), &[0; 123], b"avcC"].concat();
        let mut pictures = call(port(screen, "dataPort"));
        pictures.write_all(&settings).unwrap();
        assert!(!work(&mut session));

        let wish = Wish { with_microphone: false, rate: 48_000, purpose: "alert".into() };
        assert_eq!(session.said(), [Said::Screen(true), Said::Sound(100, Some(wish))]);
        assert_eq!(session.picture().unwrap(), settings);

        // The car says two things, and waits for the answer to the second
        let command = |kind: &str| map([("type", kind.into())]);
        let [first, second] = ["requestUI", "changeModes"].map(command);
        assert!(session.tell(&plist::write(&first), false) && session.tell(&plist::write(&second), true));
        assert!(!work(&mut session));
        assert_eq!(hear(), [first, second]);
        let modes = command("modesChanged");
        say(&mut session, "POST", "/command", &modes);
        say(&mut session, "TEARDOWN", "/1", &streams([110, 100]));

        // All in the iPhone's order
        assert_eq!(session.said(), [
            Said::Command(plist::write(&modes)), Said::Answer(b"changeModes".into()), Said::Screen(false),
            Said::Sound(100, None)]);
        assert_eq!(session.picture(), None);
        assert!(!session.is_idle());

        // Nobody's there anymore
        session.end();
        assert!(session.is_idle() && session.said().is_empty() && !session.tell(b"", true));
    }

    #[test]
    fn an_iphone_that_never_signs_in_is_given_up() {
        let mut session = session();
        let _device = come(&mut session);
        session.expected = Some(Instant::now() + Duration::from_millis(100));
        assert!(!session.is_idle());

        thread::sleep(Duration::from_millis(100));
        assert!(work(&mut session));
        assert!(session.is_idle());
        assert!(!work(&mut session));
    }

    #[test]
    fn only_the_iphone_gets_past_the_sign_in() {
        let mut session = session();
        let mut iphone = come(&mut session);
        let proof = request("/auth-setup", &[[1].as_slice(), &[7; KEY]].concat());
        assert!(ask(&mut session, &mut iphone, &proof).starts_with(b"RTSP/1.0 470 "));

        let mut pieces = Pieces::asked(&sign_in(&mut session, &mut iphone)).turned();
        let mut answer = ask(&mut session, &mut iphone, &pieces.seal(&proof));
        assert_eq!(body(&pieces.open(&mut answer).unwrap()).len(), 711);
    }

    #[test]
    fn only_the_iphone_takes_the_iphones_place() {
        let mut session = session();
        session.expect();
        let mut first = come(&mut session);
        sign_in(&mut session, &mut first);
        assert_eq!(session.expected, None);

        // Someone comes and goes
        drop(come(&mut session));
        assert!(!work(&mut session));
        assert!(!is_closed(&mut first));

        let mut second = come(&mut session);
        sign_in(&mut session, &mut second);
        assert!(is_closed(&mut first));

        drop(second);
        assert!(work(&mut session));
        assert!(session.is_idle());
    }

    #[test]
    fn pairing_is_only_open_while_the_iphone_is_expected() {
        let mut session = session();
        let mut early = come(&mut session);
        session.expect();
        let mut late = come(&mut session);

        // The first message of a pairing, with its method and step. An error has three bytes behind the step
        let asked = request("/pair-setup", &[0, 1, 0, 6, 1, 1]);
        assert_eq!(body(&ask(&mut session, &mut early, &asked)), [6, 1, 2, 7, 1, 6]);
        assert_eq!(body(&ask(&mut session, &mut late, &asked)).len(), 409);
    }

    #[test]
    fn the_iphone_leaves_the_wifi() {
        let mut session = session();
        let mut iphone = come(&mut session);
        sign_in(&mut session, &mut iphone);

        assert!(!session.leave(Ipv4Addr::new(192, 168, 47, 3)));
        assert!(!session.is_idle());

        assert!(session.leave(Ipv4Addr::LOCALHOST));
        assert!(session.is_idle() && is_closed(&mut iphone));
        assert!(!session.leave(Ipv4Addr::LOCALHOST));
    }

    #[test]
    fn the_iphone_says_when_bluetooth_ends_and_when_it_all_does() {
        let mut session = session();
        let mut iphone = come(&mut session);
        let mut pieces = Pieces::asked(&sign_in(&mut session, &mut iphone)).turned();

        let without = plist::write(&map([("type", "disableBluetooth".into())]));
        assert!(session.needs_bluetooth());
        iphone.write_all(&pieces.seal(&request("/command", &without))).unwrap();
        assert!(!work(&mut session));
        assert!(!session.is_idle() && !session.needs_bluetooth());

        iphone.write_all(&pieces.seal(&requests::ask("TEARDOWN", "/1", 2, &[]))).unwrap();
        assert!(work(&mut session));
        assert!(session.is_idle() && session.needs_bluetooth());
        // The answer still went out
        let mut answers = Vec::new();
        iphone.read_to_end(&mut answers).unwrap();
        let answers = pieces.open(&mut answers).unwrap();
        assert!(answers.ends_with(b"RTSP/1.0 200 OK\r\nCSeq: 2\r\n\r\n"), "{}", String::from_utf8_lossy(&answers));
    }
}
