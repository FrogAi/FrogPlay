//! How long things take while CarPlay runs, for the log, so that a drive shows where a delay comes from.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Instant;

use crate::states;

// From how many milliseconds on something gets a line of its own. Up to about there it feels instant (Jakob Nielsen's
// Usability Engineering, chapter 5)
const SLOW: f64 = 100.0;

thread_local! {
    static NOTED: RefCell<BTreeMap<&'static str, Vec<f32>>> = const { RefCell::new(BTreeMap::new()) };
}

/// The log's line about all that was noted since the last one: how often each came up, its middle, what 99 of a
/// hundred stay within, and the longest
pub fn line() -> Option<String> {
    let noted: Vec<_> = NOTED.take().into_iter().map(|(what, mut times)| {
        let count = times.len();
        // Sorting them all would hold up the main loop
        let [middle, most, longest] = [count / 2, count * 99 / 100, count - 1]
            .map(|at| *times.select_nth_unstable_by(at, f32::total_cmp).1);

        format!("{what} {count}: {middle:.1} {most:.1} {longest:.1}")
    }).collect();

    (!noted.is_empty()).then(|| format!("{}: {}", states::TIMINGS, noted.join(", ")))
}

/// It took so long or was so late, in milliseconds, unless its name says something else
pub fn note(what: &'static str, value: f64) {
    NOTED.with_borrow_mut(|noted| noted.entry(what).or_default().push(value as f32));
}

/// It took from `begin` until now, and gets a line of its own like in `watch`
pub fn since(what: &'static str, begin: Instant) {
    watch(what, begin.elapsed().as_secs_f64() * 1000.0);
}

/// Notes something that can be felt. When it's slow the log says so at once, unless one since the last timings was as
/// slow, so that the lines around it show what held it up
pub fn watch(what: &'static str, value: f64) {
    if is_slowest(what, value) {
        println!("slow: {what} {value:.0}");
    }

    note(what, value);
}

fn is_slowest(what: &str, value: f64) -> bool {
    value >= SLOW && NOTED.with_borrow(|noted| {
        noted.get(what).is_none_or(|others| others.iter().all(|other| f64::from(*other) < value))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_all_since_the_last_one() {
        (0..200).rev().for_each(|time| note("wait", f64::from(time)));
        note("early", -39.96);

        assert_eq!(line().unwrap(), "timings: early 1: -40.0 -40.0 -40.0, wait 200: 100.0 198.0 199.0");
        assert_eq!(line(), None);
    }

    #[test]
    fn a_slow_one_is_said_once() {
        note("wait", 150.0);

        assert_eq!([99.0, 149.0, 150.0, 151.0].map(|value| is_slowest("wait", value)), [false, false, false, true]);
        assert_eq!([99.0, 100.0].map(|value| is_slowest("press", value)), [false, true]);

        line();
        assert!(is_slowest("wait", 149.0));
    }
}
