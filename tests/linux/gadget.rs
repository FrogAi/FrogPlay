use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

// It's a serial port in a device of several parts, which Windows sets up with its own driver. Gives back the file that
// puts it on a USB port
pub fn make_gadget(maker: &str) -> PathBuf {
    let gadget = Path::new("/sys/kernel/config/usb_gadget").join(maker);
    let function = gadget.join("functions/acm.0");
    let configuration = gadget.join("configs/c.1");

    fs::create_dir(&gadget).unwrap();
    fs::create_dir(&function).unwrap();
    fs::create_dir(&configuration).unwrap();
    symlink(function, configuration.join("acm.0")).unwrap();
    fs::write(gadget.join("bDeviceClass"), "0xef").unwrap();
    fs::write(gadget.join("bDeviceProtocol"), "1").unwrap();
    fs::write(gadget.join("bDeviceSubClass"), "2").unwrap();
    fs::write(gadget.join("idVendor"), format!("0x{maker}")).unwrap();

    gadget.join("UDC")
}

pub fn wait_until(limit: Duration, mut happened: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !happened() {
        if start.elapsed() > limit {
            return false;
        }
        // One tick of our Linux
        thread::sleep(Duration::from_millis(1));
    }

    true
}
