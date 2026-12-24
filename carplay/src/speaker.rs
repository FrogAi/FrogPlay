//! The car's loudspeakers: the iPhone's music goes on to them unpacked, one packet each time it's due.

use std::io;
use std::net::{Ipv6Addr, SocketAddrV6, UdpSocket};

use crate::clock;
use crate::linux::{self, Waits};
use crate::plist::{Value, map};
use crate::sound::{CHANNELS, RATE};
use crate::wireless::Session;

/// The kind of the car's main sound
pub const KIND: i64 = 100;

// How many samples of each channel a packet has, as CatPlay sends them to cars
const SAMPLES: usize = 352;
// How long they take, in parts of 2^32 of a second
const TIME: u64 = ((SAMPLES as u64) << 32) / RATE as u64;
// So many packets are with the car ahead of time, 73 ms, so that nobody hears when we're late (chosen). CatPlay has
// 100 ms, and the original software 375
const AHEAD: u64 = 10;

pub struct Speaker {
    // Of the next packet
    number: u16,
    time: u32,

    // By our clock, which is the one that the car asks for
    due: u64,

    car: SocketAddrV6,
    socket: UdpSocket,
}

impl Speaker {
    pub fn new(car: SocketAddrV6) -> io::Result<Self> {
        let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))?;
        socket.set_nonblocking(true)?;

        Ok(Self {
            number: 0,
            time: 0,

            due: clock::now() - AHEAD * TIME,

            car,
            socket,
        })
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.until(clock::moment(self.due));
    }

    /// Without music it's silence that goes on
    pub fn work(&mut self, iphone: &mut Session) {
        // After a halt, what the car should have played by now is left out. All that follows would come as late as that
        let late = (clock::now().saturating_sub(self.due) / TIME).saturating_sub(AHEAD);
        self.due += late * TIME;
        self.time = self.time.wrapping_add(late as u32 * SAMPLES as u32);

        while self.due <= clock::now() {
            let samples = iphone.music(SAMPLES).unwrap_or_else(|| vec![0; SAMPLES * CHANNELS]);
            let sound: Vec<_> = samples.into_iter().flat_map(i16::to_be_bytes).collect();
            let head = [&[0x80, KIND as u8], &self.number.to_be_bytes()[..], &self.time.to_be_bytes(), &[0; 4]];
            linux::send(&self.socket, &[&head.concat(), sound.as_slice()].concat(), self.car);
            self.number = self.number.wrapping_add(1);
            self.time = self.time.wrapping_add(SAMPLES as u32);
            self.due += TIME;
        }
    }
}

/// The stream as the original software asks the Lexus for it: 48 kHz, two channels and nothing packed, with 32 ms until
/// it's heard
pub fn wanted() -> Value {
    map([
        ("audioFormat", 0x8000.into()), ("audioLatencyMs", 32.into()), ("audioType", "media".into()),
        ("type", KIND.into())])
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::time::Duration;
    use std::{iter, thread};

    use super::*;
    use crate::wireless::tests::session;

    #[test]
    fn a_halt_leaves_out_what_is_late() {
        let socket = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let SocketAddr::V6(car) = socket.local_addr().unwrap() else {
            panic!();
        };
        let mut iphone = session();
        let mut speaker = Speaker::new(car).unwrap();
        // The time of each packet that the car gets now
        let mut times = || {
            speaker.work(&mut iphone);
            iter::from_fn(|| linux::received(&socket))
                .map(|(packet, _)| u32::from_be_bytes(packet[4..8].try_into().unwrap())).collect::<Vec<_>>()
        };

        let before = times();
        thread::sleep(Duration::from_millis(500));
        let after = times();
        // That was time for 68 of them, which the car goes on by
        assert!(before.len() < 20 && after.len() < 20, "{before:?} {after:?}");
        assert!(after.last().unwrap() - before.last().unwrap() >= 66 * SAMPLES as u32, "{before:?} {after:?}");
    }
}
