//! The CarPlay connection itself, which the iPhone opens once it's on the hotspot. So far it signs the iPhone in and
//! shows what it asks for then. Any device there can open one, but only the iPhone gets past the sign-in.

use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::mem;
use std::net::{Ipv4Addr, TcpListener};
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use crate::linux::{self, Waits};
use crate::names::PORT;
use crate::requests::{self, Request};
use crate::secrecy::Pieces;
use crate::sign_in::{self, SignIn, Steps};

// How many devices can be at the sign-in (chosen)
const CALLERS: usize = 8;
// How long the iPhone gets to sign in, and then to answer when Linux asks whether it's still there. One that still had
// to join the hotspot took 6.5 s to come (DiPlay's pull request 1250), so it's a bit longer than that (chosen)
const LIMIT: Duration = Duration::from_secs(10);

pub struct Session {
    callers: Vec<Connection>,
    calls: TcpListener,
    // Until when the iPhone has to sign in, once it was told to come
    expected: Option<Instant>,
    iphone: Option<Connection>,
    sign_in: SignIn,
}

struct Connection {
    file: File,
    pieces: Option<Pieces>,
    steps: Steps,

    // What the iPhone asks, and before that how it came, once it's encrypted
    asked: Vec<u8>,
    incoming: Vec<u8>,
    outgoing: Vec<u8>,
}

impl Session {
    pub fn new(sign_in: SignIn) -> Self {
        let calls = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT)).unwrap();
        calls.set_nonblocking(true).unwrap();

        Self { callers: vec![], calls, expected: None, iphone: None, sign_in }
    }

    /// The iPhone has all that it needs to come
    pub fn expect(&mut self) {
        self.expected = Some(Instant::now() + LIMIT);
    }

    pub fn is_idle(&self) -> bool {
        self.expected.is_none() && self.iphone.is_none()
    }

    /// What `work` has something to do for
    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.calls);
        if let Some(limit) = self.expected {
            waits.until(limit);
        }
        for connection in self.callers.iter().chain(&self.iphone) {
            waits.readable(&connection.file);
            if !connection.outgoing.is_empty() {
                waits.writable(&connection.file);
            }
        }
    }

    /// Does all that can be done without waiting, and says whether this was the end: the iPhone hung up, or never
    /// signed in. `sign` has Apple's chip sign a hash of what it's given
    pub fn work(&mut self, certificate: &[u8], mut sign: impl FnMut(&[u8]) -> Vec<u8>) -> bool {
        while let Ok((stream, _)) = self.calls.accept() {
            println!("a device opened CarPlay");
            stream.set_nodelay(true).unwrap();
            stream.set_nonblocking(true).unwrap();
            linux::end_without_answers(&stream, LIMIT);

            if self.callers.len() == CALLERS {
                self.callers.remove(0);
            }
            // Only while the iPhone is expected, which Bluetooth has just told to come, may one pair
            let steps = Steps::new(self.expected.is_some());
            self.callers.push(Connection {
                file: OwnedFd::from(stream).into(), pieces: None, steps, asked: vec![], incoming: vec![],
                outgoing: vec![] });
        }

        for mut caller in mem::take(&mut self.callers) {
            match caller.work(&mut self.sign_in, certificate, &mut sign) {
                // Its newest connection is the one that counts
                Ok(()) if caller.pieces.is_some() => {
                    self.expected = None;
                    self.iphone = Some(caller);
                }
                Ok(()) => self.callers.push(caller),
                Err(error) => println!("a device left without signing in: {error}"),
            }
        }

        let mut over = false;
        if self.expected.is_some_and(|limit| limit <= Instant::now()) {
            println!("the iPhone didn't sign in for CarPlay in time");
            self.expected = None;
            over = true;
        }
        if let Some(iphone) = &mut self.iphone
            && let Err(error) = iphone.work(&mut self.sign_in, certificate, &mut sign) {
            println!("CarPlay ended: {error}");
            self.iphone = None;
            over = true;
        }

        over
    }
}

impl Connection {
    fn answer(
        &mut self, request: &Request, sign_in: &mut SignIn, certificate: &[u8],
        sign: impl FnMut(&[u8]) -> Vec<u8>) {
        let mut pieces = None;
        let mut status = "200 OK";
        let mut kind = "application/pairing+tlv8";
        let mut body = Vec::new();
        match (request.path.as_str(), &self.pieces) {
            ("/pair-setup", None) => body = sign_in.pair(&mut self.steps, &request.body),
            ("/pair-verify", None) => {
                let (answer, secret) = sign_in.check(&mut self.steps, &request.body);
                body = answer;
                pieces = secret.map(|secret| Pieces::asked(&secret));
            }
            (_, None) => status = "470 Connection Authorization Required",
            ("/auth-setup", Some(_)) => {
                kind = "application/octet-stream";
                match sign_in::proof(&request.body, certificate, sign) {
                    Some(proof) => body = proof,
                    None => status = "400 Bad Request",
                }
            }
            (path, Some(_)) => println!("the iPhone asks {} {path}", request.method),
        }

        let mut answer = requests::answer(status, &request.number, kind, &body);
        if let Some(pieces) = &mut self.pieces {
            answer = pieces.seal(&answer);
        }
        self.outgoing.extend(answer);

        // The last answer of the short check still goes out as it is
        if pieces.is_some() {
            println!("the iPhone is signed in for CarPlay");
            self.pieces = pieces;
            // What came behind it is encrypted already
            self.incoming = mem::take(&mut self.asked);
        }
    }

    // The next request, once it's whole
    fn next(&mut self) -> io::Result<Option<Request>> {
        match &mut self.pieces {
            Some(pieces) => self.asked.extend(pieces.open(&mut self.incoming)?),
            None => self.asked.append(&mut self.incoming),
        }

        requests::take(&mut self.asked)
    }

    fn work(
        &mut self, sign_in: &mut SignIn, certificate: &[u8], mut sign: impl FnMut(&[u8]) -> Vec<u8>) -> io::Result<()> {
        while let Some(data) = linux::read(&mut self.file)? {
            self.incoming.extend(data);
            while let Some(request) = self.next()? {
                self.answer(&request, sign_in, certificate, &mut sign);
            }
        }

        while !self.outgoing.is_empty() {
            match self.file.write(&self.outgoing) {
                Ok(size) => drop(self.outgoing.drain(..size)),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::TcpStream;
    use std::thread;

    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    use super::*;
    use crate::secrecy::KEY;
    use crate::sign_in::Iphone;
    use crate::sign_in::tests::{THEIR_ID, check, dongle};

    fn key() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[2; KEY]).unwrap()
    }

    fn session() -> Session {
        let calls = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        calls.set_nonblocking(true).unwrap();
        let sign_in = dongle(Iphone::new(&[key().public_key().as_ref(), THEIR_ID].concat()));

        Session { callers: vec![], calls, expected: None, iphone: None, sign_in }
    }

    fn work(session: &mut Session) -> bool {
        thread::sleep(Duration::from_millis(5));

        session.work(&[9; 607], |_| vec![8; 64])
    }

    fn come(session: &mut Session) -> TcpStream {
        let stream = TcpStream::connect(session.calls.local_addr().unwrap()).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert!(!work(session));

        stream
    }

    fn request(path: &str, body: &[u8]) -> Vec<u8> {
        let head = format!("POST {path} RTSP/1.0\r\nCSeq: 1\r\nContent-Length: {}\r\n\r\n", body.len());

        [head.as_bytes(), body].concat()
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

    fn sign_in(session: &mut Session, device: &mut TcpStream) -> Pieces {
        let (secret, _) = check(&key(), |message| {
            body(&ask(session, device, &request("/pair-verify", message))).to_vec()
        });
        assert!(session.iphone.is_some());

        Pieces::asking(&secret)
    }

    fn is_closed(device: &mut TcpStream) -> bool {
        device.set_nonblocking(true).unwrap();

        matches!(device.read(&mut [0]), Ok(0))
    }

    #[test]
    fn a_ninth_device_takes_the_place_of_the_first() {
        let mut session = session();
        let mut devices: Vec<_> = (0..=CALLERS).map(|_| come(&mut session)).collect();

        let closed: Vec<_> = devices.iter_mut().map(is_closed).collect();
        assert_eq!(closed, [vec![true], vec![false; CALLERS]].concat());
    }

    #[test]
    fn an_iphone_that_never_signs_in_is_given_up() {
        let mut session = session();
        session.expected = Some(Instant::now() + Duration::from_millis(100));
        let _device = come(&mut session);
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

        let mut pieces = sign_in(&mut session, &mut iphone);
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
}
