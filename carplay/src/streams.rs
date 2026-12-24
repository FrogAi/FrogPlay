//! What a running session with the iPhone has beside the connection where the iPhone asks: one the other way for what
//! we want, both clocks, and the streams for the screen, the sound and the accessory protocol.

use std::collections::VecDeque;
use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use crate::accessory::{self, Accessory};
use crate::clock::{self, Clock};
use crate::iap2::Message;
use crate::line::Door;
use crate::linux::Waits;
use crate::plist::{self, Value, map};
use crate::requests;
use crate::screen::{self, Screen};
use crate::secrecy::{KEY, Pieces};
use crate::sound::{self, Sound};
use crate::wired::Said;

/// The kinds of streams with sound: the main one, music, and one that plays over them
pub const MAIN: i64 = 100;
pub const MUSIC: i64 = 102;
pub const OVER: i64 = 101;
const DATA: i64 = 130;
const SCREEN: i64 = 110;

// What the iPhone calls having the accessory protocol in here
const ACCESSORY: &str = "iAPChannel";

// How many milliseconds a picture has to be quicker or slower than all before it to go into the log (chosen)
const STEP: i64 = 20;

pub struct Streams {
    // How many of ours the iPhone was asked
    asked: u32,
    // How many milliseconds after its time a picture came, at the least and at the most
    least: i64,
    most: i64,

    iphone: IpAddr,

    accessory: Option<Accessory>,
    clock: Clock,
    events: Door,
    music: Option<Sound>,
    screen: Option<Screen>,
    secret: [u8; KEY],
    // For each of ours that has no answer yet, whether the car waits for that
    waited: VecDeque<bool>,

    // Each with its kind, and where the iPhone sends it and what belongs to it. Nobody plays them yet
    sounds: Vec<(i64, [UdpSocket; 2])>,

    // Only to be there: the iPhone sends something now and then, so that its Wi-Fi stays awake
    _awake: UdpSocket,
}

impl Streams {
    /// For the session that `asked` describes, with the answer to it
    pub fn new(asked: &Value, iphone: IpAddr, secret: [u8; KEY]) -> Option<(Self, Value)> {
        let streams = Self {
            asked: 0,
            least: i64::MAX,
            most: i64::MIN,

            iphone,

            accessory: None,
            clock: Clock::new(iphone, asked.get("timingPort")?.number()?.try_into().ok()?),
            events: Door::new(Pieces::events(&secret)),
            music: None,
            screen: None,
            secret,
            waited: VecDeque::new(),

            sounds: vec![],

            _awake: socket(),
        };

        // Of all that the iPhone could do beyond the usual, only what's needed
        let offered = asked.get("features").map(Value::list).unwrap_or_default();
        let wanted: Vec<_> = offered.iter().filter(|name| name.text() == Some(ACCESSORY)).cloned().collect();
        let answer = map([
            ("enabledFeatures", wanted.into()),
            ("eventPort", port(streams.events.port())),
            ("keepAlivePort", port_of(&streams._awake)),
            ("timingPort", port(streams.clock.port())),
        ]);

        Some((streams, answer))
    }

    /// Opens the streams that the iPhone asks for, and gives the answer. What the car has to know is `said`
    pub fn add(&mut self, asked: &[Value], said: &mut Vec<Said>) -> Value {
        let added: Vec<_> = asked.iter().filter_map(|stream| self.open(stream, said)).collect();

        map([("streams", added.into())])
    }

    /// What was to be heard next isn't any more
    pub fn flush(&mut self) {
        if let Some(music) = &mut self.music {
            music.flush();
        }
    }

    /// The next `count` samples of each channel, once some music plays
    pub fn music(&mut self, count: usize) -> Option<Vec<i16>> {
        self.music.as_mut()?.take(count)
    }

    /// The next packet of the screen's stream, with a picture's time by our clock. While one waits here, the iPhone has
    /// to
    pub fn picture(&mut self) -> Option<Vec<u8>> {
        let mut packet = self.screen.as_mut()?.take()?;

        if let Some(time) = screen::time(&packet) {
            let now = clock::now();
            let time = self.clock.here(time);
            // As long as the iPhone's clock isn't known, a picture is from when it came
            screen::set_time(&mut packet, time.unwrap_or(now));

            if let Some(time) = time {
                // The upper half has the seconds. Without the lowest bits there's room to count in milliseconds
                let late = ((now.wrapping_sub(time) as i64 >> 12) * 1000) >> 20;
                if late <= self.least - STEP || late >= self.most + STEP {
                    println!("a picture came {late} ms after its time");
                    self.least = self.least.min(late);
                    self.most = self.most.max(late);
                }
            }
        }

        Some(packet)
    }

    pub fn remove(&mut self, unwanted: &[Value], said: &mut Vec<Said>) {
        for kind in unwanted.iter().filter_map(|stream| stream.get("type")?.number()) {
            println!("the iPhone closes stream {kind}");
            match kind {
                DATA => self.accessory = None,
                MUSIC => {
                    self.music = None;
                    said.push(Said::Music(false));
                }
                SCREEN => {
                    self.screen = None;
                    said.push(Said::Screen(false));
                }
                _ => self.sounds.retain(|(sound, _)| *sound != kind),
            }
        }
    }

    /// Gives the iPhone a message of the accessory protocol
    pub fn send(&mut self, message: &[u8]) {
        if let Some(accessory) = &mut self.accessory {
            accessory.send(message);
            self.pass_on();
        }
    }

    /// Gives the iPhone a command, which is a property list, and says whether it's there to hear it. `is_waited` is
    /// whether the car waits for the answer
    pub fn tell(&mut self, command: &[u8], is_waited: bool) -> bool {
        let Some(line) = self.events.line() else {
            return false;
        };
        line.send(&requests::ask("POST", "/command", self.asked, command));
        self.asked += 1;
        self.waited.push_back(is_waited);

        true
    }

    pub fn wait(&self, waits: &mut Waits) {
        self.clock.wait(waits);
        self.events.wait(waits);
        if let Some(accessory) = &self.accessory {
            accessory.wait(waits);
        }
        if let Some(music) = &self.music {
            music.wait(waits);
        }
        if let Some(screen) = &self.screen {
            screen.wait(waits);
        }
    }

    /// Does all that can be done without waiting, and gives back the iPhone's messages of the accessory protocol
    pub fn work(&mut self, said: &mut Vec<Said>) -> io::Result<Vec<Message>> {
        self.clock.work();

        self.events.work(self.iphone)?;
        if let Some(line) = self.events.line() {
            // An answer has the form of a request, with the result in the path's place
            while let Some(answer) = requests::take(&mut line.received)? {
                if answer.path != "200" {
                    println!("the iPhone answers {}", answer.path);
                }
                // They come in our order
                if self.waited.pop_front() == Some(true) {
                    said.push(Said::Answer(answer.body));
                }
            }
        }

        if let Some(music) = &mut self.music {
            music.work();
        }
        if let Some(screen) = &mut self.screen && let Err(error) = screen.work(self.iphone) {
            println!("the screen's stream ended: {error}");
            self.screen = None;
            said.push(Said::Screen(false));
        }

        let Some(accessory) = &mut self.accessory else {
            return Ok(vec![]);
        };
        match accessory.work(self.iphone) {
            Ok(messages) => {
                self.pass_on();
                Ok(messages)
            }
            Err(error) => {
                println!("the accessory protocol ended: {error}");
                self.accessory = None;
                Ok(vec![])
            }
        }
    }

    fn open(&mut self, asked: &Value, said: &mut Vec<Said>) -> Option<Value> {
        let kind = asked.get("type")?.number()?;
        let name = asked.get("streamConnectionID").cloned().unwrap_or(Value::Nothing);
        println!("the iPhone opens stream {kind}");

        Some(match kind {
            DATA if asked.get("clientTypeUUID")?.text()? == accessory::KIND => {
                let accessory = Accessory::new(Pieces::stream(&self.secret, asked.get("seed")?.number()?));
                let data = port(accessory.port());
                self.accessory = Some(accessory);

                // The number is ours to choose
                map([("dataPort", data), ("streamID", 1.into()), ("type", kind.into())])
            }
            MAIN | OVER => {
                let sockets = [socket(), socket()];
                let [data, control] = sockets.each_ref().map(port_of);
                self.sounds.push((kind, sockets));

                map([("controlPort", control), ("dataPort", data), ("streamConnectionID", name), ("type", kind.into())])
            }
            MUSIC => {
                let again = asked.get("controlPort")?.number()?.try_into().ok()?;
                let music = Sound::new(&self.secret, name.number()?, self.iphone, again, sound::HOLD);
                let [data, control] = music.ports().map(port);
                self.music = Some(music);
                said.push(Said::Music(true));

                map([("controlPort", control), ("dataPort", data), ("streamConnectionID", name), ("type", kind.into())])
            }
            SCREEN => {
                let screen = Screen::new(&self.secret, name.number()?);
                let data = port(screen.port());
                self.screen = Some(screen);
                said.push(Said::Screen(true));

                map([("dataPort", data), ("streamConnectionID", name), ("type", kind.into())])
            }
            _ => {
                println!("nobody here knows it");
                return None;
            }
        })
    }

    // What the accessory protocol has to say, each packet as a command
    fn pass_on(&mut self) {
        for packet in self.accessory.as_mut().map(Accessory::outgoing).unwrap_or_default() {
            let command = map([("params", map([("data", Value::Data(packet))])), ("type", "iAPSendMessage".into())]);
            self.tell(&plist::write(&command), false);
        }
    }
}

fn port(number: u16) -> Value {
    i64::from(number).into()
}

fn port_of(socket: &UdpSocket) -> Value {
    port(socket.local_addr().unwrap().port())
}

fn socket() -> UdpSocket {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap()
}
