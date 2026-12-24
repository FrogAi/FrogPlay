//! How busy the processor was.

use std::fs;

pub fn say_since(start: [f64; 2]) {
    let end = up_and_idle();
    println!("the processor was busy {:.0}% of it", 100.0 - 100.0 * (end[1] - start[1]) / (end[0] - start[0]));
}

/// In seconds since Linux started
pub fn up_and_idle() -> [f64; 2] {
    let times = fs::read_to_string("/proc/uptime").unwrap();
    let mut times = times.split_whitespace().map(|time| time.parse().unwrap());

    [times.next().unwrap(), times.next().unwrap()]
}
