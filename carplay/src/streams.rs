//! What a running session with the iPhone has beside the connection where the iPhone asks: one the other way for what
//! we want, both clocks, and the streams for the screen, the sound and the accessory protocol.

use std::collections::VecDeque;
use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

use crate::accessory::{self, Accessory};
use crate::clock::{self, Clock};
use crate::iap2::Message;
use crate::line::Door;
use crate::linux::Waits;
use crate::microphone::Microphone;
use crate::plist::{self, Value, map};
use crate::requests;
use crate::screen::{self, Screen};
use crate::secrecy::{KEY, Pieces};
use crate::sound::{self, Format, Sound};
use crate::speaker::Wish;
use crate::wired::Said;

/// The kinds of streams with sound: the main one, music, and one that plays over them. A car has the first two in one
pub const MAIN: i64 = 100;
pub const MUSIC: i64 = 102;
pub const OVER: i64 = 101;
const DATA: i64 = 130;
const SCREEN: i64 = 110;

// What the iPhone calls having the accessory protocol in here
const ACCESSORY: &str = "iAPChannel";

// What the iPhone calls Opus, by how many samples a second it's made from
const OPUS: [(i64, usize); 3] = [(0x1000_0000, 16_000), (0x2000_0000, 24_000), (0x4000_0000, 48_000)];

// The iPhone closes a spoken direction once it's sent, when the end of it still waits here. The car hears that too,
// unless it takes longer than this: half a second is what the Lexus needs to open its own stream (chosen)
const END: Duration = Duration::from_secs(2);

// How many milliseconds a picture has to be quicker or slower than all before it to go into the log (chosen)
const STEP: i64 = 20;

pub struct Streams {
    // How many of ours the iPhone was asked
    asked: u32,
    // How many milliseconds after its time a picture came, at the least and at the most
    least: i64,
    most: i64,

    iphone: IpAddr,
    /// The iPhone's own
    pub name: String,

    accessory: Option<Accessory>,
    clock: Clock,
    events: Door,
    screen: Option<Screen>,
    secret: [u8; KEY],
    // One of each kind at most, and the newest last
    voices: Vec<Voice>,
    // For each of ours that has no answer yet, whether the car waits for that
    waited: VecDeque<bool>,

    // Only to be there: the iPhone sends something now and then, so that its Wi-Fi stays awake
    _awake: UdpSocket,
}

// A stream with sound
struct Voice {
    kind: i64,

    // Until when what's left of it may still be heard, once the iPhone has closed it
    end: Option<Instant>,
    // As long as the iPhone listens
    microphone: Option<Microphone>,
    sound: Sound,
    wish: Wish,
}

impl Streams {
    /// For the session that `asked` describes, with the answer to it
    pub fn new(asked: &Value, iphone: IpAddr, secret: [u8; KEY]) -> Option<(Self, Value)> {
        let streams = Self {
            asked: 0,
            least: i64::MAX,
            most: i64::MIN,

            iphone,
            name: asked.get("name").and_then(Value::text).unwrap_or_default().into(),

            accessory: None,
            clock: Clock::new(iphone, asked.get("timingPort")?.number()?.try_into().ok()?),
            events: Door::new(Pieces::events(&secret)),
            screen: None,
            secret,
            voices: vec![],
            waited: VecDeque::new(),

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

    /// A button of the car's ends the song that plays
    pub fn end_song(&mut self) {
        for voice in self.voices.iter_mut().filter(|voice| voice.kind == MUSIC) {
            voice.sound.end();
        }
    }

    /// What was to be heard next of the music isn't any more
    pub fn flush(&mut self) {
        for voice in self.voices.iter_mut().filter(|voice| voice.kind == MUSIC) {
            voice.sound.flush();
        }
    }

    /// Whether the next `count` samples of all channels for the car's stream of a `kind` are late
    pub fn is_late(&mut self, kind: i64, count: usize) -> bool {
        self.voices.iter_mut().rfind(|voice| of_car(voice.kind) == kind).is_some_and(|voice| voice.sound.is_late(count))
    }

    /// Whether the iPhone takes the car's messages
    pub fn is_signed_in(&self) -> bool {
        self.accessory.as_ref().is_some_and(|accessory| accessory.is_signed_in)
    }

    /// Something on the iPhone's screen was pressed, which may pause the song that plays
    pub fn may_end_song(&mut self) {
        for voice in self.voices.iter_mut().filter(|voice| voice.kind == MUSIC) {
            voice.sound.may_end();
        }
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
                MAIN | OVER => {
                    for voice in self.voices.iter_mut().filter(|voice| voice.kind == kind) {
                        voice.end = Some(Instant::now() + END);
                        voice.microphone = None;
                    }
                }
                // Nobody wants to hear more of that
                MUSIC => self.silence(|voice| voice.kind == MUSIC, said),
                SCREEN => {
                    self.screen = None;
                    said.push(Said::Screen(false));
                }
                _ => {}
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

    /// The next `count` samples of each channel for the car's stream of a `kind`, once something plays there. The
    /// newest has it
    pub fn sound(&mut self, kind: i64, count: usize, format: Format, due: Instant) -> Option<Vec<i16>> {
        self.voices.iter_mut().rfind(|voice| of_car(voice.kind) == kind)?.sound.take(count, format, due)
    }

    /// Gives the iPhone the `samples` that the car's microphone heard next, with `rate` of them a second, if it listens
    pub fn speak(&mut self, samples: &[i16], rate: usize) {
        let newest = self.voices.iter_mut().rfind(|voice| of_car(voice.kind) == MAIN);
        if let Some(microphone) = newest.and_then(|voice| voice.microphone.as_mut()) {
            microphone.hear(samples, rate);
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
        if let Some(screen) = &self.screen {
            screen.wait(waits);
        }
        for voice in &self.voices {
            voice.sound.wait(waits);
            if let Some(end) = voice.end {
                waits.until(end);
            }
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

        let mut is_covered = false;
        for voice in self.voices.iter_mut().rev() {
            voice.sound.work();
            if of_car(voice.kind) == MAIN {
                // What nobody hears isn't kept, or a song would be behind by as long as the phone rang over it
                if is_covered {
                    voice.sound.flush();
                }
                is_covered = true;
            }
        }
        let now = Instant::now();
        self.silence(|voice| voice.end.is_some_and(|end| end <= now || voice.sound.is_over()), said);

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
            MAIN | MUSIC | OVER => {
                let format = asked.get("audioFormat")?.number()?;
                let purpose = asked.get("audioType")?.text()?.to_string();
                let with_microphone = asked.get("input") == Some(&true.into());
                println!("it's for {purpose}, in format {format:#x}, with the microphone: {with_microphone}");
                let (hold, music, rate);
                if kind == MUSIC {
                    hold = sound::HOLD;
                    music = Some(asked.get("controlPort")?.number()?.try_into().ok()?);
                    rate = Format::MUSIC.rate;
                } else {
                    hold = sound::HOLD_SPEECH;
                    music = None;
                    (_, rate) = *OPUS.iter().find(|(number, _)| *number == format)?;
                }

                let number = name.number()?;
                let sound = Sound::new(&self.secret, number, self.iphone, music, hold, with_microphone);
                let microphone;
                if with_microphone {
                    let iphone = (self.iphone, asked.get("dataPort")?.number()?.try_into().ok()?).into();
                    microphone = Some(Microphone::new(&self.secret, number, rate, sound.socket(), iphone));
                } else {
                    microphone = None;
                }

                let [data, control] = sound.ports().map(port);
                let wish = Wish { with_microphone, rate, purpose };
                said.push(Said::Sound(of_car(kind), Some(wish.clone())));
                self.voices.retain(|voice| voice.kind != kind);
                self.voices.push(Voice { kind, end: None, microphone, sound, wish });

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

    // Closes all that `is_over`. What the car's stream has from then on is said
    fn silence(&mut self, is_over: impl FnMut(&mut Voice) -> bool, said: &mut Vec<Said>) {
        let kinds: Vec<_> = self.voices.extract_if(.., is_over).map(|voice| of_car(voice.kind)).collect();
        for kind in kinds {
            let next = self.voices.iter().rfind(|voice| of_car(voice.kind) == kind);
            said.push(Said::Sound(kind, next.map(|voice| voice.wish.clone())));
        }
    }
}

// The kind of the car's stream that has the sound of one of the iPhone's
fn of_car(kind: i64) -> i64 {
    if kind == MUSIC {
        return MAIN;
    }

    kind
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
