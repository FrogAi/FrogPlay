//! The CarPlay session with the car, where we're its iPhone: one request after the other, first those that open it, and
//! then all that the real iPhone has for the car, in the iPhone's order.

use std::collections::VecDeque;
use std::io;
use std::net::{Ipv6Addr, SocketAddrV6, UdpSocket};
use std::time::{Duration, Instant};

use crate::clock;
use crate::display::Display;
use crate::line::{self, Line};
use crate::linux::{self, Waits};
use crate::modes::{self, Modes, SCREEN};
use crate::names::{IPHONE, IPHONE_MODEL, IPHONE_SYSTEM, IPHONE_VERSION};
use crate::page::{Order, Page};
use crate::plist::{self, Value, map};
use crate::random;
use crate::requests::{self, PLIST, Request};
use crate::screen;
use crate::settings::Settings;
use crate::sign_in::{Asking, SESSION_KEY};
use crate::speaker::{Speaker, Stream, Wish};
use crate::streams::{MAIN, OVER};
use crate::timings;
use crate::touchpad::{self, Hand, Touchpad};
use crate::wireless;

// How often the car hears from us, as an iPhone does it. Three other cars hung up half a minute after the last request
const FEEDBACK_PAUSE: Duration = Duration::from_secs(2);
// How long an answer may take (chosen). CatPlay has 10 s, but a car that needs 11 for a sound shouldn't lose more than
// that sound
const LIMIT: Duration = Duration::from_secs(15);

// How long a stream of the car's for sound stays when the iPhone has nothing for it: the Lexus still plays the end of
// what it got, and takes half a second for a new one (chosen). The main one goes with the sound itself
const REST: Duration = Duration::from_secs(1);

// How long the iPhone gets to give up its screen (chosen). A real one took 0.04 s
const SCREEN_LIMIT: Duration = Duration::from_secs(1);

// What the original software asked the Lexus for, in milliseconds
const LATENCY: i64 = 25;
const PICTURES: i64 = 110;

// From how many milliseconds on what comes may not be the answer to a press or a step anymore (chosen)
const ANSWERED: f64 = 2000.0;

const OK: &str = "RTSP/1.0 200 OK";

/// What the real iPhone has for the car
#[derive(Debug, PartialEq)]
pub enum Said {
    /// To the last command that the car wanted an answer to
    Answer(Vec<u8>),
    /// A property list
    Command(Vec<u8>),
    Gone,
    /// Whether it has a stream for its screen now
    Screen(bool),
    /// What it plays now where a car has one stream of that kind
    Sound(i64, Option<Wish>),
}

// What the car is asked, or given for an answer, when its turn comes
enum Task {
    Answer(Vec<u8>),
    CloseScreen,
    CloseSound(i64),
    Command(Vec<u8>),
    Feedback,
    Info,
    // Who has the screen and the sound
    Modes(Vec<u8>),
    OpenScreen(i64),
    // With the one that the microphone's sound comes to
    OpenSound(Stream, UdpSocket),
    Proof(Asking),
    Record,
    Setup(Value),
}

// Our page, in place of what the iPhone shows
struct Shown {
    // What the iPhone said for the car's own screen, which our icon stands for
    menu: Vec<u8>,
    page: Page,
    stage: Stage,
}

#[derive(PartialEq)]
enum Stage {
    // The iPhone has been asked for its screen, and has until then
    Asked(Instant),
    // The iPhone has it for a while, such as for Siri, and gives it back
    Covered,
    // The iPhone gets it back, and the page stays until it shows something
    Left,
    Open,
}

pub struct Session {
    // Whether the iPhone has the sound, as it said last
    has_sound: bool,
    // Whether a command of the car's still has to get its answer. Until then the ones behind it wait
    is_deciding: bool,
    // Whether the car has a stream for the screen, once all tasks are done
    is_shown: bool,
    // Whether the iPhone has its screen for good, as it said last
    keeps_screen: bool,

    // Of the latest request
    number: u32,

    // The request that's under way, and since when
    asked: Option<(Task, Instant)>,
    car: SocketAddrV6,
    clock: UdpSocket,
    description: Option<Value>,
    // The one that our iPhone has as a device
    device: String,
    display: Option<Display>,
    events: Option<Line>,
    feedback: Option<Instant>,
    // New settings for the pictures, which wait for a new stream to the car
    held: Option<Vec<u8>>,
    key: [u8; SESSION_KEY],
    line: Line,
    modes: Modes,
    page: Option<Shown>,
    // What the next picture answers, and from when that is: something that was done while the screen stood still
    pressed: Option<(&'static str, u64)>,
    // The car's streams for sound, the main one and the one that plays over it, and until when each stays without any
    rests: [Option<Instant>; 2],
    // The name of the buttons for songs in this session
    song: Option<String>,
    speakers: [Option<Speaker>; 2],
    tasks: VecDeque<Task>,
    touchpad: Option<Touchpad>,
}

impl Session {
    /// With the `car` where its CarPlay is, from `here`. `with_proof` is the way in where the car's chip has to sign
    /// something first, and without it the key is zeros
    pub fn new(car: SocketAddrV6, here: SocketAddrV6, device: &str, with_proof: bool) -> io::Result<Self> {
        let clock = UdpSocket::bind(here)?;
        clock.set_nonblocking(true)?;

        let mut session = Self {
            has_sound: false,
            is_deciding: false,
            is_shown: false,
            keeps_screen: false,

            number: 0,

            asked: None,
            car,
            clock,
            description: None,
            device: device.into(),
            display: None,
            events: None,
            feedback: None,
            held: None,
            key: [0; SESSION_KEY],
            line: line::call(car)?,
            modes: Modes::new(&Value::Nothing),
            page: None,
            pressed: None,
            rests: [None, None],
            song: None,
            speakers: [None, None],
            tasks: VecDeque::new(),
            touchpad: None,
        };
        if with_proof {
            session.key = random::bytes();
            session.tasks.push_back(Task::Proof(Asking::new()));
        } else {
            let setup = session.setup(vec![("et", 1.into())]);
            session.tasks.push_back(Task::Setup(setup));
        }
        // So that `wait` has something to wait for
        session.go_on();

        Ok(session)
    }

    /// What the car says about itself, once it has, and what it has a hold on now
    pub fn car(&self) -> Option<(&Value, &[Value])> {
        Some((self.description.as_ref()?, &self.modes.claims))
    }

    /// Whether the car has taken all that CarPlay begins with
    pub fn has_begun(&self) -> bool {
        self.feedback.is_some()
    }

    /// Whether the car takes us for its iPhone
    pub fn is_open(&self) -> bool {
        self.events.is_some()
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.clock);
        self.line.wait(waits);
        if let Some((_, asked)) = &self.asked {
            waits.until(*asked + LIMIT);
        }
        if let Some(display) = &self.display {
            display.wait(waits);
        }
        if let Some(events) = &self.events {
            events.wait(waits);
        }
        if let Some(due) = self.feedback {
            waits.until(due);
        }
        if let Some(shown) = &self.page {
            if let Stage::Asked(limit) = shown.stage {
                waits.until(limit);
            }
            if shown.is_busy() {
                waits.until(Instant::now());
            }
        }
        for due in self.rests.iter().flatten() {
            waits.until(*due);
        }
        for speaker in self.speakers.iter().flatten() {
            speaker.wait(waits);
        }
    }

    /// Does all that can be done without waiting: what `iphone` says goes to the car, and what the car says to it
    pub fn work(&mut self, iphone: &mut wireless::Session, settings: &mut Settings) -> io::Result<()> {
        // It takes a while, so it's one step in each turn, and what the iPhone and the car wait for has gone out before
        if let Some(shown) = &mut self.page && shown.is_busy() {
            shown.page.work(settings);
        }

        let now = Instant::now();
        clock::serve(&self.clock);
        for said in iphone.said() {
            self.take(said, iphone);
        }
        if let Some(shown) = self.page.take_if(|shown| matches!(shown.stage, Stage::Asked(limit) if limit <= now)) {
            println!("the iPhone keeps its screen");
            iphone.tell(&modes::ask_for_screen(false), false);
            self.tasks.push_back(Task::Command(shown.menu));
        }

        // A car that hangs up may have said why right before
        loop {
            while let Some(answer) = requests::take(&mut self.line.received)? {
                self.answered(&answer)?;
            }
            if !self.line.read()? {
                break;
            }
        }
        if self.asked.as_ref().is_some_and(|(_, asked)| *asked + LIMIT <= now) {
            return Err(io::Error::other("the car didn't answer in time"));
        }
        if let Some(due) = self.feedback && due <= now {
            self.tasks.push_back(Task::Feedback);
            self.feedback = Some(now + FEEDBACK_PAUSE);
        }

        for kind in [MAIN, OVER] {
            if self.rests[place(kind)].is_some_and(|due| due <= now) {
                self.turn_sound(kind, None);
            }
            // One that's about to be closed has nothing to do with what the iPhone plays now
            let iphone = self.coming(kind).is_none().then_some(&mut *iphone);
            if let Some(speaker) = &mut self.speakers[place(kind)] {
                speaker.work(iphone);
            }
        }
        self.go_on();
        while self.hear(iphone, settings)? {
            self.go_on();
        }
        self.show(iphone, settings)?;
        self.go_on();

        self.line.write()?;
        if let Some(events) = &mut self.events {
            events.write()?;
        }

        Ok(())
    }

    fn answered(&mut self, answer: &Request) -> io::Result<()> {
        let Some((task, asked)) = self.asked.take() else {
            return Err(io::Error::other("the car answered what nobody asked"));
        };
        let what = match task {
            Task::CloseScreen | Task::CloseSound(_) => "car closes",
            Task::OpenScreen(_) => "car opens screen",
            Task::OpenSound(..) => "car opens sound",
            _ => "car answers",
        };
        timings::since(what, asked);
        if answer.path != "200" {
            println!("the car answers {}", answer.path);
            // Without these the session goes on. An iPhone can say things that a car doesn't know
            if matches!(
                task, Task::CloseScreen | Task::CloseSound(_) | Task::Command(_) | Task::Feedback
                    | Task::Modes(_) | Task::OpenSound(..)) {
                return Ok(());
            }
            return Err(io::Error::other("the car refuses CarPlay"));
        }

        self.done(task, &answer.body).ok_or_else(|| io::Error::other("the car's answer lacks something"))?
    }

    // What the tasks make of the car's stream for sound of that kind, unless they leave it as it is
    fn coming(&self, kind: i64) -> Option<Option<&Stream>> {
        let asked = self.asked.iter().map(|(task, _)| task);

        asked.chain(&self.tasks).rev().find_map(|task| match task {
            Task::CloseSound(closed) if *closed == kind => Some(None),
            Task::OpenSound(stream, _) if stream.kind == kind => Some(Some(stream)),
            _ => None,
        })
    }

    // While no iPhone is there to say it
    fn decide(&mut self) {
        let state = self.modes.state();

        self.tell_modes();
        self.tasks.push_back(Task::Answer(plist::write(&map([("params", state), ("status", 0.into())]))));
    }

    // Goes on from what the car's answer to a task has. Nothing is for one that isn't whole
    fn done(&mut self, task: Task, answer: &[u8]) -> Option<io::Result<()>> {
        let port = |said: &Value, name| u16::try_from(said.get(name)?.number()?).ok();
        let stream = || port(plist::read(answer)?.get("streams")?.list().first()?, "dataPort");
        let mut there = self.car;

        match task {
            Task::Info => {
                let said = plist::read(answer)?;
                self.modes = Modes::new(&said);
                self.song = touchpad::name(&said, touchpad::SONG);
                self.touchpad = Touchpad::of(&said);
                self.tasks.push_back(Task::Record);
                self.tell_modes();
                // From here on the car needs no Bluetooth for our iPhone
                if let Some(car) = said.get("bluetoothIDs").and_then(|devices| devices.list().first()) {
                    self.tell("disableBluetooth", map([("deviceID", car.clone())]));
                }
                self.description = Some(said);
            }
            Task::OpenScreen(number) => {
                there.set_port(stream()?);
                let wants_state = self.description.as_ref()?.get("keepAliveSendStatsAsBody") == Some(&true.into());
                match Display::new(there, self.key, number, wants_state) {
                    Ok(display) => self.display = Some(display),
                    Err(error) => return Some(Err(error)),
                }
            }
            Task::OpenSound(wanted, socket) => {
                there.set_port(stream()?);
                let place = place(wanted.kind);
                self.speakers[place] = Some(Speaker::new(there, wanted, socket));
            }
            Task::Proof(asking) => {
                let start: [u8; 16] = random::bytes();
                let setup = self.setup(vec![
                    ("eiv", Value::Data(start.into())),
                    ("ekey", Value::Data(asking.wrap(answer, self.key)?)),
                    ("et", 16.into()),
                ]);
                self.tasks.push_front(Task::Setup(setup));
            }
            Task::Record => self.feedback = Some(Instant::now() + FEEDBACK_PAUSE),
            Task::Setup(_) => {
                there.set_port(port(&plist::read(answer)?, "eventPort")?);
                match line::call(there) {
                    Ok(events) => self.events = Some(events),
                    Err(error) => return Some(Err(error)),
                }
                self.tasks.push_back(Task::Info);
            }
            Task::Answer(_) | Task::CloseScreen | Task::CloseSound(_) | Task::Command(_) | Task::Feedback
                | Task::Modes(_) => {}
        }

        Some(Ok(()))
    }

    // Asks what's next, unless something is under way
    fn go_on(&mut self) {
        while let Some(task) = self.next() {
            let (what, kind, body) = match &task {
                Task::Answer(body) => {
                    self.is_deciding = false;
                    if let Some(events) = &mut self.events {
                        events.send(&requests::write(OK, &[("Content-Type", PLIST)], body));
                    }
                    continue;
                }
                // Only behind a whole picture
                Task::CloseScreen if self.display.as_ref().is_some_and(|display| !display.is_free()) => {
                    self.tasks.push_front(task);
                    break;
                }
                Task::CloseScreen => {
                    self.display = None;
                    ("TEARDOWN /", PLIST, plist::write(&self.stream(vec![])))
                }
                Task::CloseSound(kind) => {
                    // The car may never have opened it
                    if self.speakers[place(*kind)].take().is_none() {
                        continue;
                    }
                    ("TEARDOWN /", PLIST, plist::write(&streams(map([("type", (*kind).into())]))))
                }
                Task::Command(command) | Task::Modes(command) => ("POST /command", PLIST, command.clone()),
                Task::Feedback => ("POST /feedback", PLIST, vec![]),
                Task::Info => ("GET /info", PLIST, plist::write(&map([]))),
                Task::OpenScreen(number) => {
                    let stream = self.stream(vec![
                        ("latencyMs", LATENCY.into()),
                        ("streamConnectionID", (*number).into()),
                    ]);
                    ("SETUP /", PLIST, plist::write(&stream))
                }
                Task::OpenSound(stream, socket) => {
                    ("SETUP /", PLIST, plist::write(&streams(stream.wanted(socket))))
                }
                Task::Proof(asking) => ("POST /auth-setup", "application/octet-stream", asking.message()),
                Task::Record => ("RECORD /", PLIST, vec![]),
                Task::Setup(setup) => ("SETUP /setup", PLIST, plist::write(setup)),
            };

            let number = self.number.to_string();
            let agent = format!("AirPlay/{IPHONE_VERSION}");
            let said = [("CSeq", number.as_str()), ("Content-Type", kind), ("User-Agent", &agent)];
            self.line.send(&requests::write(&format!("{what} RTSP/1.0"), &said, &body));
            self.number += 1;
            self.asked = Some((task, Instant::now()));
        }
    }

    // Takes the next command of the car's, and says whether there was one
    fn hear(&mut self, iphone: &mut wireless::Session, settings: &mut Settings) -> io::Result<bool> {
        let Some(events) = &mut self.events else {
            return Ok(false);
        };
        while events.read()? {}
        if self.is_deciding {
            return Ok(false);
        }
        let Some(asked) = requests::take(&mut events.received)? else {
            return Ok(false);
        };

        let command = plist::read(&asked.body).unwrap_or(Value::Nothing);
        let kind = command.get("type").and_then(Value::text).unwrap_or_default();
        let mut is_for_page = false;
        let mut order = None;
        match kind {
            "changeModes" => {
                println!("the car says changeModes: {:?}", command.get("params"));
                let wanted = command.get("params").unwrap_or(&Value::Nothing);
                self.modes.change(wanted);
                if modes::wants_screen(wanted) && self.page.is_some() {
                    // With our own hold on it, the iPhone wouldn't get it back from the car
                    self.leave_page(iphone);
                    self.page = None;
                    self.turn_screen(false);
                }
                self.is_deciding = true;
                if !iphone.tell(&asked.body, true) {
                    self.decide();
                }
                return Ok(true);
            }
            // There are many of these. What's let go goes to the iPhone too, which may have heard of the press
            "hidSendReport" => {
                if let Some(control) = command.get("uuid").and_then(Value::text)
                    && let Some(Value::Data(report)) = command.get("hidReport") {
                    let is_pressed = report.first() != Some(&0);
                    let mut is_button = false;
                    if self.song.as_deref() == Some(control) {
                        is_button = is_pressed;
                        // Only the car shows whether its wheel's buttons are these, and say it again while they're held
                        println!("the car's buttons for songs: {report:?}");
                        if is_pressed && report != &[touchpad::PLAY] {
                            iphone.end_song();
                        }
                    }
                    if let Some(touchpad) = &mut self.touchpad {
                        let hand = touchpad.hear(control, report);
                        if let Some(hand) = &hand {
                            println!("touchpad: {hand:?}");
                        }
                        if matches!(hand, Some(Hand::Back | Hand::Press)) {
                            is_button = true;
                            // One that still waits has changed nothing
                            self.pressed = None;
                        }
                        if let Some(Shown { page, stage: Stage::Left | Stage::Open, .. }) = &mut self.page {
                            is_for_page = touchpad.is(control) && is_pressed;
                            order = hand.and_then(|hand| page.hear(hand, settings));
                            // The page has answered it
                            touchpad.stepped = None;
                        } else if hand == Some(Hand::Press) {
                            iphone.may_end_song();
                        }
                    }
                    if is_button && self.display.as_ref().is_some_and(Display::is_still) {
                        self.pressed = self.pressed.or(Some(("press", clock::now())));
                    }
                }
            }
            "requestUI" => {
                println!("the car says requestUI");
                self.modes.let_go(SCREEN);
            }
            // An iPhone that comes later gets it with the description
            "setLimitedUI" | "setNightMode" => {
                println!("the car says {kind}: {:?}", command.get("params"));
                if let Some(Value::Map(said)) = &mut self.description
                    && let Some(Value::Map(new)) = command.get("params") {
                    said.extend(new.clone());
                }
            }
            _ => println!("the car says {kind}"),
        }
        events.send(&requests::write(OK, &[], &[]));
        if !is_for_page && (kind != "setLimitedUI" || !settings.has_full_access) {
            iphone.tell(&asked.body, false);
        }
        if let Some(order) = order {
            self.obey(order, iphone, settings);
        }

        Ok(true)
    }

    // The iPhone gets its screen back
    fn leave_page(&mut self, iphone: &mut wireless::Session) {
        if let Some(shown) = &mut self.page && shown.stage != Stage::Left {
            iphone.tell(&modes::ask_for_screen(false), false);
            shown.stage = Stage::Left;
        }
    }

    // An answer doesn't wait for the car's, since the car may leave us without one until it has ours
    fn next(&mut self) -> Option<Task> {
        if self.asked.is_none() {
            return self.tasks.pop_front();
        }

        self.tasks.remove(self.tasks.iter().position(|task| matches!(task, Task::Answer(_)))?)
    }

    // What comes of the page
    fn obey(&mut self, order: Order, iphone: &mut wireless::Session, settings: &Settings) {
        match order {
            // The Lexus shows CarPlay with the same two
            Order::Leave => {
                self.leave_page(iphone);
                iphone.tell(&plist::write(&map([("type", "requestUI".into())])), false);
            }
            Order::Limit => {
                let limit = self.description.as_ref().and_then(|said| said.get("limitedUI"));
                let is_limited = !settings.has_full_access && limit == Some(&true.into());
                let params = map([("limitedUI", is_limited.into())]);
                println!("the iPhone hears that the car limits it: {is_limited}");
                iphone.tell(&plist::write(&map([("params", params), ("type", "setLimitedUI".into())])), false);
            }
            Order::Menu => {
                self.leave_page(iphone);
                if let Some(shown) = &self.page {
                    self.tasks.push_back(Task::Command(shown.menu.clone()));
                }
            }
            // As the iPhone says it
            Order::Vibrate => {
                if let Some(touchpad) = &self.touchpad {
                    let name = touchpad.name.as_str().into();
                    self.tell("performHapticFeedback", map([("hapticFeedbackType", 1.into()), ("uuid", name)]));
                }
            }
        }
    }

    // Our first request, but for the proof. We offer nothing beyond the usual, and the Lexus never agreed to any of it
    fn setup(&self, more: Vec<(&'static str, Value)>) -> Value {
        let mut said = map([
            ("deviceID", self.device.as_str().into()),
            ("features", vec![].into()),
            ("macAddress", self.device.as_str().into()),
            ("model", IPHONE_MODEL.into()),
            ("name", IPHONE.into()),
            ("osBuildVersion", IPHONE_SYSTEM.into()),
            ("sessionUUID", random::uuid().as_str().into()),
            ("sourceVersion", IPHONE_VERSION.into()),
            ("timingPort", i64::from(self.clock.local_addr().unwrap().port()).into()),
        ]);
        if let Value::Map(said) = &mut said {
            said.extend(more.into_iter().map(|(name, value)| (name.into(), value)));
        }

        said
    }

    // The iPhone's pictures go on for as long as the car takes them. One that it doesn't take yet waits at the iPhone
    fn show(&mut self, iphone: &mut wireless::Session, settings: &mut Settings) -> io::Result<()> {
        let is_closing = self.tasks.iter().any(|task| matches!(task, Task::CloseScreen));
        let Some(mut display) = self.display.take() else {
            return Ok(());
        };

        if is_closing {
            // The car may be quicker to close it
            match display.work() {
                Ok(()) => self.display = Some(display),
                Err(error) => println!("the car closed its screen first: {error}"),
            }
            return Ok(());
        }

        display.work()?;
        while display.is_free() && let Some(packet) = self.held.take().or_else(|| match &mut self.page {
            Some(Shown { page, stage: Stage::Left | Stage::Open, .. }) => page.packet(display.time),
            _ => iphone.picture(),
        }) {
            settings.started.get_or_insert_with(linux::seconds);
            if !display.send(&packet) {
                self.held = Some(packet);
                self.turn_screen(false);
                self.turn_screen(true);
                break;
            }
            display.work()?;
            if screen::time(&packet).is_some() && let Some((what, since)) = self.pressed.take() {
                answered(what, since);
            }
        }
        self.display = Some(display);

        Ok(())
    }

    fn stage(&self) -> Option<&Stage> {
        self.page.as_ref().map(|shown| &shown.stage)
    }

    // What a request about the screen's stream says
    fn stream(&self, more: Vec<(&'static str, Value)>) -> Value {
        let display = self.description.as_ref().and_then(|said| said.get("displays")?.list().first()?.get("uuid"));
        let mut stream = map([("type", PICTURES.into()), ("uuid", display.cloned().unwrap_or(Value::Nothing))]);
        if let Value::Map(stream) = &mut stream {
            stream.extend(more.into_iter().map(|(name, value)| (name.into(), value)));
        }

        streams(stream)
    }

    fn take(&mut self, said: Said, iphone: &mut wireless::Session) {
        match said {
            Said::Answer(body) => {
                // It gets to the car before what still waits, and of that only the newest holds then
                let mut waiting = self.tasks.iter().filter(|task| matches!(task, Task::Modes(_))).count();
                self.tasks.retain(|task| {
                    let is_modes = matches!(task, Task::Modes(_));
                    waiting -= usize::from(is_modes);
                    !is_modes || waiting == 0
                });
                self.tasks.push_back(Task::Answer(self.told(body)));
            }
            Said::Command(body) => {
                let command = plist::read(&body).unwrap_or(Value::Nothing);
                let kind = command.get("type").and_then(Value::text);
                // It does this for each step that leads somewhere
                if kind == Some("performHapticFeedback") {
                    println!("the iPhone vibrates");
                    if let Some(stepped) = self.touchpad.as_mut().and_then(|touchpad| touchpad.stepped.take()) {
                        answered("vibration", stepped);
                        if self.display.as_ref().is_some_and(Display::is_still) {
                            // The same as for a button
                            self.pressed = Some(("swipe", stepped));
                        }
                    }
                }
                if kind == Some("requestUI") && self.touchpad.is_some() {
                    println!("our icon was pressed");
                    iphone.tell(&modes::ask_for_screen(true), false);
                    let page = Page::new(iphone.name());
                    self.page = Some(Shown { menu: body, page, stage: Stage::Asked(Instant::now() + SCREEN_LIMIT) });
                    return;
                }
                let Some([keeps_screen, has_sound]) = modes::has(&command) else {
                    self.tasks.push_back(Task::Command(body));
                    return;
                };
                self.has_sound = has_sound;
                self.keeps_screen = keeps_screen;
                // Then it doesn't come back to our page
                if keeps_screen && self.stage() == Some(&Stage::Covered) {
                    self.page = None;
                }
                if !has_sound && self.rests[place(MAIN)].is_some() {
                    self.turn_sound(MAIN, None);
                }
                self.tasks.push_back(Task::Modes(self.told(body)));
            }
            Said::Gone => {
                self.held = None;
                self.page = None;
                self.turn_screen(false);
                self.turn_sound(MAIN, None);
                self.turn_sound(OVER, None);
                self.modes.reset();
                if self.is_deciding && !self.tasks.iter().any(|task| matches!(task, Task::Answer(_))) {
                    self.decide();
                } else {
                    self.tell_modes();
                }
            }
            // It comes twice, once the stream has ended and once the iPhone has closed it
            Said::Screen(false) if matches!(self.stage(), Some(Stage::Left | Stage::Open)) => {}
            Said::Screen(is_on) => {
                self.held = None;
                if is_on && (self.keeps_screen || self.stage() == Some(&Stage::Left)) {
                    self.leave_page(iphone);
                    self.page = None;
                } else if let Some(shown) = &mut self.page {
                    if is_on {
                        shown.page.start_over();
                        shown.stage = Stage::Covered;
                    } else {
                        // Our page comes in the place of what the iPhone showed
                        shown.stage = Stage::Open;
                    }
                }
                self.turn_screen(is_on || self.page.is_some());
            }
            Said::Sound(MAIN, None) if !self.has_sound => self.turn_sound(MAIN, None),
            Said::Sound(kind, None) => self.rests[place(kind)] = Some(Instant::now() + REST),
            Said::Sound(kind, Some(wish)) => {
                let stream = self.description.as_ref().and_then(|car| Stream::new(car, kind, &wish));
                if stream.is_none() {
                    println!("the car has no sound of kind {kind} for {}", wish.purpose);
                }
                self.turn_sound(kind, stream);
            }
        }
    }

    fn tell(&mut self, kind: &str, params: Value) {
        self.tasks.push_back(Task::Command(plist::write(&map([("params", params), ("type", kind.into())]))));
    }

    fn tell_modes(&mut self) {
        let modes = plist::write(&map([("params", self.modes.state()), ("type", "modesChanged".into())]));
        self.tasks.push_back(Task::Modes(modes));
    }

    // What the car gets to hear of something that the iPhone says
    fn told(&self, said: Vec<u8>) -> Vec<u8> {
        if self.page.is_none() {
            return said;
        }

        modes::hide_page(&said).unwrap_or(said)
    }

    // A stream stays when something else comes in it: until the next one is open, the Lexus shows its own menu
    fn turn_screen(&mut self, is_on: bool) {
        if is_on == self.is_shown {
            return;
        }
        if is_on {
            self.tasks.push_back(Task::OpenScreen(i64::from_ne_bytes(random::bytes())));
        } else {
            self.tasks.push_back(Task::CloseScreen);
        }
        self.is_shown = is_on;
    }

    fn turn_sound(&mut self, kind: i64, wanted: Option<Stream>) {
        self.rests[place(kind)] = None;

        let there = self.speakers[place(kind)].as_ref().map(|speaker| &speaker.stream);
        let there = self.coming(kind).unwrap_or(there);
        if there == wanted.as_ref() {
            return;
        }
        if there.is_some() {
            self.tasks.push_back(Task::CloseSound(kind));
        }
        if let Some(stream) = wanted {
            let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).unwrap();
            socket.set_nonblocking(true).unwrap();
            self.tasks.push_back(Task::OpenSound(stream, socket));
        }
    }
}

impl Shown {
    // Our page gets ready while the iPhone still gives up its screen, and rests while something is over it
    fn is_busy(&self) -> bool {
        self.stage != Stage::Covered && self.page.is_busy()
    }
}

// Notes how long an answer took. One that comes late may be the answer to something else, so only its line tells
fn answered(what: &'static str, since: u64) {
    let took = clock::milliseconds((clock::now() - since) as i64);
    if took < ANSWERED {
        timings::watch(what, took);
    } else {
        println!("late or something else: {what} {took:.0}");
    }
}

// Where the car's stream for sound of that kind is among the speakers
fn place(kind: i64) -> usize {
    (kind - MAIN) as usize
}

fn streams(stream: Value) -> Value {
    map([("streams", vec![stream].into())])
}
