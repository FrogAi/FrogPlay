//! Starts the dongle's cable to the car before anything else, and changes the port's role once while the radio's
//! drivers load. It's the first program, run with how many seconds to go on and the iPhone's serial number. It ends in
//! USB recovery, with all of it in Linux's kept log.

#[path = "../../carplay/src/cable.rs"]
mod cable;
#[path = "../../carplay/src/clock_chip.rs"]
mod clock_chip;
#[path = "../../carplay/src/dongle.rs"]
mod dongle;
#[allow(dead_code)]
#[path = "../../carplay/src/linux.rs"]
mod linux;
#[path = "../../carplay/src/drivers.rs"]
mod drivers;
#[path = "../../carplay/src/pose.rs"]
mod pose;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;
#[path = "../../carplay/src/usb.rs"]
mod usb;
mod watchdog;

use std::time::Duration;
use std::{env, thread};

use dongle::Port;
use watchdog::{feed, hang, open_watchdog};

fn main() {
    set_up::set_up();
    let mut watchdog = open_watchdog();
    let seconds: u32 = env::args().nth(1).unwrap().parse().unwrap();

    let turns = cable::run(Port::find(), &env::args().nth(2).unwrap());
    thread::spawn(|| {
        let port = Port::find();
        port.be_host();
        // The first drivers of the radio take about this long (chosen)
        thread::sleep(Duration::from_millis(300));
        port.be_device();
        println!("the role changed while the drivers load");
    });
    drivers::load("/modules");
    println!("the drivers are loaded");

    for _ in 0..seconds {
        feed(&mut watchdog);
        // No car ever comes in them
        while linux::accepted(&turns).is_some() {}
        thread::sleep(Duration::from_secs(1));
    }
    println!("the cable ran for {seconds} seconds");
    hang();
}
