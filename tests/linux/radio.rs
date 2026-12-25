//! Loads the radio's drivers, packed as `init` with them. It ends in USB recovery, with what it printed in Linux's kept
//! log. So does a driver that never comes to its end, since nothing feeds the watchdog.

#[path = "../../carplay/src/drivers.rs"]
mod drivers;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;
#[allow(dead_code)]
mod watchdog;

fn main() {
    set_up::set_up();
    let _watchdog = watchdog::open_watchdog();

    drivers::load("/modules");
    watchdog::hang();
}
