//! Fuzzes what the recorder reads from outside, with cargo-fuzz: no log entry, kernel event, file event, packet or copy
//! of the car's /info makes it fail.
//! One recorder's flows run across every input, so a limit on what they keep that didn't hold would show as memory
//! that grows.

#![no_main]

use std::sync::{LazyLock, Mutex};

use libfuzzer_sys::fuzz_target;

use recorder::{CAR, Flows, LOOPBACK_INDEX, PHONE, escape, event, file_events, log_entry, packet, whole_info};

// One recorder's flows across every input, a millisecond apart, so each minute meets more flows than it holds
static RUNNING: LazyLock<Mutex<(Flows, u64)>> = LazyLock::new(Default::default);

fuzz_target!(|data: &[u8]| {
    escape(data);
    event(data);
    file_events(data);
    log_entry(data);
    whole_info(data);

    // The first byte picks the link, with lo's index for lo, the link layer's type and the way
    let Some((&choice, bytes)) = data.split_first() else {
        return;
    };
    let (index, link) = [(LOOPBACK_INDEX, "lo"), (2, CAR), (3, PHONE)][choice as usize % 3];
    // IPv4, IPv6 and ARP (if_ether.h)
    let kind = [0x0800, 0x86dd, 0x0806][choice as usize / 3 % 3];

    let mut running = RUNNING.lock().unwrap();
    let (flows, time) = &mut *running;
    *time += 1_000;
    flows.add(*time, link, &packet(index, choice >= 0x80, kind, bytes));
    if flows.next_due().is_some_and(|due| due <= *time) {
        flows.due(*time, |link| link.to_string());
    }
});
