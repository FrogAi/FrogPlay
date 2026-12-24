//! What's special to the U2-Air: the way into its USB recovery, and its USB port, which is a device for the car at
//! first, and its host after the swap of roles. Linux's pretend ports have no roles, so there the other end goes off in
//! place of that.

use std::fs;
use std::path::{Path, PathBuf};

use crate::clock_chip::{self, ClockChip, RECOVERY};

// The part of the chip that the port belongs to as a host (V831 datasheet, memory mapping)
const HOST: &str = "5101000.usb";
const PORTS: &str = "/sys/class/udc";
// Has the V831's first startup stage stay in USB recovery, which takes it away again
const MARK: u32 = 0x5aa5_a55a;
// Linux then gives a device its address first, and waits less before (include/linux/usb.h, USB_PORT_QUIRK_OLD_SCHEME
// and USB_PORT_QUIRK_FAST_ENUM). It saved 0.15 s of 0.34 on a pretend port, measured on the dongle
const QUICK: &str = "3";

pub struct Port {
    pub name: String,

    // What Linux calls the two roles, and where it's told
    device: &'static str,
    host: &'static str,
    role: PathBuf,
}

impl Port {
    pub fn find() -> Self {
        // With the pretend ports beside it, the real one's name is behind theirs
        Self::new(fs::read_dir(PORTS).unwrap().map(|port| port.unwrap().file_name().into_string().unwrap())
            .max().unwrap())
    }

    pub fn new(name: String) -> Self {
        let mode = Path::new("/sys/bus/platform/devices").join(&name).join("mode");
        if !mode.exists() {
            // Linux's own way to have a device leave a port, `soft_connect`, doesn't bring it back to a pretend one
            let role = other_end(&name.replace("udc", "hcd")).join("disable");
            return Self { name, device: "0", host: "1", role };
        }

        fs::write(other_end(HOST).join("quirks"), QUICK).unwrap();
        Self { name, device: "peripheral", host: "host", role: mode }
    }

    /// The car sees it once it has reset the port, which is a moment later
    pub fn be_device(&self) {
        fs::write(&self.role, self.device).unwrap();
    }

    pub fn be_host(&self) {
        fs::write(&self.role, self.host).unwrap();
    }
}

/// Restarts into USB recovery
pub fn recover() -> ! {
    let chip = ClockChip::open();
    chip.plan_restart();
    // Behind that, since `init` takes the mark away from a start that has just become ready
    chip.set(RECOVERY, MARK);

    clock_chip::restart()
}

// Where Linux keeps the settings of the one port that `host` has
fn other_end(host: &str) -> PathBuf {
    fs::read_dir("/sys/bus/usb/devices").unwrap().find_map(|hub| {
        let hub = hub.unwrap();
        let number = hub.file_name().to_str().unwrap().strip_prefix("usb")?.to_string();
        fs::canonicalize(hub.path()).unwrap().iter().any(|folder| folder == host)
            .then(|| hub.path().join(format!("{number}-0:1.0/usb{number}-port1")))
    }).unwrap()
}
