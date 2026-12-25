//! Shows the PC what the pretend Lexus there (tests/lexus) needs to be the car of `carplay`: a serial port for the
//! accessory protocol, and a network.

use std::ffi::{c_int, c_void};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

use crate::{gadget, set_up};

// The device's numbers are USB recovery's, which Windows hands on to WSL already
const MAKER: &str = "1f3a";
const PRODUCT: &str = "0xefe8";

/// Our end of the serial port
pub const PORT: &str = "/dev/ttyGS0";

// It took about ten seconds until now, so with room (chosen)
const LIMIT: Duration = Duration::from_secs(60);
// Linux's O_NONBLOCK
const NONBLOCK: c_int = 0x800;

unsafe extern "C" {
    fn cfmakeraw(settings: *mut c_void);
    fn tcgetattr(file: c_int, settings: *mut c_void) -> c_int;
    fn tcsetattr(file: c_int, when: c_int, settings: *const c_void) -> c_int;
}

/// Opens the port, and gives it back once the PC is there. It does `meanwhile` all the time. The port has to stay open,
/// since its settings go with it
pub fn wait_for_pc(mut meanwhile: impl FnMut()) -> File {
    set_up::mount_at(c"/sys/kernel/config", c"configfs");
    let place = gadget::make_gadget(MAKER, &[("acm.0", None), ("ncm.0", None)]);
    fs::write(place.with_file_name("idProduct"), PRODUCT).unwrap();
    let mut port = open_port();
    // This Linux has pretend ones too
    let mut usb = fs::read_dir("/sys/class/udc").unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap());
    fs::write(place, usb.find(|name| name.starts_with("musb")).unwrap()).unwrap();

    let is_there = gadget::wait_until(LIMIT, || {
        meanwhile();
        match port.read(&mut [0; 64]) {
            Ok(1..) => return true,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            // Handing the dongle on to WSL hangs the port up, and from then on only a new one works
            _ => port = open_port(),
        }
        false
    });
    assert!(is_there, "the PC isn't there");
    // One byte like those that it sent until now, so that the PC knows too
    port.write_all(&[0]).unwrap();

    port
}

fn open_port() -> File {
    let port = File::options().read(true).write(true).custom_flags(NONBLOCK).open(PORT).unwrap();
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
