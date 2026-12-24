//! How the car gets to our CarPlay: we say on its network that an iPhone is there, it says where its own CarPlay is,
//! and asks us to come to it.

use std::io;
use std::net::{Ipv6Addr, SocketAddr, SocketAddrV6, TcpListener, UdpSocket};
use std::time::{Duration, Instant};

use crate::line::{self, Line};
use crate::linux::{self, Waits};
use crate::names::{self, EVERYONE_THERE, IPHONE_PORT, IPHONE_VERSION};
use crate::requests;

// How often everyone hears our names until the car has asked, as CatPlay does it
const SAY_PAUSE: Duration = Duration::from_secs(1);
// How long to wait before the car's CarPlay is asked for again: from one to the other, twice as long each time
// (chosen)
const LOOK_PAUSES: [Duration; 2] = [Duration::from_millis(250), Duration::from_secs(2)];

pub struct Invite {
    is_asked: bool,

    callers: Vec<Line>,
    calls: TcpListener,
    car: Option<SocketAddrV6>,
    everyone: SocketAddrV6,
    look: Instant,
    look_pause: Duration,
    names: UdpSocket,
    records: Vec<u8>,
    say: Instant,
}

impl Invite {
    /// On the network with that `number`, where our address is `here`. `device` is the one that our iPhone has as a
    /// device. It fails when the car has just left
    pub fn new(number: u32, here: Ipv6Addr, device: &str) -> io::Result<Self> {
        let (everyone, port) = EVERYONE_THERE;
        let place = SocketAddrV6::new(everyone, port, 0, number);
        let names = UdpSocket::bind(place)?;
        names.join_multicast_v6(&everyone, number)?;
        names.set_multicast_loop_v6(false)?;
        names.set_nonblocking(true)?;
        linux::go_far(&names);

        let now = Instant::now();
        Ok(Self {
            is_asked: false,

            callers: vec![],
            calls: line::listener(SocketAddrV6::new(here, IPHONE_PORT, 0, number))?,
            car: None,
            everyone: place,
            look: now,
            look_pause: LOOK_PAUSES[0],
            names,
            records: names::iphone_records(here, device),
            say: now,
        })
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.calls);
        waits.readable(&self.names);
        for caller in &self.callers {
            caller.wait(waits);
        }
        if !self.is_asked {
            waits.until(self.say);
        }
        if self.car.is_none() {
            waits.until(self.look);
        }
    }

    /// Does all that can be done without waiting, and says where the car's CarPlay is, once it wants us there
    pub fn work(&mut self) -> Option<SocketAddrV6> {
        let now = Instant::now();
        while let Some((message, from)) = linux::received(&self.names) {
            if names::asked(&message, &names::iphone()).is_some() {
                linux::send(&self.names, &self.records, self.everyone);
            } else if let Some(port) = names::car_port(&message) && let SocketAddr::V6(mut from) = from {
                from.set_port(port);
                if self.car.replace(from).is_none() {
                    println!("the car's CarPlay is there");
                }
            }
        }

        if !self.is_asked && self.say <= now {
            linux::send(&self.names, &self.records, self.everyone);
            self.say = now + SAY_PAUSE;
        }
        if self.car.is_none() && self.look <= now {
            linux::send(&self.names, &names::car_wanted(), self.everyone);
            self.look = now + self.look_pause;
            self.look_pause = LOOK_PAUSES[1].min(self.look_pause * 2);
        }

        while let Some((caller, _)) = line::called(&self.calls) {
            self.callers.push(Line::new(caller, None));
        }
        self.callers.retain_mut(|caller| match is_invited(caller) {
            Ok(None) => true,
            Ok(Some(is_invited)) => {
                self.is_asked |= is_invited;
                false
            }
            Err(error) => {
                println!("the car left without asking for CarPlay: {error}");
                false
            }
        });

        self.car.filter(|_| self.is_asked)
    }
}

// Whether one that called asks for CarPlay, once all of its question is there. It has its answer then, and nothing more
// follows
fn is_invited(caller: &mut Line) -> io::Result<Option<bool>> {
    while caller.read()? {}
    let Some(asked) = requests::take(&mut caller.received)? else {
        return Ok(None);
    };

    println!("the car asks {}", asked.path);
    if asked.path != "/ctrl-int/1/connect" {
        return Ok(Some(false));
    }
    caller.send(&requests::write("HTTP/1.1 200 OK", &[("Server", &format!("AirTunes/{IPHONE_VERSION}"))], &[]));
    caller.write()?;

    Ok(Some(true))
}
