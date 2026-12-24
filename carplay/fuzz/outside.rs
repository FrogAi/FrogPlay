//! Fuzzes what reads bytes from an iPhone, from anyone near over Bluetooth, and from any device on the hotspot, with
//! cargo-fuzz: nothing fails on any input, no answer is longer than the other end takes, and a message is the same
//! whatever pieces it came in.

#![no_main]
// Only a part of each is used here
#![allow(dead_code)]

#[path = "../src/addresses.rs"]
mod addresses;
#[path = "../src/iap2.rs"]
mod iap2;
#[path = "../src/names.rs"]
mod names;
#[path = "../src/pairing.rs"]
mod pairing;
#[path = "../src/services.rs"]
mod services;

use std::time::Instant;

use libfuzzer_sys::fuzz_target;

use addresses::Addresses;
use iap2::Link;

// The messages in `data`, given to a link in pieces of `size`, unless something in it ends the link
fn messages(data: &[u8], size: usize) -> Option<Vec<(u16, Vec<u8>)>> {
    let now = Instant::now();
    let mut link = Link::new(now);

    let mut messages = Vec::new();
    for piece in data.chunks(size) {
        for message in link.receive(now, piece).ok()? {
            message.parameter(0);
            link.send(&[1; 100]);
            messages.push((message.id, message.parameters));
        }
        link.outgoing();
    }

    Some(messages)
}

fuzz_target!(|data: &[u8]| {
    let Some((&first, data)) = data.split_first() else {
        return;
    };

    // The least that Bluetooth allows, and more
    let longest = 48 + usize::from(first);
    assert!(services::answer(data, longest).len() <= longest);
    services::channel(data);

    // Two requests, since the first one's answer changes what the second one gets
    let mut addresses = Addresses::default();
    for request in data.chunks(300) {
        addresses.answer(request);
    }
    names::asked(data);

    assert_eq!(messages(data, 1), messages(data, 1 + usize::from(first)));
});
