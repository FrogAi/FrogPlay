//! The connection to the paired iPhone: calls it, takes its own call, and answers questions about our service.

use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::mem;
use std::time::{Duration, Instant};

use crate::iap2::{Link, Message};
use crate::linux::{self, Kind, Waits};
use crate::pairing::{ADDRESS, KEY, Pairing};
use crate::services;

/// How long the iPhone gets to say where its service is, as in BlueZ's lib/sdp.c
const ANSWER_LIMIT: Duration = Duration::from_secs(20);
/// How long it gets to sign in, as in DiPlay. In its log an iPhone needed 5.7 s at most, or never said a word
const SIGN_IN_LIMIT: Duration = Duration::from_secs(12);
/// After a connection that ended or a call that went wrong, before the next call (chosen)
const REST: Duration = Duration::from_secs(6);
/// After a call that the iPhone didn't hear. Untouched it hears nearly all for minutes and then hardly any, so there's
/// hardly a rest between them (measured at the desk, with this one)
const SHORT_REST: Duration = Duration::from_millis(500);

const ANYONE: [u8; ADDRESS] = [0; ADDRESS];
// Where every iPhone had its service when somebody looked
const USUAL_CHANNEL: u8 = 1;

pub struct Bluetooth {
    /// Whether there's a use for the iPhone. It may always call by itself
    pub may_call: bool,

    call: Call,
    connection: Option<Connection>,
    pairing: Pairing,

    calls: File,
    control: File,
    questions: File,

    // Those that ask about our service, with the longest answer each takes
    guests: Vec<(File, usize)>,
}

enum Call {
    // Until when, and how many calls in a row the iPhone didn't hear
    Resting(Instant, usize),
    Reaching(File, usize),
    // Which of the names of its service it was asked for, and until when it can answer
    Asking(File, usize, Instant),
    Calling(File),
}

struct Connection {
    file: File,
    limit: Option<Instant>,
    link: Link,
}

impl Bluetooth {
    pub fn new(iphone: Option<[u8; KEY]>) -> Self {
        Self {
            may_call: false,

            call: Call::Resting(Instant::now(), 0),
            connection: None,
            pairing: Pairing::new(iphone),

            // Both are open before the power goes on, so nobody calls too early
            calls: linux::listener(Kind::Serial, &serial_address(ANYONE, services::CHANNEL)),
            control: linux::open_at(Kind::Management, &linux::MANAGEMENT),
            questions: linux::listener(Kind::Services, &services_address(ANYONE)),

            guests: Vec::new(),
        }
    }

    /// This dongle's own address, once Bluetooth is ready
    pub fn address(&self) -> [u8; ADDRESS] {
        self.pairing.address
    }

    /// Starts over with the iPhone, after a rest
    pub fn end(&mut self) {
        self.connection = None;
        self.call = Call::Resting(Instant::now() + REST, 0);
    }

    pub fn is_connected(&self) -> bool {
        self.connection.is_some()
    }

    pub fn is_ready(&self) -> bool {
        self.pairing.is_ready()
    }

    /// The iPhone has signed in, so its connection may last
    pub fn keep(&mut self) {
        if let Some(connection) = &mut self.connection {
            connection.limit = None;
        }
    }

    /// Whether the iPhone can call, and is heard then
    pub fn listen(&mut self, wanted: bool) {
        self.pairing.listen(wanted);
    }

    /// The paired iPhone's key
    pub fn paired(&self) -> Option<[u8; KEY]> {
        self.pairing.iphone
    }

    pub fn send(&mut self, message: &[u8]) {
        if let Some(connection) = &mut self.connection {
            connection.link.send(message);
            if let Err(error) = connection.write() {
                self.fail(error);
            }
        }
    }

    /// What `work` has something to do for
    pub fn wait(&self, waits: &mut Waits) {
        for file in [&self.calls, &self.control, &self.questions] {
            waits.readable(file);
        }
        for (guest, _) in &self.guests {
            waits.readable(guest);
        }

        if let Some(connection) = &self.connection {
            waits.readable(&connection.file);
            for limit in connection.limit.into_iter().chain(connection.link.due()) {
                waits.until(limit);
            }
        } else {
            match &self.call {
                Call::Resting(end, _) => {
                    if self.may_call && self.pairing.callable().is_some() {
                        waits.until(*end);
                    }
                }
                Call::Reaching(file, _) | Call::Calling(file) => waits.writable(file),
                Call::Asking(file, _, limit) => {
                    waits.readable(file);
                    waits.until(*limit);
                }
            }
        }
    }

    /// Does all that can be done without waiting, and gives back the iPhone's messages
    pub fn work(&mut self) -> Vec<Message> {
        let now = Instant::now();
        // First, since it says who has paired
        self.work_on_pairing();
        self.answer_questions();
        self.take_calls(now);

        if self.connection.is_none() && let Err(error) = self.work_on_call(now) {
            println!("the call failed: {error}");
        }
        // Also one that just came about, since we speak first
        if let Some(connection) = &mut self.connection {
            match connection.work(now) {
                Ok(messages) => return messages,
                Err(error) => self.fail(error),
            }
        }

        Vec::new()
    }

    fn answer_questions(&mut self) {
        while let Some((guest, _)) = linux::accepted(&self.questions) {
            let longest = linux::largest(&guest);
            self.guests.push((guest, longest));
        }

        self.guests.retain_mut(|(guest, longest)| answer_guest(guest, *longest).is_ok());
    }

    fn connect(&mut self, file: File, now: Instant) {
        self.connection = Some(Connection { file, limit: Some(now + SIGN_IN_LIMIT), link: Link::new(now) });
        // One of ours that's still on its way ends with this
        self.call = Call::Resting(now, 0);
    }

    fn fail(&mut self, error: io::Error) {
        println!("the connection to the iPhone ended: {error}");
        self.end();
    }

    fn take_calls(&mut self, now: Instant) {
        while let Some((file, address)) = linux::accepted(&self.calls) {
            if !self.pairing.iphone().is_some_and(|iphone| address[2..].starts_with(&iphone)) {
                println!("another device called");
            } else if self.connection.as_ref().is_some_and(|connection| connection.link.answered()) {
                println!("the iPhone called once more");
            } else {
                println!("the iPhone called");
                self.connect(file, now);
            }
        }
    }

    fn work_on_call(&mut self, now: Instant) -> io::Result<()> {
        // What goes wrong on the way leaves it at a rest
        self.call = match mem::replace(&mut self.call, Call::Resting(now + REST, 0)) {
            Call::Resting(end, missed) => match self.pairing.callable() {
                Some(iphone) if self.may_call && end <= now => {
                    if missed == 0 {
                        println!("calling the iPhone");
                    }
                    Call::Reaching(linux::call(Kind::Services, &services_address(iphone))?, missed)
                }
                _ => Call::Resting(end, missed),
            },
            Call::Reaching(file, missed) => match linux::called(&file) {
                Some(Err(error)) if error.raw_os_error() == Some(linux::NOT_HEARD) => {
                    let missed = missed + 1;
                    // An iPhone that isn't there would fill the log
                    if missed.is_power_of_two() {
                        println!("calls that the iPhone didn't hear: {missed}");
                    }
                    Call::Resting(now + SHORT_REST, missed)
                }
                Some(result) => {
                    result?;
                    ask(file, 0, now)?
                }
                None => Call::Reaching(file, missed),
            },
            Call::Asking(mut file, place, limit) => match linux::read(&mut file)? {
                Some(answer) => match services::channel(&answer) {
                    None if place + 1 < services::IPHONE.len() => ask(file, place + 1, now)?,
                    channel => {
                        println!("the iPhone's service is on channel {channel:?}");
                        // It can have said meanwhile that it has forgotten the dongle
                        let iphone = self.pairing.iphone().ok_or(ErrorKind::NotFound)?;
                        let address = serial_address(iphone, channel.unwrap_or(USUAL_CHANNEL));
                        // The first connection only closes behind this, so the iPhone stays there
                        Call::Calling(linux::call(Kind::Serial, &address)?)
                    }
                },
                None if limit <= now => return Err(ErrorKind::TimedOut.into()),
                None => Call::Asking(file, place, limit),
            },
            Call::Calling(file) => match linux::called(&file) {
                Some(result) => {
                    result?;
                    println!("the iPhone took the call");
                    self.connect(file, now);
                    return Ok(());
                }
                None => Call::Calling(file),
            },
        };

        Ok(())
    }

    fn work_on_pairing(&mut self) {
        while let Some(message) = linux::read(&mut self.control).unwrap() {
            self.pairing.take(&message);
        }
        if let Some(message) = self.pairing.next() {
            // It takes a message whole or not at all, and then says 0 bytes and answers why
            let _ = self.control.write(&message).unwrap();
        }
    }
}

impl Connection {
    fn work(&mut self, now: Instant) -> io::Result<Vec<Message>> {
        if self.limit.is_some_and(|limit| limit <= now) {
            return Err(ErrorKind::TimedOut.into());
        }

        let mut messages = Vec::new();
        while let Some(data) = linux::read(&mut self.file)? {
            messages.extend(self.link.receive(now, &data).map_err(io::Error::other)?);
        }
        self.link.repeat(now);
        self.write()?;

        Ok(messages)
    }

    fn write(&mut self) -> io::Result<()> {
        self.file.write_all(&self.link.outgoing().concat())
    }
}

// Until there's nothing more to answer. An error is one that has hung up
fn answer_guest(guest: &mut File, longest: usize) -> io::Result<()> {
    while let Some(question) = linux::read(guest)? {
        println!("asked about our service: {question:02x?}");
        guest.write_all(&services::answer(&question, longest))?;
    }

    Ok(())
}

fn ask(mut file: File, place: usize, now: Instant) -> io::Result<Call> {
    file.write_all(&services::question(services::IPHONE[place]))?;

    Ok(Call::Asking(file, place, now + ANSWER_LIMIT))
}

// Linux's sockaddr_rc
fn serial_address(device: [u8; ADDRESS], channel: u8) -> [u8; 10] {
    let [a, b, c, d, e, f] = device;

    [linux::BLUETOOTH, 0, a, b, c, d, e, f, channel, 0]
}

// Linux's sockaddr_l2, for the port where every device answers about its services, 1
fn services_address(device: [u8; ADDRESS]) -> [u8; 14] {
    let [a, b, c, d, e, f] = device;

    [linux::BLUETOOTH, 0, 1, 0, a, b, c, d, e, f, 0, 0, 0, 0]
}
