//! Takes the place of `carplay` in the packed files of test_init.py, since the emulator has no radio. It loads the
//! drivers and opens Bluetooth, says what `init` waits for, looks at what that does, ends, and ends at once when it's
//! started again. With a file named `stuck` beside it, it never gets ready, and with `stuck-later` not the second time.
//! With `restarts` it wants a restart while CarPlay runs.

#[allow(dead_code)]
#[path = "../../carplay/src/clock_chip.rs"]
mod clock_chip;
#[path = "../../carplay/src/drivers.rs"]
mod drivers;
#[allow(dead_code)]
#[path = "../../carplay/src/flash.rs"]
mod flash;
#[allow(dead_code)]
#[path = "../../carplay/src/linux.rs"]
mod linux;
#[path = "../../carplay/src/states.rs"]
mod states;
#[allow(dead_code)]
mod watchdog;

use std::time::Duration;
use std::{env, fs, thread};

use linux::Kind;

// How long `init` gets for what it does each time, a hundred times what it takes (chosen)
const PAUSE: Duration = Duration::from_millis(500);
// While CarPlay runs, a line waits 5 seconds
const UNSAVED: Duration = Duration::from_millis(5500);
const SAID: &str = "the phone with 02:00:00:00:00:01 is here";
const WORD: &str = "the phone with <address> is here";

fn look(when: &str, pause: Duration) {
    thread::sleep(pause);
    let log = fs::read(format!("/dev/mtd{}", flash::number("log"))).unwrap();
    let has = [WORD, states::TURN_ENDS].map(|word| log.windows(word.len()).any(|part| part == word.as_bytes()));
    let lights: String = fs::read_dir("/sys/class/leds").unwrap().map(|light| {
        fs::read_to_string(light.unwrap().path().join("brightness")).unwrap().trim().to_string()
    }).collect();

    println!("{when}: the log has both lines: {has:?}, and the lights are {lights}");
}

// Until `init` ends it
fn wait() {
    let mut watchdog = watchdog::open_watchdog();
    loop {
        watchdog::feed(&mut watchdog);
        thread::sleep(Duration::from_secs(1));
    }
}

fn main() {
    drivers::load("/files/modules");
    // On any channel of any chip
    linux::open_at(Kind::Serial, &[linux::BLUETOOTH, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    println!("Bluetooth is there");

    // Linux begins with none of the files that a start has made
    if fs::exists("/started").unwrap() {
        println!("carplay is started again");
        if fs::exists("/files/stuck-later").unwrap() {
            wait();
        }
        return;
    }
    fs::write("/started", "").unwrap();
    println!(
        "carplay is started with {:?}, for version {}", env::args().skip(1).collect::<Vec<_>>(),
        env::var("VERSION").unwrap());

    if fs::exists("/files/stuck").unwrap() {
        wait();
    }

    println!("{}", states::READY);
    println!("{}", states::RUNS);
    println!("{SAID}");
    if fs::exists("/files/restarts").unwrap() {
        // Or `init` hasn't heard yet that the start was good
        thread::sleep(PAUSE);
        clock_chip::ClockChip::open().plan_restart();
        return;
    }
    // The car's screen is opened a second time
    println!("{}", states::RUNS);
    println!("{}", states::TIMINGS);
    look("as CarPlay begins", PAUSE);
    look("while CarPlay runs", UNSAVED);
    println!("{}: the test says so", states::TURN_ENDS);
    look("after it", PAUSE);
}
