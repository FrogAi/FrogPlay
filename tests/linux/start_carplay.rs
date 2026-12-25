//! Starts `carplay`, packed as `init` with what the tests in tests/carplay name, for as many seconds as its first
//! argument says. The second one may be `car`, with the pretend Lexus on the PC as the car. It ends in USB recovery,
//! with what both printed in Linux's kept log. With `recovery` as the second one, only `carplay` itself can lead there.
//! With `killed` it's killed each time the dongle is ready, five times, and started again as `init` does it.

mod busy;
#[allow(dead_code)]
#[path = "../../carplay/src/clock_chip.rs"]
mod clock_chip;
mod gadget;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;
#[path = "../../carplay/src/states.rs"]
mod states;
mod usb_line;
mod watchdog;

use std::ffi::c_int;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::Duration;
use std::{env, thread};

use clock_chip::ClockChip;
use watchdog::{feed, hang, open_watchdog};

// Linux's number for it
const KILL: c_int = 9;
// The PC gets this long until it has the port. It took about ten seconds until now, so with room (chosen)
const PC: Duration = Duration::from_secs(60);

// Rust's library can't reach a whole group, so this is from the C library that it builds in
unsafe extern "C" {
    fn kill(process: c_int, signal: c_int) -> c_int;
}

fn main() {
    let mut arguments = env::args().skip(1);
    let seconds = arguments.next().unwrap().parse().unwrap();
    let mut carplay = Command::new("/files/carplay");
    // An installed dongle has a part named `settings` too
    carplay.arg("pretend").process_group(0);

    set_up::set_up();
    let mut watchdog = open_watchdog();
    let role = arguments.next();
    // The PC's part of a start from memory has set it. The dongle's own software starts after a restart without it
    if role.as_deref() == Some("recovery") {
        ClockChip::open().set(clock_chip::RECOVERY, 0);
    }
    let _port = role.as_deref().filter(|role| *role == "car").map(|_| {
        let port = usb_line::wait_for_pc(PC, || feed(&mut watchdog));
        println!("the PC plays the car");
        carplay.arg(usb_line::PORT);
        port
    });
    // From here on `carplay` feeds it, and only one program can have it open. Linux keeps it running in between
    drop(watchdog);
    let mut running = carplay.spawn().unwrap();
    if role.as_deref() == Some("killed") {
        let mut said = BufReader::new(File::open("/dev/kmsg").unwrap()).lines();
        for _ in 0..5 {
            assert!(said.any(|line| line.is_ok_and(|line| line.contains(states::READY))));
            running.kill().unwrap();
            running.wait().unwrap();
            unsafe { kill(-(running.id() as c_int), KILL) };
            println!("carplay is killed");
            running = carplay.spawn().unwrap();
        }
    }
    let start = busy::up_and_idle();

    thread::sleep(Duration::from_secs(seconds));
    assert!(running.try_wait().unwrap().is_none(), "carplay ended");
    running.kill().unwrap();
    println!("carplay ran for {seconds} seconds");
    busy::say_since(start);
    hang();
}
