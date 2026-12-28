//! The iPhone's clock, which every time in its CarPlay session is by. Both ends ask each other for it over UDP, with
//! AirPlay's own form of a network clock's messages. A time has its seconds in the upper half and the rest, in parts of
//! 2^32, in the lower one.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use crate::linux::{self, Waits};
use crate::timings;

const ANSWER: [u8; 4] = [0x80, 0xd3, 0, 7];
const QUESTION: [u8; 4] = [0x80, 0xd2, 0, 7];
const MESSAGE: usize = 32;
// Where a message has its times: when the question went out, when it came, and when this message went out
const ASKED: usize = 8;
const CAME: usize = 16;
const SENT: usize = 24;
/// The seconds from 1900 to 1970, from RFC 5905. A clock counts from 1900 in these messages and from 1970 in pictures,
/// as UxPlay found with iPhones and CatPlay with cars
pub const TO_1970: u64 = 2_208_988_800 << 32;

// From LIVI: a question each second, and the quickest of the last eight answers is the one that counts
const EACH: Duration = Duration::from_secs(1);
const KEPT: usize = 8;

// Where ours counts from: a minute before it's first asked, since a packet can have come before that (chosen). It goes
// on whatever anyone sets Linux's time to
static START: LazyLock<Instant> = LazyLock::new(|| Instant::now() - Duration::from_secs(60));

pub struct Clock {
    iphone: SocketAddr,
    next: Instant,
    socket: UdpSocket,

    // How long each of the last answers was on its way, and how far the iPhone's clock is ahead by it
    answers: VecDeque<(i64, u64)>,
}

impl Clock {
    /// `iphone` answers at `port`
    pub fn new(iphone: IpAddr, port: u16) -> Self {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        // Linux notes when packets come from the first time on that it's asked
        linux::age(&socket);

        Self { iphone: (iphone, port).into(), next: Instant::now(), socket, answers: VecDeque::new() }
    }

    /// When it was that time in one of the iPhone's pictures, by our clock, once the iPhone has answered
    pub fn here(&self, time: u64) -> Option<u64> {
        let (_, ahead) = self.answers.iter().min()?;

        Some(time.wrapping_sub(*ahead))
    }

    /// Where the iPhone can ask
    pub fn port(&self) -> u16 {
        self.socket.local_addr().unwrap().port()
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.socket);
        waits.until(self.next);
    }

    pub fn work(&mut self) {
        while let Some((message, from)) = linux::received(&self.socket) {
            let came = came(&self.socket);
            if from.ip() != self.iphone.ip() || message.len() != MESSAGE {
                continue;
            }

            if message.starts_with(&QUESTION) {
                answer(&self.socket, &message, came, from);
            } else if message.starts_with(&ANSWER) {
                self.take(&message, said(came));
            }
        }

        if self.next <= Instant::now() {
            self.next = Instant::now() + EACH;
            let question = [&QUESTION, [0; SENT - QUESTION.len()].as_slice(), &said(now()).to_be_bytes()].concat();
            linux::send(&self.socket, &question, self.iphone);
        }
    }

    // The way there and the way back each say how far the iPhone's clock is ahead, one too much and one too little by
    // what that way took. Either clock can have begun anywhere, so the differences go around
    fn take(&mut self, answer: &[u8], came: u64) {
        let there = time(answer, CAME).wrapping_sub(time(answer, ASKED));
        let back = time(answer, SENT).wrapping_sub(came);
        let took = there.wrapping_sub(back) as i64;
        timings::watch("Wi-Fi", milliseconds(took));

        self.answers.push_back((took, there.wrapping_sub((took / 2) as u64)));
        if self.answers.len() > KEPT {
            self.answers.pop_front();
        }
    }
}

/// How long that is
pub fn milliseconds(parts: i64) -> f64 {
    parts as f64 * 1000.0 / (1u64 << 32) as f64
}

/// When it's that time by our clock
pub fn moment(time: u64) -> Instant {
    let parts = u128::from(time) * 1_000_000_000;

    *START + Duration::from_nanos((parts >> 32) as u64)
}

pub fn now() -> u64 {
    fixed(START.elapsed())
}

/// Tells those who ask on `socket` what time it is
pub fn serve(socket: &UdpSocket) {
    while let Some((message, from)) = linux::received(socket) {
        let came = came(socket);
        if message.len() == MESSAGE && message.starts_with(&QUESTION) {
            answer(socket, &message, came, from);
        }
    }
}

fn answer(socket: &UdpSocket, question: &[u8], came: u64, from: SocketAddr) {
    let answer = [0, time(question, SENT), said(came), said(now())].map(u64::to_be_bytes).concat();
    linux::send(socket, &[&ANSWER, &answer[ANSWER.len()..]].concat(), from);
}

// When the packet that was just read came
fn came(socket: &UdpSocket) -> u64 {
    let age = linux::age(socket).map_or(0, fixed);

    now().wrapping_sub(age)
}

fn fixed(time: Duration) -> u64 {
    (time.as_secs() << 32) | ((u64::from(time.subsec_nanos()) << 32) / 1_000_000_000)
}

fn said(time: u64) -> u64 {
    time.wrapping_add(TO_1970)
}

fn time(message: &[u8], place: usize) -> u64 {
    u64::from_be_bytes(message[place..place + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1 << 32;

    fn clocks_differ_by(clock: &Clock, ahead: u64) {
        let off = clock.here(now().wrapping_add(ahead)).unwrap().wrapping_sub(now()) as i64;
        assert!(off.unsigned_abs() < SECOND / 100, "{off}");
    }

    fn pair() -> (Clock, UdpSocket) {
        let iphone = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let clock = Clock::new(Ipv4Addr::LOCALHOST.into(), iphone.local_addr().unwrap().port());

        (clock, iphone)
    }

    #[test]
    fn finds_out_how_far_the_iphone_is_ahead() {
        let (mut clock, _iphone) = pair();
        // One far ahead, and one that's behind
        for ahead in [1_700_000_000 * SECOND, 0u64.wrapping_sub(5 * SECOND)] {
            clock.answers.clear();
            // Slow on the way back, quick, and slow on the way there
            for (there, back) in [(1, 60), (2, 2), (300, 1)] {
                let asked = 7 * SECOND;
                let came = asked + there * SECOND / 1000;
                let times = [0, asked, came.wrapping_add(ahead), (came + SECOND).wrapping_add(ahead)];
                clock.take(&times.map(u64::to_be_bytes).concat(), came + SECOND + back * SECOND / 1000);
            }

            clocks_differ_by(&clock, ahead);
        }
    }

    #[test]
    fn half_a_second_is_500_milliseconds() {
        assert_eq!(milliseconds(-(SECOND as i64) / 2), -500.0);
    }

    #[test]
    fn pictures_count_from_another_year_than_messages() {
        let (mut clock, iphone) = pair();
        clock.work();
        let mut question = [0; MESSAGE];
        let (_, dongle) = iphone.recv_from(&mut question).unwrap();

        let ahead = 90 * SECOND;
        let says = (now() + ahead + 2_208_988_800 * SECOND).to_be_bytes();
        iphone.send_to(&[&ANSWER, [0; 4].as_slice(), &question[SENT..], &says, &says].concat(), dongle).unwrap();
        clock.work();
        clocks_differ_by(&clock, ahead);
    }

    #[test]
    fn questions_get_their_own_time_back() {
        let (mut clock, iphone) = pair();
        clock.work();
        let mut message = [0; MESSAGE];
        let (_, dongle) = iphone.recv_from(&mut message).unwrap();
        assert!(message.starts_with(&[0x80, 0xd2, 0, 7, 0, 0, 0, 0]));

        let before = said(now());
        iphone.send_to(&[&QUESTION, [0; 20].as_slice(), &[1, 2, 3, 4, 5, 6, 7, 8]].concat(), dongle).unwrap();
        clock.work();
        let after = said(now());
        iphone.recv_from(&mut message).unwrap();
        assert!(message.starts_with(&[0x80, 0xd3, 0, 7, 0, 0, 0, 0]));
        assert_eq!(time(&message, ASKED), 0x0102030405060708);
        assert!(before <= time(&message, CAME) && time(&message, CAME) <= time(&message, SENT));
        assert!(time(&message, SENT) <= after);
    }
}
