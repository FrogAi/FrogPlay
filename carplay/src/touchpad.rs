//! The car's touchpad and the two buttons at it, which move our settings page.

use std::mem;

use crate::plist::Value;

// The Lexus's names for them
const BUTTONS: &str = "Touchpad Button";
const TOUCHPAD: &str = "SingleTouch Touchpad";

// Their bits
const BACK: u8 = 2;
const PRESS: u8 = 1;

// How far a finger goes for its first step and for each one after that, of the 255 that a touchpad has across and down
// (measured in an iPhone's CarPlay)
const FIRST: i32 = 65;
const MORE: i32 = 110;

#[derive(Debug, PartialEq)]
pub enum Hand {
    Back,
    Press,
    /// To the right and down, or the other way with -1
    Step([i32; 2]),
}

pub struct Touchpad {
    /// Its name in this session
    pub name: String,

    // Those that are down
    pressed: u8,

    buttons: String,
    // Where the next step begins, and how far that one is
    finger: Option<([i32; 2], i32)>,
}

impl Touchpad {
    /// The one that the `car` says it has
    pub fn of(car: &Value) -> Option<Self> {
        let find = |name: &str| {
            let control =
                car.get("hidDevices")?.list().iter().find(|control| control.get("name") == Some(&name.into()))?;

            Some(control.get("uuid")?.text()?.to_string())
        };

        Some(Self { name: find(TOUCHPAD)?, pressed: 0, buttons: find(BUTTONS)?, finger: None })
    }

    /// What a `report` of the car's `control` comes to
    pub fn hear(&mut self, control: &str, report: &[u8]) -> Option<Hand> {
        match report {
            [down] if control == self.buttons => {
                let new = down & !mem::replace(&mut self.pressed, *down);
                if new & BACK != 0 {
                    return Some(Hand::Back);
                }

                (new & PRESS != 0).then_some(Hand::Press)
            }
            [down, across, 0, below, 0] if control == self.name => {
                if down & 1 == 0 {
                    self.finger = None;
                    return None;
                }

                let place = [*across, *below].map(i32::from);
                let (from, step) = *self.finger.get_or_insert((place, FIRST));
                let [x, y] = [place[0] - from[0], place[1] - from[1]];
                if x.abs().max(y.abs()) < step {
                    return None;
                }
                self.finger = Some((place, MORE));
                if x.abs() > y.abs() {
                    return Some(Hand::Step([x.signum(), 0]));
                }

                Some(Hand::Step([0, y.signum()]))
            }
            _ => None,
        }
    }

    pub fn is(&self, control: &str) -> bool {
        control == self.buttons || control == self.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plist::map;

    fn touchpad() -> Touchpad {
        let control = |name: &str, uuid: &str| map([("name", name.into()), ("uuid", uuid.into())]);

        Touchpad::of(&map([("hidDevices", vec![control(TOUCHPAD, "pad"), control(BUTTONS, "keys")].into())])).unwrap()
    }

    #[test]
    fn a_button_counts_once() {
        let mut touchpad = touchpad();
        let heard = [1, 1, 0, 1, 3, 0].map(|report| touchpad.hear("keys", &[report]));

        assert_eq!(heard, [Some(Hand::Press), None, None, Some(Hand::Press), Some(Hand::Back), None]);
    }

    #[test]
    fn a_car_without_both() {
        let control = map([("name", TOUCHPAD.into()), ("uuid", "pad".into())]);

        assert!(Touchpad::of(&map([("hidDevices", vec![control].into())])).is_none());
    }

    #[test]
    fn a_finger_steps() {
        let mut touchpad = touchpad();
        let mut touch = |down, x, y| touchpad.hear("pad", &[down, x, 0, y, 0]);

        assert_eq!(touch(1, 100, 100), None);
        assert_eq!(touch(1, 164, 110), None);
        assert_eq!(touch(1, 170, 130), Some(Hand::Step([1, 0])));
        // The next one begins there, and is longer
        assert_eq!(touch(1, 200, 21), None);
        assert_eq!(touch(1, 150, 20), Some(Hand::Step([0, -1])));

        // A finger that comes back somewhere else hasn't moved
        assert_eq!(touch(0, 150, 20), None);
        assert_eq!(touch(1, 10, 250), None);
        assert_eq!(touch(1, 80, 250), Some(Hand::Step([1, 0])));
    }
}
