//! Has a USB port play a device, by what Linux offers for that.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

// It's a device of several parts, which Windows sets up with its own drivers. Each of `functions` has Linux's name for
// it and a setting. Gives back the file that puts it on a USB port
pub fn make_gadget(maker: &str, functions: &[(&str, Option<[&str; 2]>)]) -> PathBuf {
    let gadget = Path::new("/sys/kernel/config/usb_gadget").join(maker);
    let configuration = gadget.join("configs/c.1");

    fs::create_dir(&gadget).unwrap();
    fs::create_dir(&configuration).unwrap();
    for (name, setting) in functions {
        let function = gadget.join("functions").join(name);
        fs::create_dir(&function).unwrap();
        if let Some([what, value]) = setting {
            fs::write(function.join(what), value).unwrap();
        }
        symlink(function, configuration.join(name)).unwrap();
    }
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
