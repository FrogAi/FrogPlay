//! The CarPlay connection itself, which the iPhone opens once it's on the hotspot. So far it only shows what the iPhone
//! asks for first.

use std::fs::File;
use std::net::{Ipv4Addr, TcpListener};
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use crate::linux::{self, Waits};
use crate::names::PORT;

// How long the iPhone gets to come, and then to answer when Linux asks whether it's still there. One that still had to
// join the hotspot took 6.5 s to come (DiPlay's pull request 1250), so it's a bit longer than that (chosen)
const LIMIT: Duration = Duration::from_secs(10);

pub struct Session {
    calls: TcpListener,
    state: State,
}

enum State {
    Expected(Instant),
    Nothing,
    Open(File),
}

impl Session {
    pub fn new() -> Self {
        let calls = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT)).unwrap();
        calls.set_nonblocking(true).unwrap();

        Self { calls, state: State::Nothing }
    }

    /// The iPhone has all that it needs to come
    pub fn expect(&mut self) {
        self.state = State::Expected(Instant::now() + LIMIT);
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.state, State::Nothing)
    }

    /// What `work` has something to do for
    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.calls);
        match &self.state {
            State::Expected(limit) => waits.until(*limit),
            State::Nothing => {}
            State::Open(file) => waits.readable(file),
        }
    }

    /// Does all that can be done without waiting, and says whether this was the end: the iPhone hung up, or never came
    pub fn work(&mut self) -> bool {
        while let Ok((stream, _)) = self.calls.accept() {
            println!("the iPhone opened CarPlay");
            stream.set_nonblocking(true).unwrap();
            linux::end_without_answers(&stream, LIMIT);
            // Its newest call is the one that counts
            self.state = State::Open(OwnedFd::from(stream).into());
        }

        let over = match &mut self.state {
            State::Expected(limit) => {
                let late = *limit <= Instant::now();
                if late {
                    println!("the iPhone didn't come for CarPlay");
                }
                late
            }
            State::Nothing => false,
            State::Open(file) => ended(file),
        };
        if over {
            self.state = State::Nothing;
        }

        over
    }
}

fn ended(file: &mut File) -> bool {
    loop {
        match linux::read(file) {
            Ok(Some(data)) => println!("the iPhone asks {:?}", String::from_utf8_lossy(&data).lines().next()),
            Ok(None) => return false,
            Err(error) => {
                println!("CarPlay ended: {error}");
                return true;
            }
        }
    }
}
