//! What Rust's library doesn't have of Linux: waiting for several files at once, how old a packet is, calls that nobody
//! waits for, and the sockets of Bluetooth and for news about devices and networks. The numbers are from Linux's
//! include/net/bluetooth and include/uapi.

use std::ffi::{c_int, c_short, c_ulong};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV6, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd};
use std::process::Child;
use std::time::{Duration, Instant, SystemTime};

const READABLE: c_short = 1;
const WRITABLE: c_short = 4;

const ANSWERS_WANTED: (c_int, c_int) = (1, 9);
// How many seconds of silence come before the first question, and how many between questions
const ANSWERS_AFTER: (c_int, c_int) = (6, 4);
const ANSWERS_EVERY: (c_int, c_int) = (6, 5);
const ANSWERS_LIMIT: (c_int, c_int) = (6, 18);
const FURTHEST: (c_int, c_int) = (41, 18);
const L2CAP_OPTIONS: (c_int, c_int) = (6, 1);
const NETWORK: (c_int, c_int) = (1, 25);
const SECURITY: (c_int, c_int) = (274, 4);
const SOCKET_ERROR: (c_int, c_int) = (1, 4);
// SIOCGSTAMPNS_NEW, which gives two numbers of 64 bits on every processor
const ARRIVAL: c_int = 0x8010_8907u32 as c_int;
// SIGTERM
const END: c_int = 15;
// SOCK_CLOEXEC and SOCK_NONBLOCK
const FLAGS: c_int = 0o2000000 | NONBLOCK;
const IN_PROGRESS: i32 = 115;
// SIOCSIFADDR and SIOCSIFNETMASK
const NETWORK_ADDRESS: c_int = 0x8916;
const NETWORK_MASK: c_int = 0x891c;
/// Opens a file that nobody ever waits for
pub const NONBLOCK: c_int = 0o4000;
// SIOCOUTQ
const UNCONFIRMED: c_int = 0x5411;

/// The family that each of Bluetooth's addresses begins with
pub const BLUETOOTH: u8 = 31;
/// The address for management, of every chip there is
pub const MANAGEMENT: [u8; 6] = [BLUETOOTH, 0, 0xff, 0xff, 3, 0];
/// The address for news, about each device or about networks as a whole
pub const NEWS: [u8; 12] = [16, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0];

// The longest address, L2CAP's
const ADDRESS: usize = 14;

pub enum Kind {
    /// In memory, and one packet stays one
    Cable,
    /// TCP over IPv6
    Car,
    Devices,
    Management,
    Networks,
    Radio,
    Serial,
    Services,
}

/// What there is to wait for, from every part of the program
#[derive(Default)]
pub struct Waits {
    files: Vec<Watched>,
    until: Option<Instant>,
}

#[repr(C)]
struct Watched {
    file: c_int,
    wanted: c_short,
    happened: c_short,
}

unsafe extern "C" {
    fn accept4(socket: c_int, address: *mut u8, size: *mut u32, flags: c_int) -> c_int;
    fn bind(socket: c_int, address: *const u8, size: u32) -> c_int;
    fn connect(socket: c_int, address: *const u8, size: u32) -> c_int;
    fn getsockopt(socket: c_int, level: c_int, option: c_int, value: *mut u8, size: *mut u32) -> c_int;
    pub fn ioctl(file: c_int, what: c_int, ...) -> c_int;
    fn kill(process: c_int, signal: c_int) -> c_int;
    fn listen(socket: c_int, waiting: c_int) -> c_int;
    fn poll(files: *mut Watched, count: c_ulong, milliseconds: c_int) -> c_int;
    fn setpriority(kind: c_int, who: c_int, priority: c_int) -> c_int;
    fn setsockopt(socket: c_int, level: c_int, option: c_int, value: *const u8, size: u32) -> c_int;
    fn socket(family: c_int, kind: c_int, protocol: c_int) -> c_int;
}

impl Waits {
    pub fn readable(&mut self, file: &impl AsRawFd) {
        self.files.push(Watched { file: file.as_raw_fd(), wanted: READABLE, happened: 0 });
    }

    pub fn until(&mut self, limit: Instant) {
        self.until = Some(self.until.map_or(limit, |until| until.min(limit)));
    }

    /// Until something can be done with one of the files, or the first limit is over
    pub fn wait(mut self) {
        // Rounded up, so that it's really over then. -1 waits for as long as it takes
        let milliseconds = self.until.map_or(-1, |until| {
            until.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as c_int
        });

        // The entries are all there is, and Linux fills them in
        check(unsafe { poll(self.files.as_mut_ptr(), self.files.len() as c_ulong, milliseconds) });
    }

    pub fn writable(&mut self, file: &impl AsRawFd) {
        self.files.push(Watched { file: file.as_raw_fd(), wanted: WRITABLE, happened: 0 });
    }
}

/// The next one that called, with its address, if there is one
pub fn accepted(socket: &File) -> Option<(File, [u8; ADDRESS])> {
    if !is_readable(socket) {
        return None;
    }

    let mut address = [0; ADDRESS];
    let mut size = ADDRESS as u32;
    // Linux writes no more than `size` says
    let raw = unsafe { accept4(socket.as_raw_fd(), address.as_mut_ptr(), &mut size, FLAGS) };

    // The new file is nobody else's
    (raw >= 0).then(|| (unsafe { File::from_raw_fd(raw) }, address))
}

/// How long ago the last packet that `received` gave came to Linux. It only takes note from the first time on that it's
/// asked
pub fn age(socket: &UdpSocket) -> Option<Duration> {
    let mut time = [0u64; 2];
    // Linux fills both numbers in
    let result = unsafe { ioctl(socket.as_raw_fd(), ARRIVAL, &mut time) };
    let came = SystemTime::UNIX_EPOCH + Duration::new(time[0], time[1] as u32);

    (result == 0).then(|| came.elapsed().unwrap_or_default())
}

pub fn call(kind: Kind, address: &[u8]) -> io::Result<File> {
    let file = open(kind);
    // Linux only reads the address
    let result = unsafe { connect(file.as_raw_fd(), address.as_ptr(), address.len() as u32) };
    let error = io::Error::last_os_error();
    if result != 0 && error.raw_os_error() != Some(IN_PROGRESS) {
        return Err(error);
    }

    Ok(file)
}

/// How a call went, once that's known
pub fn called(file: &File) -> Option<io::Result<()>> {
    if !is_ready(file, WRITABLE) {
        return None;
    }

    Some(match i32::from_ne_bytes(option(file, SOCKET_ERROR)) {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code)),
    })
}

/// The `result` of a call that has to work
pub fn check(result: c_int) -> c_int {
    assert!(result >= 0, "{}", io::Error::last_os_error());
    result
}

/// Has a program of ours end by itself, so that it leaves the Wi-Fi as it was, and waits for that
pub fn end(program: &mut Child) {
    // It's nobody else's number, since nobody has waited for its end yet
    check(unsafe { kill(program.id() as c_int, END) });
    program.wait().unwrap();
}

/// Has Linux end a TCP connection when the other end hasn't answered for `limit`, also when there's nothing to send
pub fn end_without_answers(connection: &impl AsRawFd, limit: Duration) {
    // It asks for the first time halfway to the limit, and each second from there on (chosen)
    let half = limit.as_secs() as c_int / 2;
    for ((level, option), value) in [
        (ANSWERS_WANTED, 1), (ANSWERS_AFTER, half), (ANSWERS_EVERY, 1), (ANSWERS_LIMIT, limit.as_millis() as c_int)] {
        // Linux only reads the value
        check(unsafe { setsockopt(connection.as_raw_fd(), level, option, value.to_ne_bytes().as_ptr(), 4) });
    }
}

/// Lets packets for everyone go as far as they can, which says that they're from the same network (RFC 6762, chapter
/// 11)
pub fn go_far(socket: &UdpSocket) {
    let (level, option) = FURTHEST;
    // Linux only reads the value
    check(unsafe { setsockopt(socket.as_raw_fd(), level, option, 255i32.to_ne_bytes().as_ptr(), 4) });
}

/// Whether something came, or a call. When there's nothing, which is most of the time, asking costs far less than
/// trying: to accept a call, Linux makes a whole socket before it looks for one, and to read, we clear the room first
pub fn is_readable(file: &impl AsRawFd) -> bool {
    is_ready(file, READABLE)
}

fn is_ready(file: &impl AsRawFd, wanted: c_short) -> bool {
    let mut watched = [Watched { file: file.as_raw_fd(), wanted, happened: 0 }];

    // One entry, which Linux fills in
    unsafe { poll(watched.as_mut_ptr(), 1, 0) != 0 }
}

/// The longest message that the other end takes
pub fn largest(file: &File) -> usize {
    u16::from_ne_bytes(option(file, L2CAP_OPTIONS)).into()
}

/// Open to calls at `address`
pub fn listener(kind: Kind, address: &[u8]) -> File {
    let file = open_at(kind, address);
    // How many calls can wait to be accepted (chosen)
    check(unsafe { listen(file.as_raw_fd(), 5) });

    file
}

fn network_setting(what: c_int, network: &str, value: Ipv4Addr) -> io::Result<()> {
    // Linux's ifreq: the network's name, and a sockaddr_in
    let mut request = [0; 32];
    request[..network.len()].copy_from_slice(network.as_bytes());
    request[16..18].copy_from_slice(&2u16.to_ne_bytes());
    request[20..24].copy_from_slice(&value.octets());

    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    // Linux only reads the request
    if unsafe { ioctl(socket.as_raw_fd(), what, request.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(())
}

fn open(kind: Kind) -> File {
    let (family, form, protocol) = match kind {
        Kind::Cable => (1, 5, 0),
        Kind::Car => (10, 1, 0),
        Kind::Devices => (NEWS[0], 3, 15),
        Kind::Management => (BLUETOOTH, 3, 1),
        Kind::Networks => (NEWS[0], 3, 0),
        Kind::Radio => (NEWS[0], 3, 16),
        Kind::Serial => (BLUETOOTH, 1, 3),
        Kind::Services => (BLUETOOTH, 5, 0),
    };
    let raw = check(unsafe { socket(family.into(), form | FLAGS, protocol) });
    // The new file is nobody else's
    let file = unsafe { File::from_raw_fd(raw) };

    if let Kind::Serial = kind {
        // Medium: without it Linux doesn't keep a pairing that starts here
        let (level, option) = SECURITY;
        check(unsafe { setsockopt(raw, level, option, [2, 0].as_ptr(), 2) });
    }

    file
}

pub fn open_at(kind: Kind, address: &[u8]) -> File {
    let file = open(kind);
    // Linux only reads the address
    check(unsafe { bind(file.as_raw_fd(), address.as_ptr(), address.len() as u32) });

    file
}

// The first bytes of what an option holds
fn option<const SIZE: usize>(file: &File, (level, option): (c_int, c_int)) -> [u8; SIZE] {
    let mut value = [0; SIZE];
    let mut size = SIZE as u32;
    // Linux writes no more than `size` says
    check(unsafe { getsockopt(file.as_raw_fd(), level, option, value.as_mut_ptr(), &mut size) });

    value
}

/// Linux's sockaddr_in6
pub fn place(place: SocketAddrV6) -> [u8; 28] {
    let mut bytes = [0; 28];
    bytes[..2].copy_from_slice(&10u16.to_ne_bytes());
    bytes[2..4].copy_from_slice(&place.port().to_be_bytes());
    bytes[8..24].copy_from_slice(&place.ip().octets());
    bytes[24..].copy_from_slice(&place.scope_id().to_ne_bytes());

    bytes
}

/// The port `number` of all addresses, on one network
pub fn port(number: u16, network: &str) -> UdpSocket {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, number)).unwrap();
    socket.set_nonblocking(true).unwrap();
    // Linux only reads the name
    let (level, option) = NETWORK;
    check(unsafe { setsockopt(socket.as_raw_fd(), level, option, network.as_ptr(), network.len() as u32) });

    socket
}

/// What's there by now, for all but a serial connection one message
pub fn read(file: &mut File) -> io::Result<Option<Vec<u8>>> {
    if !is_readable(file) {
        return Ok(None);
    }

    // More than the longest of any kind here, which is Linux's list of networks
    let mut data = vec![0; 16 << 10];
    match file.read(&mut data) {
        Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
        Ok(size) => {
            data.truncate(size);
            Ok(Some(data))
        }
        Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error),
    }
}

/// The next packet that came, if there is one, with who sent it
pub fn received(socket: &UdpSocket) -> Option<(Vec<u8>, SocketAddr)> {
    if !is_readable(socket) {
        return None;
    }

    // More than the longest one of any kind here, which is music: 1,536 bytes at most (ISO 14496-3), and what's around
    // it
    let mut data = vec![0; 2048];
    match socket.recv_from(&mut data) {
        Ok((size, from)) => {
            data.truncate(size);
            Some((data, from))
        }
        Err(error) if error.kind() == ErrorKind::WouldBlock => None,
        Err(error) => {
            println!("a packet didn't come in: {error}");
            None
        }
    }
}

/// How long it has been running
pub fn seconds() -> u64 {
    fs::read_to_string("/proc/uptime").unwrap().split_once('.').unwrap().0.parse().unwrap()
}

/// One that doesn't go out is asked for again, or wasn't needed
pub fn send(socket: &UdpSocket, packet: &[u8], to: impl Into<SocketAddr>) {
    let to = to.into();
    if let Err(error) = socket.send_to(packet, to) {
        println!("a packet to {to} didn't go out: {error}");
    }
}

/// The network's only one from here on, or none
pub fn set_address(network: &str, address: Ipv4Addr) -> io::Result<()> {
    network_setting(NETWORK_ADDRESS, network, address)
}

pub fn set_mask(network: &str, mask: Ipv4Addr) -> io::Result<()> {
    network_setting(NETWORK_MASK, network, mask)
}

/// This thread gets what time the others leave
pub fn step_back() {
    // Linux has it for each thread alone, and 19 is the furthest back
    check(unsafe { setpriority(0, 0, 19) });
}

/// How many bytes the other end of a TCP `stream` hasn't confirmed, of those that Linux took
pub fn unconfirmed(stream: &impl AsRawFd) -> usize {
    let mut count: c_int = 0;
    // Linux fills it in
    check(unsafe { ioctl(stream.as_raw_fd(), UNCONFIRMED, &mut count) });

    count as usize
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    use super::*;

    #[test]
    fn what_the_other_end_has_not_confirmed() {
        let calls = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut near = TcpStream::connect(calls.local_addr().unwrap()).unwrap();
        near.set_nonblocking(true).unwrap();
        let far = calls.accept().unwrap().0;

        // Until neither end holds more
        let mut sent = 0;
        while let Ok(count) = near.write(&[1; 1 << 16]) {
            sent += count;
        }

        let mut there = vec![0; sent];
        assert!((0..100).any(|_| {
            thread::sleep(Duration::from_millis(1));
            let count = far.peek(&mut there).unwrap();
            count < sent && unconfirmed(&near) == sent - count
        }));
    }
}
