//! What Rust's library doesn't have of Linux: waiting for several files at once, and Bluetooth's sockets. The numbers
//! are from Linux's include/net/bluetooth and include/uapi.

use std::ffi::{c_int, c_short, c_ulong};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::time::Instant;

pub const READABLE: c_short = 1;
pub const WRITABLE: c_short = 4;

const L2CAP_OPTIONS: (c_int, c_int) = (6, 1);
const SECURITY: (c_int, c_int) = (274, 4);
const SOCKET_ERROR: (c_int, c_int) = (1, 4);
// SOCK_CLOEXEC and SOCK_NONBLOCK
const FLAGS: c_int = 0o2004000;
const IN_PROGRESS: i32 = 115;

/// The family that each of Bluetooth's addresses begins with
pub const BLUETOOTH: u8 = 31;
/// The address for management, of every chip there is
pub const MANAGEMENT: [u8; 6] = [BLUETOOTH, 0, 0xff, 0xff, 3, 0];

// The longest address, L2CAP's
const ADDRESS: usize = 14;

pub enum Kind {
    Management,
    Serial,
    Services,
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
    fn listen(socket: c_int, waiting: c_int) -> c_int;
    fn poll(files: *mut Watched, count: c_ulong, milliseconds: c_int) -> c_int;
    fn setsockopt(socket: c_int, level: c_int, option: c_int, value: *const u8, size: u32) -> c_int;
    fn socket(family: c_int, kind: c_int, protocol: c_int) -> c_int;
}

/// The next one that called, with its address, if there is one
pub fn accepted(socket: &File) -> Option<(File, [u8; ADDRESS])> {
    let mut address = [0; ADDRESS];
    let mut size = ADDRESS as u32;
    // Linux writes no more than `size` says
    let raw = unsafe { accept4(socket.as_raw_fd(), address.as_mut_ptr(), &mut size, FLAGS) };

    // The new file is nobody else's
    (raw >= 0).then(|| (unsafe { File::from_raw_fd(raw) }, address))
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
    let mut watched = [Watched { file: file.as_raw_fd(), wanted: WRITABLE, happened: 0 }];
    // One entry, which Linux fills in
    if unsafe { poll(watched.as_mut_ptr(), 1, 0) } == 0 {
        return None;
    }

    let error: [u8; 4] = option(file, SOCKET_ERROR);
    Some(match i32::from_ne_bytes(error) {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code)),
    })
}

fn check(result: c_int) -> c_int {
    assert!(result >= 0, "{}", io::Error::last_os_error());
    result
}

/// The longest message that the other end takes
pub fn largest(file: &File) -> usize {
    let size: [u8; 2] = option(file, L2CAP_OPTIONS);

    u16::from_ne_bytes(size).into()
}

/// Open to calls at `address`
pub fn listener(kind: Kind, address: &[u8]) -> File {
    let file = open_at(kind, address);
    // How many calls can wait to be accepted (chosen)
    check(unsafe { listen(file.as_raw_fd(), 5) });

    file
}

fn open(kind: Kind) -> File {
    let (form, protocol) = match kind {
        Kind::Management => (3, 1),
        Kind::Serial => (1, 3),
        Kind::Services => (5, 0),
    };
    let raw = check(unsafe { socket(BLUETOOTH.into(), form | FLAGS, protocol) });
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

/// Until something can be done with one of the files, or `until`
pub fn wait(files: &[(&File, c_short)], until: Option<Instant>) {
    let mut watched: Vec<_> = files
        .iter()
        .map(|(file, wanted)| Watched { file: file.as_raw_fd(), wanted: *wanted, happened: 0 })
        .collect();
    // Rounded up, so that it's really over then. -1 waits for as long as it takes
    let milliseconds = until.map_or(-1, |until| {
        until.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as c_int
    });

    // The entries are all there is, and Linux fills them in
    check(unsafe { poll(watched.as_mut_ptr(), watched.len() as c_ulong, milliseconds) });
}
