//! Our software on the dongle. So far it pairs with an iPhone, calls it, and signs in with it over Bluetooth. Its
//! argument names a file with the paired iPhone's key, as Linux gave it. Without one, an iPhone may pair, and the log
//! gets its key.

mod apple_chip;
mod bluetooth;
mod iap2;
mod linux;
mod pairing;
mod phone;
mod services;

use std::{env, fs};

use apple_chip::Chip;
use bluetooth::Bluetooth;
use phone::Next;

fn main() {
    let iphone = env::args().nth(1).map(|path| fs::read(path).unwrap().try_into().unwrap());

    let mut chip = Chip::open();
    let certificate = chip.certificate();
    let mut bluetooth = Bluetooth::new(iphone);

    loop {
        for message in bluetooth.work() {
            match phone::answer(&message, bluetooth.address(), &certificate, |challenge| chip.sign(challenge)) {
                Next::Nothing => {}
                Next::Send(answer) => bluetooth.send(&answer),
                Next::SignedIn => {
                    println!("the iPhone is signed in");
                    bluetooth.keep();
                }
            }
        }
        bluetooth.wait();
    }
}
