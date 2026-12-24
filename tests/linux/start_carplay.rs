//! Loads the drivers and starts `carplay`, packed as `init` with what the tests in tests/carplay name, for as many
//! seconds as its first argument says. The second is for `carplay`, the folder with its settings. With a third the
//! pretend Lexus on the PC is the car. It ends in USB recovery, with what both printed in Linux's kept log.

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
    let mut carplay = Command::new("/carplay");
    carplay.arg(arguments.next().unwrap());

    set_up::set_up();
    let mut watchdog = open_watchdog();
    modules::load_modules();
    let _port = arguments.next().map(|_| {
        let port = usb_line::wait_for_pc(PC, || feed(&mut watchdog));
        println!("the PC plays the car");
        carplay.arg(usb_line::PORT);
        port
    });
    let mut carplay = carplay.spawn().unwrap();

    for _ in 0..seconds {
        feed(&mut watchdog);
        thread::sleep(SECOND);
    }
    assert!(carplay.try_wait().unwrap().is_none(), "carplay ended");
    carplay.kill().unwrap();
    println!("carplay ran for {seconds} seconds");
    hang();
}
