//! Runs the drive of carplay/src/drive.rs, packed as `drive`, with the pretend Lexus on the PC as its car. In /film is
//! all that it plays, and `times` with when, a line for each of the drive's settings. It's the first program, and ends
//! in USB recovery, with all of it in Linux's kept log.

mod busy;
mod gadget;
#[allow(dead_code)]
#[path = "../../carplay/src/linux.rs"]
mod linux;
#[allow(dead_code)]
#[path = "../../carplay/src/networks.rs"]
mod networks;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;
mod usb_line;
mod watchdog;

use std::fs;
use std::io::Write;
use std::process::Command;
use std::time::Duration;

use linux::Kind;
use watchdog::{feed, hang, open_watchdog};

// It took about ten seconds until now, so with room (chosen)
const PC: Duration = Duration::from_secs(60);
// For the drive, which takes about 15 seconds. When the PC's end stops early, nothing tells the dongle (chosen)
const LIMIT: Duration = Duration::from_secs(60);

// Linux's number for its network with nobody else on it, where the drive's iPhone is
const ALONE: u32 = 1;

fn main() {
    set_up::set_up();
    let mut watchdog = open_watchdog();
    linux::open_at(Kind::Networks, &networks::NEWS).write_all(&networks::switch_on(ALONE)).unwrap();

    let _port = usb_line::wait_for_pc(PC, || feed(&mut watchdog));
    let times = fs::read_to_string("/film/times").unwrap();
    let mut drive = Command::new("/drive").args(["--exact", "--ignored", "--nocapture", "drive::a_drive"])
        .envs([("CABLE", usb_line::PORT), ("DRIVE", "/film"), ("IPHONE", "0")])
        .envs(times.lines().filter_map(|line| line.split_once('='))).spawn().unwrap();
    let start = busy::up_and_idle();
    let has_ended = gadget::wait_until(LIMIT, || {
        feed(&mut watchdog);
        drive.try_wait().unwrap().is_some()
    });
    if !has_ended {
        drive.kill().unwrap();
    }
    println!("the drive ends with {}", drive.wait().unwrap());
    busy::say_since(start);
    if let Ok(heard) = fs::metadata("/film/heard-0") {
        println!("the iPhone heard {} bytes", heard.len());
    }
    hang();
}
