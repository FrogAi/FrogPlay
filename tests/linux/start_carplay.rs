//! Starts `carplay`, packed as `init` with what the tests in tests/carplay name, for as many seconds as its first
//! argument says. The second one may be `car`, with the pretend Lexus on the PC as the car. It ends in USB recovery,
//! with what both printed in Linux's kept log. With `recovery` as the second one, only `carplay` itself can lead there.

mod busy;
#[allow(dead_code)]
#[path = "../../carplay/src/clock_chip.rs"]
mod clock_chip;
mod gadget;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;
mod usb_line;
mod watchdog;

use std::process::Command;
use std::time::Duration;
use std::{env, thread};

use clock_chip::ClockChip;
use watchdog::{feed, hang, open_watchdog};

// The PC gets this long until it has the port. It took about ten seconds until now, so with room (chosen)
const PC: Duration = Duration::from_secs(60);

fn main() {
    let mut arguments = env::args().skip(1);
    let seconds = arguments.next().unwrap().parse().unwrap();
    let mut carplay = Command::new("/files/carplay");
    // An installed dongle has a part named `settings` too
    carplay.arg("pretend");

    set_up::set_up();
    let mut watchdog = open_watchdog();
    let role = arguments.next();
    // The PC's part of a start from memory has set it. The dongle's own software starts after a restart without it
    if role.as_deref() == Some("recovery") {
        ClockChip::open().set(clock_chip::RECOVERY, 0);
    }
    let _port = role.filter(|role| role == "car").map(|_| {
        let port = usb_line::wait_for_pc(PC, || feed(&mut watchdog));
        println!("the PC plays the car");
        carplay.arg(usb_line::PORT);
        port
    });
    // From here on `carplay` feeds it, and only one program can have it open. Linux keeps it running in between
    drop(watchdog);
    let mut carplay = carplay.spawn().unwrap();
    let start = busy::up_and_idle();

    thread::sleep(Duration::from_secs(seconds));
    assert!(carplay.try_wait().unwrap().is_none(), "carplay ended");
    carplay.kill().unwrap();
    println!("carplay ran for {seconds} seconds");
    busy::say_since(start);
    hang();
}
