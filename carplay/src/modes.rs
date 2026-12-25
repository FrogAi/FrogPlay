//! Who has the screen and the sound. The iPhone decides that, and only while none is there it's decided here: the car
//! gets all it wants. The numbers are from CatPlay, LIVI and docs/lexus.md.

use crate::plist::{self, Value, map};

const NOBODY: i64 = 0;
const PHONE: i64 = 1;
const CAR: i64 = 2;

/// The screen's number. The sound's is the one behind it
pub const SCREEN: i64 = 1;

// What the car wants with one: to have it or to borrow it, or to give it back from either
const BORROW: i64 = 3;
const GIVE: i64 = 2;
const RETURN: i64 = 4;
const TAKE: i64 = 1;

pub struct Modes {
    /// What the car has a hold on, each in its own words
    pub claims: Vec<Value>,

    // Of the screen and of the sound
    owners: [i64; 2],
}

impl Modes {
    /// As the car's `description` says them
    pub fn new(description: &Value) -> Self {
        let claims = description.get("modes").and_then(|modes| modes.get("resources")).map(Value::list);

        Self { claims: claims.unwrap_or_default().to_vec(), owners: [CAR; 2] }
    }

    /// Takes what the car says in a `changeModes`
    pub fn change(&mut self, wanted: &Value) {
        let wanted = wanted.get("resources").map(Value::list).unwrap_or_default();
        for wish in wanted {
            let [Some(number), Some(what)] =
                ["resourceID", "transferType"].map(|name| wish.get(name).and_then(Value::number)) else {
                continue;
            };
            let Some((_, owner)) = (SCREEN..).zip(&mut self.owners).find(|(known, _)| *known == number) else {
                continue;
            };

            match what {
                BORROW | TAKE => {
                    *owner = CAR;
                    self.let_go(number);
                    self.claims.push(wish.clone());
                }
                GIVE | RETURN => {
                    *owner = PHONE;
                    self.let_go(number);
                }
                _ => {}
            }
        }
    }

    /// The car's hold on one of them ends
    pub fn let_go(&mut self, number: i64) {
        self.claims.retain(|claim| claim.get("resourceID").and_then(Value::number) != Some(number));
    }

    /// The iPhone left, so the car has everything again
    pub fn reset(&mut self) {
        self.owners = [CAR; 2];
    }

    /// Who has what, as an iPhone says it. Without one there's no call, nobody speaks, and no way is shown
    pub fn state(&self) -> Value {
        let state = |id: i64| map([("appStateID", id.into()), ("entity", NOBODY.into())]);
        let speech =
            map([("appStateID", 1.into()), ("entity", NOBODY.into()), ("speechMode", (-1).into())]);
        let owned = |id: i64, owner: i64| {
            map([("entity", owner.into()), ("permanentEntity", owner.into()), ("resourceID", id.into())])
        };
        let [screen, sound] = self.owners;

        map([
            ("appStates", vec![speech, state(2), state(3)].into()),
            ("resources", vec![owned(SCREEN, screen), owned(SCREEN + 1, sound)].into()),
        ])
    }
}

/// Asks an iPhone for its screen, which our page needs, or gives it back. A call may come up all the same, and whatever
/// else the iPhone's user wants of it
pub fn ask_for_screen(is_wanted: bool) -> Vec<u8> {
    let wish;
    if is_wanted {
        wish = map([
            ("borrowConstraint", 100.into()),
            ("resourceID", SCREEN.into()),
            ("takeConstraint", 500.into()),
            ("transferPriority", 500.into()),
            ("transferType", TAKE.into()),
        ]);
    } else {
        wish = map([("resourceID", SCREEN.into()), ("transferType", GIVE.into())]);
    }

    plist::write(&map([("params", map([("resources", vec![wish].into())])), ("type", "changeModes".into())]))
}

/// Whether an iPhone has the screen for good and whether it has the sound now, if that's what its `command` says
pub fn has(command: &Value) -> Option<[bool; 2]> {
    if command.get("type")?.text()? != "modesChanged" {
        return None;
    }

    let resources = command.get("params")?.get("resources")?.list();
    let has = |number: i64, how| {
        let resource = resources.iter().find(|resource| resource.get("resourceID") == Some(&number.into()))?;
        Some(resource.get(how) == Some(&PHONE.into()))
    };

    Some([has(SCREEN, "permanentEntity")?, has(SCREEN + 1, "entity")?])
}

/// The iPhone's `message`, with the word that it still has the screen: for the car our page is the iPhone's too
pub fn hide_page(message: &[u8]) -> Option<Vec<u8>> {
    let mut message = plist::read(message)?;
    if let Value::List(resources) = message.get_mut("params")?.get_mut("resources")? {
        for resource in resources.iter_mut().filter(|resource| resource.get("resourceID") == Some(&SCREEN.into())) {
            for name in ["entity", "permanentEntity"] {
                *resource.get_mut(name)? = PHONE.into();
            }
        }
    }

    Some(plist::write(&message))
}

/// Whether the car wants the screen, by what it says in a `changeModes`
pub fn wants_screen(wanted: &Value) -> bool {
    wanted.get("resources").map(Value::list).unwrap_or_default().iter().any(|wish| {
        wish.get("resourceID") == Some(&SCREEN.into())
            && [BORROW, TAKE].iter().any(|what| wish.get("transferType") == Some(&(*what).into()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owners(modes: &Modes) -> Vec<i64> {
        let state = modes.state();

        state.get("resources").unwrap().list().iter().map(|one| one.get("entity").unwrap().number().unwrap()).collect()
    }

    fn wish(number: i64, what: i64) -> Value {
        map([("resourceID", number.into()), ("transferPriority", 500.into()), ("transferType", what.into())])
    }

    #[test]
    fn an_iphone_says_what_it_has() {
        let said = |modes: &Modes| map([("params", modes.state()), ("type", "modesChanged".into())]);
        let mut modes = Modes::new(&Value::Nothing);
        assert_eq!(has(&said(&modes)), Some([false, false]));

        modes.change(&map([("resources", vec![wish(2, GIVE)].into())]));
        assert_eq!(has(&said(&modes)), Some([false, true]));
        modes.change(&map([("resources", vec![wish(1, GIVE)].into())]));
        assert_eq!(has(&said(&modes)), Some([true, true]));
        assert_eq!(has(&map([("type", "disableBluetooth".into())])), None);

        // For Siri it only borrows both
        let borrowed = [1, 2].map(|number: i64| {
            map([("entity", PHONE.into()), ("permanentEntity", CAR.into()), ("resourceID", number.into())])
        });
        let params = map([("resources", borrowed.to_vec().into())]);
        assert_eq!(has(&map([("params", params), ("type", "modesChanged".into())])), Some([false, true]));
    }

    #[test]
    fn the_car_gets_what_it_wants() {
        let resources = |wishes: Vec<Value>| map([("resources", wishes.into())]);
        let mut modes = Modes::new(&map([("modes", resources(vec![wish(1, BORROW), wish(2, TAKE)]))]));
        assert_eq!(owners(&modes), [CAR, CAR]);

        // As the Lexus gives the screen back and borrows the sound
        modes.change(&resources(vec![wish(1, RETURN), wish(2, BORROW)]));
        assert_eq!(owners(&modes), [PHONE, CAR]);
        assert_eq!(modes.claims, [wish(2, BORROW)]);

        modes.change(&resources(vec![wish(1, TAKE), wish(2, 0), wish(7, TAKE), wish(i64::MIN, TAKE)]));
        assert_eq!(owners(&modes), [CAR, CAR]);
        assert_eq!(modes.claims, [wish(2, BORROW), wish(1, TAKE)]);

        modes.change(&resources(vec![wish(1, GIVE)]));
        modes.reset();
        assert_eq!(owners(&modes), [CAR, CAR]);
        assert_eq!(modes.claims, [wish(2, BORROW)]);
    }
}
