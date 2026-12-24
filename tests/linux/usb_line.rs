//! Leads from `carplay` to the program on the PC that plays the car (tests/carplay/stand_in.py): what `carplay` writes
//! to a socket goes out of a serial port on USB, and what comes in there goes to the socket.

use std::ffi::{c_int, c_void};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixListener;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use crate::{gadget, set_up};

// The device's numbers are USB recovery's, which Windows hands on to WSL already
const MAKER: &str = "1f3a";
const PRODUCT: &str = "0xefe8";

const BLOCK: usize = 32 << 10;

unsafe extern "C" {
    fn cfmakeraw(settings: *mut c_void);
    fn tcgetattr(file: c_int, settings: *mut c_void) -> c_int;
    fn tcsetattr(file: c_int, when: c_int, settings: *const c_void) -> c_int;
}

/// Opens the port and the socket, and says once the PC is there
pub fn open(socket: &str) -> Receiver<()> {
    set_up::mount_at(c"/sys/kernel/config", c"configfs");
    let place = gadget::make_gadget(MAKER);
    fs::write(place.with_file_name("idProduct"), PRODUCT).unwrap();
    let mut port = open_port();
    // This Linux has pretend ones too
    let mut usb = fs::read_dir("/sys/class/udc").unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap());
    fs::write(place, usb.find(|name| name.starts_with("musb")).unwrap()).unwrap();

    let calls = UnixListener::bind(socket).unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        // Handing the dongle on to WSL hangs the port up, and from then on only a new one works
        while !matches!(port.read(&mut [0; 64]), Ok(1..)) {
            thread::sleep(Duration::from_millis(100));
            port = open_port();
        }
        // One byte like those that it sent until now, so that the PC knows too
        port.write_all(&[0]).unwrap();
        sender.send(()).unwrap();

        let (stream, _) = calls.accept().unwrap();
        let (from_carplay, to_pc) = (stream.try_clone().unwrap(), port.try_clone().unwrap());
        thread::spawn(|| pass_on(from_carplay, to_pc));
        pass_on(port, stream);
    });

    receiver
}

fn open_port() -> File {
    let port = File::options().read(true).write(true).open("/dev/ttyGS0").unwrap();
    // Larger than any termios, and all three only use it while they run
    let mut settings = [0u64; 32];
    let place = settings.as_mut_ptr().cast();
    unsafe {
        assert_eq!(tcgetattr(port.as_raw_fd(), place), 0);
        cfmakeraw(place);
        assert_eq!(tcsetattr(port.as_raw_fd(), 0, place), 0);
    }

    port
}

// Until either end is gone
fn pass_on(mut from: impl Read, mut to: impl Write) {
    let mut block = vec![0; BLOCK];
    while let Ok(size @ 1..) = from.read(&mut block) && to.write_all(&block[..size]).is_ok() {}
}
