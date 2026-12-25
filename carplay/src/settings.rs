//! What the owner can see and set on our page (page.rs). It comes from the storage, and what the page changes goes back
//! there.

use std::path::PathBuf;
use std::time::Instant;

use crate::flash::Flash;
use crate::storage::Storage;

// Their names there. A new owner's dongle has none of these
const FULL_ACCESS: &str = "full";
const HOME: &str = "home";
const LOOKED: &str = "looked";
const UPDATES: &str = "updates";
/// What an iPhone gave when it paired
pub const BLUETOOTH: &str = "iphone";
pub const CARPLAY: &str = "carplay";
const PAIRING: [&str; 2] = [BLUETOOTH, CARPLAY];

// A start that took longer than this waited for the iPhone, so that says nothing about the dongle (chosen)
const LONGEST: u64 = 60;
const DAY: i64 = 24 * 60 * 60;

#[derive(Debug, Default)]
pub struct Settings {
    /// The pairing goes, and then the dongle has to start again
    pub forgets_iphone: bool,
    /// The iPhone hears nothing of what the car doesn't allow while it's driving
    pub has_full_access: bool,
    pub has_updates: bool,
    pub wants_restart: bool,

    /// The home Wi-Fi, as home.rs has it
    pub home: Option<Vec<u8>>,
    /// The newest version that there was when the dongle looked last, and when that was, in seconds since 1970
    pub looked: Option<[u32; 2]>,
    /// The iPhone's time, in seconds since 1970, how many more it is there where the iPhone is, and when it said so
    pub now: Option<([i64; 2], Instant)>,
    /// What page/src/main.rs has drawn
    pub stamps: PathBuf,
    /// How many seconds after Linux the first picture came
    pub started: Option<u64>,
    /// Of our software, on an installed dongle
    pub version: Option<u32>,
}

impl Settings {
    /// `stamps` and `version` aren't in the storage
    pub fn new<F: Flash>(storage: &Storage<F>, stamps: PathBuf, version: Option<u32>) -> Self {
        let looked = storage.get(LOOKED).and_then(|looked| looked.as_chunks().0.try_into().ok());

        Self {
            has_full_access: storage.get(FULL_ACCESS) == Some(&[1]),
            // Whoever tells the dongle a home Wi-Fi wants them
            has_updates: storage.get(UPDATES) != Some(&[0]),

            home: storage.get(HOME).map(Into::into),
            looked: looked.map(|looked: [[u8; 4]; 2]| looked.map(u32::from_le_bytes)),
            stamps,
            version,

            ..Self::default()
        }
    }

    pub fn keep<F: Flash>(&self, storage: &mut Storage<F>) {
        storage.set(FULL_ACCESS, &[u8::from(self.has_full_access)]);
        storage.set(HOME, self.home.as_deref().unwrap_or_default());
        storage.set(LOOKED, &self.looked.map(|looked| looked.map(u32::to_le_bytes).concat()).unwrap_or_default());
        storage.set(UPDATES, &[u8::from(self.has_updates)]);
        if self.forgets_iphone {
            PAIRING.iter().for_each(|name| storage.set(name, &[]));
        }
    }

    /// When the dongle looked for an update last
    pub fn last_look(&self) -> String {
        let Some([_, then]) = self.looked else {
            return "No check yet.".into();
        };
        let Some(([now, ahead], said)) = self.now else {
            return String::new();
        };

        let now = now + said.elapsed().as_secs() as i64;
        match (now + ahead).div_euclid(DAY) - (i64::from(then) + ahead).div_euclid(DAY) {
            ..=0 => "Last check: today.".into(),
            1 => "Last check: yesterday.".into(),
            days => format!("Last check: {days} days ago."),
        }
    }

    /// How the dongle got on with this start
    pub fn start(&self) -> String {
        match self.started {
            Some(seconds) if seconds < LONGEST => format!("CarPlay took {seconds} s"),
            _ => "Connected".into(),
        }
    }

    pub fn version(&self) -> String {
        match (self.version, self.looked) {
            (Some(version), Some([newest, _])) if newest <= version => format!("Version {version}, up to date"),
            (Some(version), _) => format!("Version {version}"),
            (None, _) => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::flash::tests::Pretend;

    // Noon on 2026-12-24 in Greenwich
    const NOON: i64 = 1_798_113_600;
    const HOUR: i64 = 60 * 60;

    fn settings(storage: &Storage<Pretend>) -> Settings {
        Settings::new(storage, PathBuf::new(), Some(3))
    }

    #[test]
    fn go_and_come_back() {
        let mut storage = Storage::open(Pretend::new(2)).unwrap();
        let mut first = settings(&storage);
        assert_eq!((first.has_full_access, first.has_updates), (false, true));
        assert_eq!((&first.home, first.looked), (&None, None));

        first.has_full_access = true;
        first.has_updates = false;
        first.home = Some(vec![7; 40]);
        first.looked = Some([4, 5]);
        first.keep(&mut storage);
        let second = settings(&storage);
        assert_eq!((second.has_full_access, second.has_updates), (true, false));
        assert_eq!((second.home, second.looked), (Some(vec![7; 40]), Some([4, 5])));

        first.home = None;
        first.keep(&mut storage);
        assert_eq!(settings(&storage).home, None);
    }

    #[test]
    fn know_the_iphones_time_later_too() {
        let now = Some(([NOON, 0], Instant::now() - Duration::from_hours(12)));

        assert_eq!(
            Settings { looked: Some([3, NOON as u32]), now, ..Settings::default() }.last_look(),
            "Last check: yesterday.");
    }

    #[test]
    fn only_a_forgotten_iphone_is_gone() {
        let mut storage = Storage::open(Pretend::new(2)).unwrap();
        PAIRING.iter().for_each(|name| storage.set(name, b"a key"));
        let mut settings = settings(&storage);

        settings.keep(&mut storage);
        assert_eq!(PAIRING.map(|name| storage.get(name).is_some()), [true, true]);
        settings.forgets_iphone = true;
        settings.keep(&mut storage);
        assert_eq!(PAIRING.map(|name| storage.get(name).is_some()), [false, false]);
    }

    #[test]
    fn say_when_it_looked_last_by_the_iphones_day() {
        let looked = |ago: i64, ahead: i64| {
            let looked = Some([3, (NOON - ago * HOUR) as u32]);
            let now = Some(([NOON, ahead * HOUR], Instant::now()));

            Settings { looked, now, ..Settings::default() }.last_look()
        };

        assert_eq!(looked(12, 0), "Last check: today.");
        assert_eq!(looked(13, 0), "Last check: yesterday.");
        // 7 AM in New York, and 9 PM in Tokyo
        assert_eq!(looked(8, -5), "Last check: yesterday.");
        assert_eq!(looked(20, 9), "Last check: today.");
        assert_eq!(looked(37, 0), "Last check: 2 days ago.");
    }

    #[test]
    fn say_whether_its_the_newest() {
        let version = |newest| {
            Settings { looked: Some([newest, 0]), version: Some(3), ..Settings::default() }.version()
        };

        assert_eq!([2, 3, 4].map(version), ["Version 3, up to date", "Version 3, up to date", "Version 3"]);
    }
}
