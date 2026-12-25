//! The record of both copies of our software, which the loader reads to start one. It goes to the newer one, until that
//! has failed too often without ever reaching CarPlay. docs/design.md has the rules, and loader/main.rs the form.

use std::io;

use crate::clock_chip::PLACE;
use crate::flash::{self, BLOCK, Flash};

// Where docs/design.md has the Linux of each copy, and the parts of the flash with that and with its files
pub const PARTS: [(u32, [&str; 2]); 2] = [(0xb_0000, ["linux-a", "files-a"]), (0x31_0000, ["linux-b", "files-b"])];

// How many starts in a row may fail, for one that CarPlay never ran on and for one that it did (chosen)
const LIMIT: u32 = 5;
const LIMIT_PROVEN: u32 = 3;

const SIZE: usize = 64;
type Record = [u32; SIZE / 4];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Software {
    /// CarPlay ran on it
    proven: bool,

    checksum: u32,
    /// Starts in a row without CarPlay
    failed: u32,
    /// Where its Linux lies in the flash, which also is its name
    place: u32,
    size: u32,
    version: u32,
}

pub struct Copies<F> {
    // Where the newest record lies
    end: usize,
    number: u32,
    // Which of the two runs
    own: usize,
    // The highest version that ever got a start
    tried: u32,

    // The one that goes first is in front
    both: [Software; 2],
    flash: F,
}

impl<F: Flash> Copies<F> {
    /// `start` is what the clock chip's word says
    pub fn open(flash: F, start: u32) -> io::Result<Self> {
        let mut newest: Option<(usize, Record)> = None;
        let mut data = vec![0; BLOCK];
        for block in 0..2 {
            flash.read(block * BLOCK, &mut data)?;
            for (place, bytes) in data.as_chunks::<SIZE>().0.iter().enumerate() {
                if *bytes == [0xff; SIZE] {
                    break;
                }

                let mut record = [0; SIZE / 4];
                for (number, bytes) in record.iter_mut().zip(bytes.as_chunks().0) {
                    *number = u32::from_le_bytes(*bytes);
                }
                let good = flash::checksum(&bytes[..SIZE - 4]) == record[15];
                if good && newest.is_none_or(|(_, newest)| record[0] > newest[0]) {
                    newest = Some((block * BLOCK + place * SIZE, record));
                }
            }
        }

        newest.and_then(|(end, record)| {
            let software = |linux: usize, ours: usize| Software {
                proven: record[ours + 2] == 1,

                checksum: record[linux + 2], failed: record[ours + 1], place: record[linux], size: record[linux + 1],
                version: record[ours],
            };
            let both = [software(1, 7), software(4, 10)];
            let own = both.iter().position(|copy| copy.size != 0 && copy.place == start & PLACE)?;

            Some(Self { end, number: record[0], own, tried: record[13], both, flash })
        }).ok_or_else(|| io::Error::other("the loader didn't start this Linux"))
    }

    /// As the first thing in a start, so that one that hangs counts too. The other copy can't count one that hung
    /// before its own programs ran
    pub fn count(&mut self, other_too: bool) -> io::Result<()> {
        self.both[self.own].failed += 1;
        if other_too {
            self.both[1 - self.own].failed += 1;
        }
        self.tried = self.tried.max(self.both[self.own].version);

        self.write()
    }

    /// How many starts in a row failed until now
    pub fn failed(&self) -> u32 {
        self.both[self.own].failed
    }

    /// The version that an update has to be above. `None` when the spare copy is the only one that CarPlay ran on, and
    /// nothing may take its place
    pub fn highest(&self) -> Option<u32> {
        let spare = self.both[1 - self.own];

        // The running one is among those that were tried
        (self.both[self.own].proven || !spare.proven).then(|| spare.version.max(self.tried))
    }

    /// The parts of the flash with the running copy's Linux and its files
    pub fn parts(&self) -> [&'static str; 2] {
        parts(self.both[self.own].place)
    }

    pub fn ran(&mut self) -> io::Result<()> {
        let own = &mut self.both[self.own];
        if own.proven && own.failed == 0 {
            return Ok(());
        }

        own.failed = 0;
        own.proven = true;
        self.write()
    }

    /// The start was good, though nobody came. A copy that never ran CarPlay may only seem good
    pub fn ready(&mut self) -> io::Result<()> {
        if self.both[self.own].proven {
            return self.ran();
        }

        Ok(())
    }

    /// What the spare copy holds from now on: a Linux with this checksum and size, and its version. A size of 0 is none
    pub fn replace(&mut self, checksum: u32, size: u32, version: u32) -> io::Result<()> {
        let spare = &mut self.both[1 - self.own];
        *spare = Software { checksum, place: spare.place, size, version, ..Software::default() };

        self.write()
    }

    pub fn spare_parts(&self) -> [&'static str; 2] {
        parts(self.both[1 - self.own].place)
    }

    pub fn version(&self) -> u32 {
        self.both[self.own].version
    }

    fn choose(&mut self) {
        // The first one when both are the same, which only the install makes
        let newer = usize::from(self.both[1].version > self.both[0].version);
        let first;
        if let Some(under) = [newer, 1 - newer].into_iter().find(|&place| {
            let copy = self.both[place];
            let limit;
            if copy.proven {
                limit = LIMIT_PROVEN;
            } else {
                limit = LIMIT;
            }

            copy.size != 0 && copy.failed < limit
        }) {
            first = under;
        } else if self.both[0].proven == self.both[1].proven {
            // With only the newer one starting over, the other would never get another turn, and it may be the only one
            // that works
            first = newer;
            self.both.iter_mut().for_each(|copy| copy.failed = 0);
        } else {
            first = usize::from(self.both[1].proven);
            self.both[first].failed = 0;
        }

        if first == 1 {
            self.both.swap(0, 1);
            self.own = 1 - self.own;
        }
    }

    fn place(&mut self, record: &[u8]) -> io::Result<()> {
        // One where a cut left something isn't blank, and takes no record
        for _ in 0..BLOCK / SIZE {
            self.end += SIZE;
            if self.end.is_multiple_of(BLOCK) {
                // The newest one is in the block that's full
                self.end %= 2 * BLOCK;
                self.flash.erase(self.end / BLOCK)?;
            }
            if flash::write_and_compare(&mut self.flash, self.end, record)? {
                return Ok(());
            }
        }

        Err(io::Error::other("no place takes the record"))
    }

    fn write(&mut self) -> io::Result<()> {
        self.choose();
        self.number += 1;

        let [first, other] = self.both;
        let mut record = vec![self.number];
        for copy in [first, other] {
            record.extend([copy.place, copy.size, copy.checksum]);
        }
        for copy in [first, other] {
            record.extend([copy.version, copy.failed, copy.proven.into()]);
        }
        record.extend([self.tried, 0]);
        let mut bytes: Vec<_> = record.iter().flat_map(|number| number.to_le_bytes()).collect();
        bytes.extend(flash::checksum(&bytes).to_le_bytes());

        let newest = self.end;
        let placed = self.place(&bytes);
        if placed.is_err() {
            // The next one tries the same places, so the block with the newest is never erased
            self.end = newest;
        }

        placed
    }
}

fn parts(place: u32) -> [&'static str; 2] {
    PARTS.into_iter().find(|(linux, _)| *linux == place).unwrap().1
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::flash::tests::Pretend;

    const A: u32 = PARTS[0].0;
    const B: u32 = PARTS[1].0;

    // How a copy behaves
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    enum Kind {
        Good,
        HangsEarly,
        HangsLate,
        NeverReachesCarPlay,
    }

    // The loader's part of a start: which copy, and whether that's its second try in a row
    type Start = Option<(u32, bool)>;

    // All that a power-up depends on: how A and B behave, and the record. START is only left over without a loss of
    // power
    #[derive(Clone)]
    struct Dongle {
        flash: Pretend,
        kinds: [Kind; 2],
    }

    impl Dongle {
        // What the install tool writes
        fn new() -> Self {
            let mut dongle = Self { kinds: [Kind::Good; 2], flash: Pretend::new(2) };
            let software = |place| Software { place, size: 1, version: 1, ..Software::default() };
            dongle.write([software(A), software(B)]);

            dongle
        }

        // By the one of them that's whole
        fn both(&self) -> [Software; 2] {
            [A, B].into_iter().find_map(|place| Copies::open(self.flash.clone(), place).ok()).unwrap().both
        }

        fn copies(&self, place: u32) -> Copies<Pretend> {
            Copies::open(self.flash.clone(), place).unwrap()
        }

        fn kind(&self, place: u32) -> Kind {
            self.kinds[usize::from(place == B)]
        }

        // Whether CarPlay ran, and whether it ended in USB recovery
        fn power_up(&mut self, somebody: bool, mut start: Start) -> (bool, bool) {
            for _ in 0..3 {
                let both = self.both();
                let again = start.is_some_and(|(_, second)| !second);
                let place;
                if again && start.unwrap().0 == both[0].place && both[1].size != 0 {
                    place = both[1].place;
                } else {
                    place = both[0].place;
                }
                let before = start.replace((place, again));

                let kind = self.kind(place);
                if kind != Kind::HangsEarly {
                    let mut copies = self.copies(place);
                    // What the clock chip's word says in init.rs
                    let uncounted = before.is_some_and(|(other, second)| {
                        !second && other != place && self.kind(other) == Kind::HangsEarly
                    });
                    copies.count(uncounted).unwrap();
                    if kind == Kind::Good {
                        if somebody {
                            copies.ran().unwrap();
                        } else {
                            copies.ready().unwrap();
                        }
                    }
                    self.flash = copies.flash;
                }
                if matches!(kind, Kind::Good | Kind::NeverReachesCarPlay) {
                    return (kind == Kind::Good && somebody, false);
                }
                if again {
                    return (false, true);
                }
            }

            panic!("the loader never starts three times in one power-up");
        }

        // What decides about all that comes later
        fn state(&self) -> ([Kind; 2], [Software; 2]) {
            (self.kinds, self.both())
        }

        // While the copy at `running` runs, the other one is emptied, and then gets a newer version. One that's empty
        // behaves like none
        fn updated(&self, running: u32, kind: Kind) -> Option<[Self; 2]> {
            let mut copies = self.copies(running);
            let version = copies.highest()? + 1;

            copies.replace(0, 0, 0).unwrap();
            let mut emptied = Self { flash: copies.flash.clone(), ..self.clone() };
            emptied.kinds[usize::from(running == A)] = Kind::HangsEarly;

            copies.replace(0, 1, version).unwrap();
            let mut new = Self { flash: copies.flash, ..self.clone() };
            new.kinds[usize::from(running == A)] = kind;

            Some([emptied, new])
        }

        fn write(&mut self, both: [Software; 2]) {
            let flash = self.flash.clone();
            let mut copies = Copies { own: 0, end: 2 * BLOCK - SIZE, number: 0, tried: 1, flash, both };
            copies.write().unwrap();
            self.flash = copies.flash;
        }
    }

    #[test]
    fn a_cut_at_any_byte_leaves_a_whole_record() {
        let mut dongle = Dongle::new();
        // Up to the last place of the block, so that the next one needs the other block
        while dongle.copies(A).end + SIZE < BLOCK {
            dongle.power_up(false, None);
        }

        for left in (0..BLOCK).step_by(4099).chain(BLOCK - 2..=BLOCK + SIZE) {
            let mut copies = dongle.copies(A);
            let before = copies.number;
            copies.flash.left = left;
            let _ = copies.count(false);

            let flash = Pretend { left: usize::MAX, ..copies.flash };
            let mut after = Copies::open(flash, A).unwrap();
            assert!([before, before + 1].contains(&after.number), "{left}");
            after.count(false).unwrap();
            let again = Copies::open(after.flash.clone(), A).unwrap();
            assert_eq!((again.number, again.both), (after.number, after.both), "{left}");
        }
    }

    #[test]
    fn a_damaged_block_never_costs_the_newest_record() {
        let mut dongle = Dongle::new();
        while dongle.copies(A).end + SIZE < BLOCK {
            dongle.power_up(false, None);
        }
        let mut copies = dongle.copies(A);
        let failed = copies.both[copies.own].failed;
        let good = copies.flash.data[..BLOCK].to_vec();

        copies.flash.dead = BLOCK..2 * BLOCK;
        for _ in 0..2 {
            assert!(copies.count(false).is_err());
            assert_eq!(copies.flash.data[..BLOCK], good);
        }

        // Once it works again, the next record has all of them
        copies.flash.dead = 0..0;
        copies.count(false).unwrap();
        let after = Copies::open(copies.flash, A).unwrap();
        assert_eq!(after.both[after.own].failed, failed + 3);
    }

    #[test]
    fn a_linux_that_the_loader_did_not_start_is_no_copy() {
        assert!(Copies::open(Dongle::new().flash, 0).is_err());
        assert!(Copies::open(Pretend::new(2), A).is_err());
    }

    #[test]
    fn a_new_version_that_never_reaches_carplay_gets_five_starts() {
        let mut dongle = Dongle::new();
        dongle.power_up(true, None);
        let [_, mut dongle] = dongle.updated(A, Kind::NeverReachesCarPlay).unwrap();

        let ran: Vec<_> = (0..8).map(|_| dongle.power_up(true, None).0).collect();

        assert_eq!(ran, [false, false, false, false, false, true, true, true]);
    }

    #[test]
    fn an_update_has_to_be_above_all_there_were() {
        let dongle = Dongle::new();
        assert_eq!(dongle.copies(A).highest(), Some(1));

        // One that never got as far as our programs wasn't tried, by what they know
        let [emptied, mut dongle] = dongle.updated(A, Kind::HangsEarly).unwrap();
        assert_eq!(emptied.copies(A).highest(), Some(1));
        dongle.power_up(true, None);
        assert_eq!(dongle.copies(A).highest(), Some(2));

        // And nothing goes over the only copy that CarPlay ran on
        assert_eq!(dongle.copies(B).highest(), None);
    }

    #[test]
    fn every_order_of_starts_and_updates_comes_back_to_carplay() {
        let first = Dongle::new();
        let mut seen = HashSet::from([format!("{:?}", first.state())]);
        let mut todo = vec![first];

        while let Some(dongle) = todo.pop() {
            let both = dongle.both();
            let mut next = Vec::new();
            // Also after a cut that leaves the clock chip's words, as each copy's unfinished first try
            for start in [None, Some((both[0].place, false))] {
                for somebody in [false, true] {
                    let mut after = dongle.clone();
                    after.power_up(somebody, start);
                    next.push(after);
                }
            }
            for copy in both.iter().filter(|copy| {
                matches!(dongle.kind(copy.place), Kind::Good | Kind::NeverReachesCarPlay)
            }) {
                next.extend([Kind::Good, Kind::HangsEarly, Kind::HangsLate, Kind::NeverReachesCarPlay].into_iter()
                    .filter_map(|kind| dongle.updated(copy.place, kind)).flatten());
            }
            for mut after in next {
                // Only which one is newer matters, so that this comes to an end
                let mut both = after.both();
                let newer = both[1].version > both[0].version;
                both[0].version = 1 + u32::from(!newer);
                both[1].version = 1 + u32::from(newer);
                both.iter_mut().for_each(|copy| copy.failed = copy.failed.min(LIMIT));
                after.flash = Pretend::new(2);
                after.write(both);
                if seen.insert(format!("{:?}", after.state())) {
                    todo.push(after);
                }
            }

            if both.iter().any(|copy| dongle.kind(copy.place) == Kind::Good) {
                let mut now = dongle.clone();
                let starts = (1..).find(|_| {
                    let (ran, recovery) = now.power_up(true, None);
                    assert!(!recovery, "{:?}", dongle.state());
                    ran
                }).unwrap();
                // The most that any state here takes (counted)
                assert!(starts <= 11, "{starts} starts for {:?}", dongle.state());
                let proven = both.iter().any(|copy| copy.proven);
                assert!(starts <= 6 || !proven, "{starts} starts for {:?}", dongle.state());
            } else {
                assert!(both.iter().all(|copy| !copy.proven), "{:?}", dongle.state());
            }
        }

        assert!(seen.len() > 500, "{} states", seen.len());
    }

    #[test]
    fn finds_the_newest_record_in_either_block() {
        let mut copies = Dongle::new().copies(A);
        for _ in 0..2 {
            for _ in 0..BLOCK / SIZE {
                copies.count(false).unwrap();
            }

            let found = Copies::open(copies.flash.clone(), A).unwrap();
            assert_eq!((found.end, found.number), (copies.end, copies.number));
        }
    }

    #[test]
    fn many_starts_without_an_iphone_change_nothing() {
        let mut dongle = Dongle::new();
        dongle.power_up(true, None);

        // More than both blocks have room for, with two records each
        for _ in 0..1100 {
            assert_eq!(dongle.power_up(false, None), (false, false));
        }

        let copies = dongle.copies(A);
        assert_eq!(copies.both[copies.own].failed, 0);
        assert_eq!(copies.own, 0);
    }
}
