//! The clock chip's words, which outlive a restart, and the restart itself. loader/main.rs says what they hold.

use std::ffi::c_int;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::FileExt;

pub const START: u64 = 0;
pub const RECOVERY: u64 = 2;
/// START as long as init.rs has counted a start that isn't good yet
pub const COUNTED: u64 = 5;

/// START's upper half, which says where the running copy's Linux lies in the flash
pub const PLACE: u32 = 0xffff_0000;
/// In START's lower half
pub const PLANNED: u32 = 4;

// RB_AUTOBOOT (include/uapi/linux/reboot.h)
const RESTART: c_int = 0x0123_4567;

pub struct ClockChip(File);

unsafe extern "C" {
    fn reboot(how: c_int) -> c_int;
}

impl ClockChip {
    pub fn open() -> Self {
        let words = fs::read_dir("/sys/class/rtc/rtc0/device").unwrap().map(|entry| entry.unwrap().path().join("nvmem"))
            .find(|path| path.exists()).unwrap();

        Self(File::options().read(true).write(true).open(words).unwrap())
    }

    pub fn get(&self, word: u64) -> u32 {
        let mut value = [0; 4];
        self.0.read_exact_at(&mut value, word * 4).unwrap();
        u32::from_le_bytes(value)
    }

    /// So that the restart right behind this doesn't count as a failed start
    pub fn plan_restart(&self) {
        self.set(START, self.get(START) & PLACE | PLANNED);
        self.set(COUNTED, 0);
    }

    pub fn set(&self, word: u64, value: u32) {
        self.0.write_all_at(&value.to_le_bytes(), word * 4).unwrap();
    }
}

pub fn restart() -> ! {
    println!("the dongle restarts");
    // It only comes back when that failed, and then the watchdog does it
    unsafe { reboot(RESTART) };
    panic!("{}", io::Error::last_os_error());
}
