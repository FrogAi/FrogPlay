//! A drive with the pretend Lexus of tests/lexus, which tests/carplay/test_drive.py starts, and dongle_drive.py on the
//! dongle: all of the program between the cable and the hotspot, with an iPhone that shows a film for as long as it has
//! the screen, plays a song, speaks, rings or has a talk, and lets the touchpad vibrate at each touch.

mod ear;
mod inside;
mod song;

use std::collections::VecDeque;
use std::fs::{self, File};
use std::net::{Ipv4Addr, TcpStream, UdpSocket};
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, thread};

use crate::accessory;
use crate::clock::{self, TO_1970};
use crate::description;
use crate::h264::{self, HEIGHT, WIDTH};
use crate::line::Line;
use crate::linux::{self, Waits};
use crate::modes::{self, Modes, SCREEN};
use crate::networks;
use crate::phone::{self, Next};
use crate::plist::{self, Value, map};
use crate::requests::{self, PLIST, Request};
use crate::screen::{HEADER, PICTURE, SETTINGS};
use crate::secrecy::{self, Cipher, KEY, Pieces};
use crate::settings::Settings;
use crate::sign_in::tests::check;
use crate::streams::{MAIN, MUSIC};
use crate::timings;
use crate::turn::Turn;
use crate::wireless::tests::{key, session};
use inside::Inside;
use song::Song;

const DEVICE: &str = "02:00:00:00:00:03";
const ID: &str = "00000000-0000-4000-8000-000000000001";

// How far the iPhone's clock is ahead
const AHEAD: u64 = 1000 << 32;
const FEEDBACK_PAUSE: Duration = Duration::from_secs(2);
const PICTURES: i64 = 110;
const SOUND: i64 = SCREEN + 1;
const PICTURE_PAUSE: Duration = Duration::from_nanos(1_000_000_000 / 60);
// Who gets the screen or the sound, in the words of a car that takes it or gives it back
const CAR: i64 = 1;
const IPHONE: i64 = 2;
// How often it looks for something to do
const PAUSE: Duration = Duration::from_millis(1);

type Packets = Vec<(u8, Vec<u8>)>;

// What it has to show and to play, and from when to when it plays
#[derive(Clone)]
struct Media {
    // Whether it keeps the screen when the dongle asks for it
    is_stubborn: bool,
    // Whether it keeps the screen once it has borrowed it
    keeps_loan: bool,

    film: Packets,
    // Where what it hears goes
    folder: PathBuf,
    // From when to when it borrows the screen, as for Siri, or from when on it takes it, as for a call
    loan: Vec<Duration>,
    // What its speech is for, and when it begins each time
    purpose: String,
    song: Vec<Vec<u8>>,
    speeches: VecDeque<Duration>,
    spoken: Vec<Vec<u8>>,
    // When someone presses our icon on its screen
    taps: VecDeque<Duration>,
    times: VecDeque<[Duration; 2]>,
}

struct Iphone {
    // Whether the screen that it has is only borrowed
    is_borrowing: bool,

    asked: u32,

    clock: UdpSocket,
    events: Line,
    feedback: Instant,
    film: Option<Film>,
    // The car's commands
    heard: Vec<Value>,
    info: Value,
    inside: Inside,
    line: Line,
    media: Media,
    modes: Modes,
    secret: [u8; KEY],
    song: Option<Song>,
    speech: Option<Song>,
    start: Instant,
    // Where its talk is among the appStates
    talk: Option<usize>,
}

struct Film {
    next: usize,

    cipher: Cipher,
    due: Instant,
    line: Line,
}

impl Iphone {
    // Up to where the session is open and the car knows who has what
    fn come(port: u16, media: Media) -> Self {
        let mut line = call(port, None);
        let (secret, _) = check(&key(), |message| {
            line.send(&requests::ask("POST", "/pair-verify", 0, message));
            answer(&mut line).body
        });
        line.encrypt(Pieces::asked(&secret).turned()).unwrap();

        let clock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        clock.set_nonblocking(true).unwrap();
        let setup = map([
            ("features", vec!["iAPChannel".into()].into()),
            ("timingPort", i64::from(clock.local_addr().unwrap().port()).into()),
        ]);
        let opened = ask(&mut line, 1, "SETUP /1", &setup);
        let events = call(port_in(&opened, "eventPort"), Some(Pieces::events(&secret).turned()));
        let info = ask(&mut line, 2, "GET /info", &Value::Nothing);
        let modes = Modes::new(&info);
        ask(&mut line, 3, "RECORD /1", &Value::Nothing);
        let stream = map([("clientTypeUUID", accessory::KIND.into()), ("seed", (-7).into()), ("type", 130.into())]);
        let opened = ask(&mut line, 4, "SETUP /1", &map([("streams", vec![stream].into())]));
        let port = port_in(&opened.get("streams").unwrap().list()[0], "dataPort");
        let inside = Inside::new(call(port, Some(Pieces::stream(&secret, -7).turned())));

        let start = Instant::now();
        let mut iphone = Self {
            is_borrowing: false, asked: 5, clock, events, feedback: start, film: None, heard: vec![], info, inside,
            line, media, modes, secret, song: None, speech: None, start, talk: None };
        if iphone.modes.claims.iter().any(|claim| claim.get("resourceID") == Some(&SCREEN.into())) {
            iphone.tell_modes();
        } else {
            iphone.take_screen();
        }

        iphone
    }

    fn ask(&mut self, what: &str, said: &Value) -> Value {
        self.asked += 1;

        ask(&mut self.line, self.asked - 1, what, said)
    }

    // Whatever it has to do now with a borrowed screen
    fn borrow(&mut self) {
        let now = self.start.elapsed();
        if self.is_borrowing && self.media.loan[1] <= now {
            self.is_borrowing = false;
            self.media.loan.clear();
            if self.media.keeps_loan {
                self.tell_modes();
            } else {
                self.give(SCREEN, CAR);
                self.film = None;
                self.end(PICTURES);
            }
        } else if !self.is_borrowing && self.media.loan.first().is_some_and(|begin| *begin <= now) {
            self.is_borrowing = self.media.loan.len() > 1;
            if !self.is_borrowing {
                self.media.loan.clear();
            }
            self.take_screen();
        }
    }

    fn end(&mut self, kind: i64) {
        self.ask("TEARDOWN /1", &map([("streams", vec![map([("type", kind.into())])].into())]));
    }

    fn give(&mut self, resource: i64, owner: i64) {
        // As if the car had taken it, or given it back
        let gift = map([("resourceID", resource.into()), ("transferType", owner.into())]);
        self.modes.change(&map([("resources", vec![gift].into())]));
        self.tell_modes();
    }

    fn has_screen(&self) -> bool {
        self.modes.state().get("resources").unwrap().list()[0].get("entity") == Some(&1.into())
    }

    // What the car wants
    fn hear(&mut self, asked: &Request) {
        let command = plist::read(&asked.body).unwrap();
        let mut answer = Value::Nothing;
        match command.get("type").unwrap().text().unwrap() {
            "changeModes" if self.media.is_stubborn && asked.body == modes::ask_for_screen(true) => {}
            "changeModes" => {
                self.modes.change(command.get("params").unwrap());
                self.tell_modes();
                answer = map([("params", self.state()), ("status", 0.into())]);
            }
            "hidSendReport" => {
                let params = map([("hapticFeedbackType", 1.into()), ("uuid", command.get("uuid").cloned().unwrap())]);
                self.ask("POST /command", &map([("params", params), ("type", "performHapticFeedback".into())]));
            }
            "iAPSendMessage" => {
                let Some(Value::Data(packet)) = command.get("params").unwrap().get("data") else {
                    panic!("{command:?}");
                };
                self.inside.hear(packet);
            }
            "requestUI" => self.take_screen(),
            _ => {}
        }
        self.events.send(&requests::answer("200 OK", &asked.number, PLIST, &plist::write(&answer)));

        // The film goes on while the car waits for that
        if self.film.is_some() && !self.has_screen() {
            self.film = None;
            self.end(PICTURES);
        }
        self.heard.push(command);
    }

    // Whatever the song has to do now. Without a pause the next one is right behind the last
    fn play(&mut self) {
        let now = self.start.elapsed();
        if self.song.is_some() && self.media.times[0][1] <= now {
            let sent = self.song.take().unwrap().sent.len();
            self.media.song.drain(..sent);
            self.media.times.pop_front();
            let next = self.media.times.front().map(|[begin, _]| *begin);
            if next.is_none_or(|begin| now < begin) {
                self.ask("FLUSH /1", &Value::Nothing);
            }
            // At the end it keeps the sound
            if next.is_some_and(|begin| now < begin) {
                self.give(SOUND, CAR);
            }
            self.end(MUSIC);
        }

        if self.song.is_none() && self.media.times.front().is_some_and(|[begin, _]| *begin <= now) {
            self.give(SOUND, IPHONE);
            let (secret, number) = (self.secret, i64::from(self.asked));
            self.song = Some(Song::new(&secret, number, "media", |stream| self.set_up(stream)));
        }
        if let Some(song) = &mut self.song {
            song.work(&self.media.song);
        }
    }

    // Gives the port for it
    fn set_up(&mut self, stream: Value) -> u16 {
        let opened = self.ask("SETUP /1", &map([("streams", vec![stream].into())]));

        port_in(&opened.get("streams").unwrap().list()[0], "dataPort")
    }

    // Speaks over a song or whatever else there is, and closes the stream with the last packet. For all but a direction
    // it needs the sound for itself
    fn speak(&mut self) {
        let now = self.start.elapsed();
        if self.speech.is_none() && self.media.speeches.pop_front_if(|begin| *begin <= now).is_some() {
            let purpose = self.media.purpose.clone();
            self.talk = ["speechRecognition", "telephony"].iter().position(|talk| *talk == purpose);
            if purpose != "default" {
                self.give(SOUND, IPHONE);
            }
            let (secret, number) = (self.secret, i64::from(self.asked));
            self.speech = Some(Song::new(&secret, number, &purpose, |stream| self.set_up(stream)));
        }

        let Some(speech) = &mut self.speech else {
            return;
        };
        speech.work(&self.media.spoken);
        if speech.sent.len() == self.media.spoken.len() {
            let kind = speech.kind;
            if let Some(ear) = &speech.ear {
                let heard: Vec<_> = ear.heard.iter().flat_map(|sample| sample.to_le_bytes()).collect();
                fs::write(self.media.folder.join(format!("heard-{}", self.media.speeches.len())), heard).unwrap();
            }
            self.speech = None;
            self.talk = None;
            self.end(kind);
            if kind == MAIN && self.song.is_none() {
                self.give(SOUND, CAR);
            }
        }
    }

    fn state(&self) -> Value {
        let mut state = self.modes.state();
        if let Some(talk) = self.talk && let Value::Map(state) = &mut state
            && let Some(Value::List(talks)) = state.get_mut("appStates") && let Value::Map(talk) = &mut talks[talk] {
            talk.insert("entity".into(), 1.into());
        }
        if self.is_borrowing && let Some(Value::List(resources)) = state.get_mut("resources") {
            *resources[0].get_mut("permanentEntity").unwrap() = 2.into();
        }

        state
    }

    fn take_screen(&mut self) {
        self.give(SCREEN, IPHONE);
        let port = self.set_up(map([("streamConnectionID", (-5).into()), ("type", PICTURES.into())]));
        self.film = Some(Film {
            next: 0,

            cipher: Cipher::new(secrecy::stream_key(&self.secret, -5), [0; 8]),
            due: Instant::now(),
            line: call(port, None),
        });
    }

    fn tell_modes(&mut self) {
        self.ask("POST /command", &map([("params", self.state()), ("type", "modesChanged".into())]));
    }

    // Says whether the dongle is still there
    fn work(&mut self) -> bool {
        while let Some((question, from)) = linux::received(&self.clock) {
            if question.starts_with(&[0x80, 0xd2]) {
                let now = clock::now().wrapping_add(AHEAD + TO_1970).to_be_bytes();
                let answer = [&[0x80, 0xd3, 0, 7, 0, 0, 0, 0], &question[24..], &now, &now].concat();
                linux::send(&self.clock, &answer, from);
            }
        }

        let Ok(_) = self.events.read() else {
            return false;
        };
        while let Some(asked) = requests::take(&mut self.events.received).unwrap() {
            self.hear(&asked);
        }
        if self.events.write().is_err() {
            return false;
        }

        if self.feedback <= Instant::now() {
            self.ask("POST /feedback", &Value::Nothing);
            self.feedback += FEEDBACK_PAUSE;
        }

        if let Some(film) = &mut self.film {
            film.show(&self.media.film);
        }
        if self.film.is_some() && self.media.taps.pop_front_if(|tap| *tap <= self.start.elapsed()).is_some() {
            self.ask("POST /command", &map([("params", map([])), ("type", "requestUI".into())]));
        }
        self.borrow();
        self.play();
        self.speak();

        true
    }
}

impl Film {
    fn show(&mut self, packets: &Packets) {
        let Some((kind, body)) = packets.get(self.next) else {
            return;
        };
        if !self.line.is_free() || Instant::now() < self.due {
            self.line.write().unwrap();
            return;
        }

        let mut header = [0; HEADER];
        let mut body = body.clone();
        header[4] = *kind;
        if *kind == PICTURE {
            header[..4].copy_from_slice(&(body.len() as u32 + 16).to_le_bytes());
            header[8..16].copy_from_slice(&clock::now().wrapping_add(AHEAD).to_le_bytes());
            self.cipher.seal(&header, &mut body);
        } else {
            header[..4].copy_from_slice(&(body.len() as u32).to_le_bytes());
            header[16..24].copy_from_slice(&[320f32, 120.0].map(f32::to_le_bytes).concat());
        }
        self.line.send(&[&header, body.as_slice()].concat());
        self.line.write().unwrap();
        self.due += PICTURE_PAUSE;
        self.next += 1;
    }
}

fn answer(line: &mut Line) -> Request {
    loop {
        line.write().unwrap();
        line.read().unwrap();
        if let Some(answer) = requests::take(&mut line.received).unwrap() {
            assert_eq!(answer.path, "200");
            return answer;
        }
        thread::sleep(PAUSE);
    }
}

fn ask(line: &mut Line, number: u32, what: &str, said: &Value) -> Value {
    let (method, path) = what.split_once(' ').unwrap();
    line.send(&requests::ask(method, path, number, &plist::write(said)));

    plist::read(&answer(line).body).unwrap_or(Value::Nothing)
}

fn call(port: u16, pieces: Option<Pieces>) -> Line {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream.set_nodelay(true).unwrap();
    stream.set_nonblocking(true).unwrap();

    Line::new(OwnedFd::from(stream), pieces)
}

// The settings first, and then each picture, which is in one unit
fn packets(film: &[u8]) -> Packets {
    let mut starts: Vec<_> = film.windows(3).enumerate().filter(|(_, bytes)| *bytes == [0, 0, 1]).map(|(at, _)| at)
        .collect();
    starts.push(film.len());
    let units: Vec<_> = starts.windows(2).map(|ends| film[ends[0] + 3..ends[1]].trim_suffix(&[0])).collect();
    let sized = |unit: &[u8]| [&(unit.len() as u16).to_be_bytes(), unit].concat();

    let settings =
        [&[1], &units[0][1..4], &[0xff, 0xe1], &sized(units[0]), &[1], sized(units[1]).as_slice()].concat();
    let pictures = units[2..].iter().map(|unit| {
        (PICTURE, [&(unit.len() as u32).to_be_bytes(), *unit].concat())
    });

    [(SETTINGS, settings)].into_iter().chain(pictures).collect()
}

fn port_in(said: &Value, name: &str) -> u16 {
    said.get(name).unwrap().number().unwrap() as u16
}

// The made-up iPhone's way to us, in a network that only this drive has
fn switch_wifi(how: &str) {
    assert!(Command::new("ip").args(["link", "set", "lo", how]).status().unwrap().success());
}

fn times(all: &str) -> Vec<Duration> {
    all.split_whitespace().map(|seconds| Duration::from_secs_f64(seconds.parse().unwrap())).collect()
}

// DRIVE is the folder with the film, the song and the speech, which has each packet's length in front of it. The car
// finds the cable there too, unless CABLE names a file for that, and what each visit's iPhone heard is kept there.
// IPHONE says how many seconds after the car has told about itself the iPhone comes, leaves, comes back, and so on, and
// SONG how many after that it plays, stops, plays on, and so on. SPEECH has what the speech is for, and how many
// seconds after it came the iPhone speaks each time. TAPS says how many after that our icon is pressed, and with
// STUBBORN the iPhone keeps its screen then. LOAN says from when to when it borrows the screen, or from when on it
// takes it, and with KEEPS_LOAN it keeps a borrowed one for good. With FULL_ACCESS that's switched on, and DONGLE_PAGE
// is the folder with what page/ has drawn. With OUR_SETTINGS the iPhone's film has the settings that our page has, as a
// real one's do. With WIFI the iPhone's connections are cut for that many seconds when it
// leaves, and nobody says goodbye
#[test]
#[ignore = "tests/carplay/test_drive.py runs it"]
fn a_drive() {
    let folder = PathBuf::from(env::var("DRIVE").unwrap());
    let speech = env::var("SPEECH").unwrap_or_default();
    let (purpose, speeches) = speech.split_once(' ').unwrap_or_default();
    let mut rest = fs::read(folder.join("speech")).unwrap_or_default();
    let mut spoken = Vec::new();
    while let Some((length, _)) = rest.split_first_chunk() {
        let packet = rest.drain(..2 + usize::from(u16::from_be_bytes(*length))).skip(2).collect();
        spoken.push(packet);
    }
    let mut media = Media {
        is_stubborn: env::var("STUBBORN").is_ok(),
        keeps_loan: env::var("KEEPS_LOAN").is_ok(),

        film: packets(&fs::read(folder.join("film.h264")).unwrap()),
        folder: folder.clone(),
        loan: times(&env::var("LOAN").unwrap_or_default()),
        purpose: purpose.into(),
        song: song::packets(&fs::read(folder.join("song.aac")).unwrap_or_default()),
        speeches: times(speeches).into(),
        spoken,
        taps: times(&env::var("TAPS").unwrap_or_default()).into(),
        times: times(&env::var("SONG").unwrap()).chunks(2).map(|part| [part[0], part[1]]).collect(),
    };
    if env::var("OUR_SETTINGS").is_ok() {
        // Ten shades of gray
        let mut film = h264::Film::default();
        let pictures = (0..10).map(|shade| (PICTURE, film.picture(&vec![[20 * shade, 128, 128]; WIDTH * HEIGHT]).0));
        media.film = [(SETTINGS, h264::settings())].into_iter().chain(pictures).collect();
    }
    let cut = env::var("WIFI").ok().map(|seconds| times(&seconds)[0]);
    let times = times(&env::var("IPHONE").unwrap());
    let mut settings = Settings {
        has_full_access: env::var("FULL_ACCESS").is_ok(),
        stamps: PathBuf::from(env::var("DONGLE_PAGE").unwrap_or_default()).join("stamps"),
        ..Settings::default()
    };

    let mut session = session();
    let port = session.calls.local_addr().unwrap().port();
    networks::use_addresses_at_once();
    let cable: File;
    if let Ok(name) = env::var("CABLE") {
        cable = File::options().read(true).write(true).custom_flags(linux::NONBLOCK).open(name).unwrap();
    } else {
        let (car, _) = UnixListener::bind(folder.join("cable")).unwrap().accept().unwrap();
        car.set_nonblocking(true).unwrap();
        cable = OwnedFd::from(car).into();
    }
    let mut turn = Turn::new(cable, ID, false);
    let mut visits = None;

    loop {
        session.work(|_| vec![8; 64], || {
            let (car, claims) = turn.car()?;
            Some(plist::write(&description::tell(
                car, claims, DEVICE, DEVICE, ID, &[(120, b"icon".into())], settings.has_full_access)))
        });
        if let Err(error) = turn.work(&mut session, &mut settings) {
            println!("the car's turn ends: {error}");
            println!("the next one begins with the chip's proof: {}", turn.next_with_proof());
            break;
        }
        for message in session.messages() {
            if let Next::Send(answer) = phone::answer(&message, [0; 6], &turn.offer(), &[], <[u8]>::to_vec) {
                session.send(&answer);
            }
        }

        if visits.is_none() && turn.car().is_some() {
            let (media, start, times) = (media.clone(), Instant::now(), times.clone());
            visits = Some(thread::spawn(move || {
                for (number, visit) in times.chunks(2).enumerate() {
                    thread::sleep((start + visit[0]).saturating_duration_since(Instant::now()));
                    println!("the iPhone comes");
                    let mut iphone = Iphone::come(port, media.clone());
                    let end = visit.get(1).map(|time| start + *time);
                    while iphone.work() {
                        if end.is_some_and(|end| end <= Instant::now()) {
                            if let Some(cut) = cut {
                                switch_wifi("down");
                                thread::sleep(cut);
                                switch_wifi("up");
                            } else {
                                iphone.ask("TEARDOWN /1", &Value::Nothing);
                            }
                            break;
                        }
                        thread::sleep(PAUSE);
                    }

                    let heard = map([
                        ("commands", iphone.heard.into()),
                        ("info", iphone.info),
                        ("messages", iphone.inside.heard.into()),
                    ]);
                    fs::write(iphone.media.folder.join(format!("iphone-{number}")), plist::write(&heard)).unwrap();
                }
            }));
        }

        let mut waits = Waits::default();
        session.wait(&mut waits);
        turn.wait(&mut waits);
        waits.wait();
    }

    println!("{}", timings::line().unwrap());
    drop(session);
    // No iPhone came to a car that refused before it told about itself
    if let Some(visits) = visits {
        visits.join().unwrap();
    }
}
