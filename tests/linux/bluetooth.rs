//! Asks the radio's Bluetooth half for its version, so that it's known to answer.

use std::ffi::{c_int, c_void};
use std::io;
use std::net::UdpSocket;
use std::os::fd::FromRawFd;
use std::time::{Duration, Instant};

// Read Local Version Information, and the event that ends a command (Bluetooth Core, volume 4, part E, 7.4.1 and
// 7.7.14)
const COMMAND: u16 = 0x1001;
const DONE: u8 = 0x0E;

// From Linux's include/net/bluetooth/hci_sock.h
const FILTER: c_int = 2;
const TURN_ON: c_int = 0x4004_48C9;

// What Linux itself gives a command, HCI_CMD_TIMEOUT
const TIMEOUT: Duration = Duration::from_secs(2);

#[repr(C)]
struct Address {
    family: u16,
    device: u16,
    channel: u16,
}

#[repr(C)]
struct Filter {
    packets: u32,
    events: [u32; 2],
    command: u16,
}

unsafe extern "C" {
    fn bind(socket: c_int, address: *const Address, size: u32) -> c_int;
    fn ioctl(file: c_int, what: c_int, value: c_int) -> c_int;
    fn setsockopt(socket: c_int, level: c_int, option: c_int, value: *const c_void, size: u32) -> c_int;
    fn socket(family: c_int, kind: c_int, protocol: c_int) -> c_int;
}

// Asks the chip for its version, and says how long the answer took
pub fn ask(bluetooth: &UdpSocket) -> Duration {
    let [low, high] = COMMAND.to_le_bytes();
    let start = Instant::now();
    bluetooth.send(&[1, low, high, 0]).unwrap();

    let mut answer = [0; 260];
    let size = bluetooth.recv(&mut answer).unwrap_or_else(|error| panic!("Bluetooth didn't answer: {error}"));
    // The byte behind the command's own number is 0 when it worked
    assert!(answer[..2] == [4, DONE] && answer[6] == 0, "Bluetooth answered {:02x?}", &answer[..size]);

    start.elapsed()
}

fn check(result: c_int) -> c_int {
    assert!(result >= 0, "{}", io::Error::last_os_error());
    result
}

pub fn open() -> UdpSocket {
    // AF_BLUETOOTH, SOCK_RAW and BTPROTO_HCI, for the first chip there is
    let raw = check(unsafe { socket(31, 3, 1) });
    // Rust's library has no such socket, and UdpSocket's reads and writes don't care which one it is
    let bluetooth = unsafe { UdpSocket::from_raw_fd(raw) };

    if unsafe { ioctl(raw, TURN_ON, 0) } != 0 {
        // EALREADY: Linux turns a new chip on by itself for a moment
        let error = io::Error::last_os_error();
        assert!(error.raw_os_error() == Some(114), "{error}");
    }

    // Only events, and of those only this command's end
    let filter = Filter { packets: 1 << 4, events: [1 << DONE, 0], command: COMMAND };
    check(unsafe { setsockopt(raw, 0, FILTER, (&raw const filter).cast(), size_of::<Filter>() as u32) });
    let address = Address { family: 31, device: 0, channel: 0 };
    check(unsafe { bind(raw, &address, size_of::<Address>() as u32) });
    bluetooth.set_read_timeout(Some(TIMEOUT)).unwrap();

    bluetooth
}
