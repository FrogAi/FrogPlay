//! Loads the drivers and starts `carplay`, packed as `init` with what the tests in tests/carplay name, for as many
//! seconds as its first argument says. The others are for `carplay`: the folder with its settings, and where the PC
//! plays the car, the socket for that. It ends in USB recovery, with what both printed in Linux's kept log.

mod gadget;
mod modules;
mod set_up;
mod usb_line;
mod watchdog;

use std::process::Command;
use std::time::Duration;
use std::{env, thread};

use watchdog::{feed, hang, open_watchdog};

const SECOND: Duration = Duration::from_secs(1);
// The PC gets this long until it has the port. It took about ten seconds until now, so with room (chosen)
const PC: Duration = Duration::from_secs(60);

fn main() {
    let mut arguments = env::args().skip(1);
    let seconds: u32 = arguments.next().unwrap().parse().unwrap();
    let arguments: Vec<_> = arguments.collect();

    set_up::set_up();
    let mut watchdog = open_watchdog();
    modules::load_modules();
    if let Some(socket) = arguments.get(1) {
        let pc = usb_line::open(socket);
        let there = gadget::wait_until(PC, || {
            feed(&mut watchdog);
            pc.recv_timeout(SECOND).is_ok()
        });
        assert!(there, "the PC isn't there");
        println!("the PC plays the car");
    }
    let mut carplay = Command::new("/carplay").args(arguments).spawn().unwrap();

    for _ in 0..seconds {
        feed(&mut watchdog);
        thread::sleep(SECOND);
    }
    assert!(carplay.try_wait().unwrap().is_none(), "carplay ended");
    carplay.kill().unwrap();
    println!("carplay ran for {seconds} seconds");
    hang();
}
