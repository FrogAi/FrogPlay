//! Loads the drivers and starts `carplay`, packed as `init` with what the tests in tests/carplay name, for as many
//! seconds as its first argument says. The others are for `carplay`. It ends in USB recovery, with what both printed in
//! Linux's kept log.

mod modules;
mod set_up;
mod watchdog;

use std::process::Command;
use std::time::Duration;
use std::{env, thread};

use watchdog::{feed, hang, open_watchdog};

fn main() {
    let mut arguments = env::args().skip(1);
    let seconds: u32 = arguments.next().unwrap().parse().unwrap();

    set_up::set_up();
    let mut watchdog = open_watchdog();
    modules::load_modules();
    let mut carplay = Command::new("/carplay").args(arguments).spawn().unwrap();

    for _ in 0..seconds {
        feed(&mut watchdog);
        thread::sleep(Duration::from_secs(1));
    }
    assert!(carplay.try_wait().unwrap().is_none(), "carplay ended");
    carplay.kill().unwrap();
    println!("carplay ran for {seconds} seconds");
    hang();
}
