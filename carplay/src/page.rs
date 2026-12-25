//! Our settings page on the car's screen, which a press on our icon in the iPhone's CarPlay opens: what's on it, and
//! what the touchpad does there.

mod canvas;
mod look;

use std::fs;
use std::mem;

use crate::clock;
use crate::h264::{self, Film, HEIGHT, Pixel, WIDTH};
use crate::screen::{self, HEADER, KIND, PICTURE, SETTINGS, SIZES};
use crate::settings::Settings;
use crate::touchpad::Hand;
use canvas::Stamps;

/// What comes of a hand, and has to be done elsewhere
#[derive(Debug, PartialEq)]
pub enum Order {
    /// Back to CarPlay
    Leave,
    /// What the iPhone hears of the car's limit has changed
    Limit,
    /// To the car's own screen
    Menu,
    /// The highlight has moved, and the touchpad says so
    Vibrate,
}

// What can be highlighted and pressed
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Back,
    Cancel,
    ForgetHome,
    ForgetIphone,
    FullAccess,
    Home,
    Menu,
    Restart,
    Updates,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Front,
    Home,
    /// Whether it should really be done
    Question(Item),
}

pub struct Page {
    // Since it was drawn last
    has_changed: bool,
    is_night: bool,

    // As long as the car doesn't have all of it
    drawn: Option<Vec<Pixel>>,
    // Once the car has the settings for one
    film: Option<Film>,
    // Its name
    iphone: String,
    stamps: Stamps,
    // The newest one last, each with what's highlighted there
    views: Vec<(View, Item)>,
}

impl Page {
    /// With the `iphone`'s name
    pub fn new(iphone: String, is_night: bool, settings: &Settings) -> Self {
        Self {
            has_changed: true, is_night, drawn: None, film: None, iphone,
            stamps: Stamps::new(&fs::read(&settings.stamps).unwrap()), views: vec![(View::Front, Item::Menu)] }
    }

    pub fn hear(&mut self, hand: Hand, settings: &mut Settings) -> Option<Order> {
        match hand {
            Hand::Back => self.go_back(),
            Hand::Press => self.press(settings),
            Hand::Step(step) => self.step(step, settings),
        }
    }

    /// Whether the car doesn't have the page as it is yet
    pub fn is_busy(&self) -> bool {
        self.film.is_none() || self.has_changed || self.drawn.is_some()
    }

    /// The next step on the way there, and the packet for the car that it gives, in the iPhone's form
    pub fn picture(&mut self, settings: &Settings) -> Option<Vec<u8>> {
        if self.film.is_none() {
            self.film = Some(Film::default());
            let mut packet = packet(SETTINGS, h264::settings());
            let size = [WIDTH, HEIGHT].map(|size| (size as f32).to_le_bytes()).concat();
            SIZES.iter().for_each(|place| packet[*place..place + size.len()].copy_from_slice(&size));
            return Some(packet);
        }
        if mem::replace(&mut self.has_changed, false) {
            self.drawn = Some(look::draw(self, settings));
            return None;
        }

        let (picture, is_whole) = self.film.as_mut()?.picture(self.drawn.as_ref()?);
        if is_whole {
            self.drawn = None;
        }
        let mut packet = packet(PICTURE, picture);
        screen::set_time(&mut packet, clock::now());

        Some(packet)
    }

    pub fn set_night(&mut self, is_night: bool) {
        self.has_changed |= is_night != self.is_night;
        self.is_night = is_night;
    }

    /// In a new stream, where nothing of it has been yet
    pub fn start_over(&mut self) {
        self.has_changed = true;
        self.film = None;
    }

    fn go_back(&mut self) -> Option<Order> {
        if self.views.len() == 1 {
            return Some(Order::Leave);
        }

        self.views.pop();
        self.has_changed = true;
        None
    }

    fn open(&mut self, view: View, item: Item) {
        self.views.push((view, item));
        self.has_changed = true;
    }

    fn press(&mut self, settings: &mut Settings) -> Option<Order> {
        match self.views[self.views.len() - 1] {
            (_, Item::Back | Item::Cancel) => return self.go_back(),
            (_, Item::FullAccess) => {
                settings.has_full_access = !settings.has_full_access;
                self.has_changed = true;
                return Some(Order::Limit);
            }
            (_, Item::Menu) => return Some(Order::Menu),
            (_, Item::Updates) if settings.home.is_some() => {
                settings.has_updates = !settings.has_updates;
                self.has_changed = true;
            }

            (_, Item::Home | Item::Updates) => {
                let item;
                if settings.home.is_some() {
                    item = Item::ForgetHome;
                } else {
                    item = Item::Back;
                }
                self.open(View::Home, item);
            }

            (View::Question(_), Item::ForgetHome) => {
                settings.home = None;
                self.views.truncate(self.views.len() - 2);
                self.open(View::Home, Item::Back);
            }
            (View::Question(_), item) => {
                settings.forgets_iphone = item == Item::ForgetIphone;
                settings.wants_restart = true;
            }
            (_, item) => self.open(View::Question(item), Item::Cancel),
        }

        None
    }

    // The back button is above all others
    fn step(&mut self, [right, down]: [i32; 2], settings: &Settings) -> Option<Order> {
        let (view, item) = self.views.last_mut().unwrap();
        let items: &[Item] = match view {
            View::Front => &[
                Item::Back, Item::Menu, Item::ForgetIphone, Item::FullAccess, Item::Updates, Item::Home, Item::Restart],
            View::Home if settings.home.is_some() => &[Item::Back, Item::ForgetHome],
            View::Home => &[Item::Back],
            View::Question(asked) => &[Item::Cancel, *asked],
        };
        let place = items.iter().position(|there| there == item).unwrap();

        let next = match (down, items[0]) {
            (0, _) => place.saturating_add_signed(right as isize),
            (-1, Item::Back) => 0,
            (1, Item::Back) => place.max(1),
            _ => place,
        }.min(items.len() - 1);
        if next == place {
            return None;
        }

        *item = items[next];
        self.has_changed = true;
        Some(Order::Vibrate)
    }
}

fn packet(kind: u8, body: Vec<u8>) -> Vec<u8> {
    let mut packet = vec![0; HEADER];
    packet[..KIND].copy_from_slice(&(body.len() as u32).to_le_bytes());
    packet[KIND] = kind;
    packet.extend(body);

    packet
}

#[cfg(test)]
mod tests {
    use std::iter;

    use super::*;

    const DOWN: Hand = Hand::Step([0, 1]);
    const LEFT: Hand = Hand::Step([-1, 0]);
    const RIGHT: Hand = Hand::Step([1, 0]);
    const UP: Hand = Hand::Step([0, -1]);

    fn page() -> Page {
        Page {
            has_changed: false, is_night: false, drawn: None, film: None, iphone: String::new(),
            stamps: Stamps::new(&[]), views: vec![(View::Front, Item::Menu)] }
    }

    fn with_home() -> Settings {
        Settings { home: Some(vec![7; 40]), ..Settings::default() }
    }

    // What each of the hands leads to
    fn do_all<const COUNT: usize>(
        page: &mut Page, settings: &mut Settings, hands: [Hand; COUNT]) -> [Option<Order>; COUNT] {
        hands.map(|hand| page.hear(hand, settings))
    }

    #[test]
    fn a_finger_stops_at_the_ends() {
        let mut page = page();
        let mut settings = Settings::default();

        assert_eq!(do_all(&mut page, &mut settings, [DOWN, LEFT, LEFT, UP]), [None, Some(Order::Vibrate), None, None]);
        assert!(page.has_changed);
        assert_eq!(page.views, [(View::Front, Item::Back)]);

        do_all(&mut page, &mut settings, [DOWN, RIGHT, RIGHT, RIGHT, RIGHT, RIGHT]);
        assert_eq!(page.views, [(View::Front, Item::Restart)]);
        assert_eq!(do_all(&mut page, &mut settings, [RIGHT, UP]), [None, Some(Order::Vibrate)]);
        assert_eq!(page.views, [(View::Front, Item::Back)]);
    }

    #[test]
    fn comes_in_steps() {
        let question = (View::Question(Item::Restart), Item::Cancel);
        let mut page = Page { has_changed: true, views: vec![question; 2], ..page() };
        let settings = Settings::default();

        let steps: Vec<_> = iter::from_fn(|| page.is_busy().then(|| page.picture(&settings).is_some())).collect();
        // The settings, the drawing, all black, and the page
        assert_eq!(steps, [true, false, true, true]);
        assert_eq!(page.picture(&settings), None);
    }

    #[test]
    fn goes_back_one_by_one() {
        let mut page = page();
        let mut settings = with_home();

        do_all(&mut page, &mut settings, [RIGHT, RIGHT, RIGHT, RIGHT, Hand::Press, Hand::Press]);
        assert_eq!(page.views.len(), 3);
        assert_eq!(
            do_all(&mut page, &mut settings, [Hand::Back, Hand::Back, Hand::Back]), [None, None, Some(Order::Leave)]);
        assert_eq!(page.views, [(View::Front, Item::Home)]);
        assert_eq!(do_all(&mut page, &mut settings, [UP, Hand::Press])[1], Some(Order::Leave));
    }

    #[test]
    fn leads_to_the_cars_own_screen() {
        assert_eq!(page().hear(Hand::Press, &mut Settings::default()), Some(Order::Menu));
    }

    #[test]
    fn nothing_is_forgotten_without_a_yes() {
        let mut page = page();
        let mut settings = Settings::default();

        do_all(&mut page, &mut settings, [RIGHT, Hand::Press, Hand::Press]);
        assert_eq!(page.views, [(View::Front, Item::ForgetIphone)]);
        assert!(!settings.forgets_iphone && !settings.wants_restart);

        do_all(&mut page, &mut settings, [Hand::Press, RIGHT, Hand::Press]);
        assert!(settings.forgets_iphone && settings.wants_restart);
    }

    #[test]
    fn restarts_and_forgets_nothing() {
        let mut settings = Settings::default();

        do_all(&mut page(), &mut settings, [RIGHT, RIGHT, RIGHT, RIGHT, RIGHT, Hand::Press, RIGHT, Hand::Press]);
        assert!(settings.wants_restart && !settings.forgets_iphone);
    }

    #[test]
    fn switches_and_the_home_wifi() {
        let mut page = page();
        let mut settings = with_home();

        do_all(&mut page, &mut settings, [RIGHT, RIGHT, Hand::Press, RIGHT, Hand::Press]);
        assert!(settings.has_full_access && settings.has_updates);
        do_all(&mut page, &mut settings, [Hand::Press, LEFT, Hand::Press]);
        assert!(!settings.has_full_access && !settings.has_updates);

        do_all(&mut page, &mut settings, [RIGHT, RIGHT, Hand::Press, Hand::Press, RIGHT, Hand::Press]);
        assert_eq!(settings.home, None);
        assert_eq!(page.views, [(View::Front, Item::Home), (View::Home, Item::Back)]);

        // Without one the switch leads there too
        do_all(&mut page, &mut settings, [Hand::Back, LEFT, Hand::Press]);
        assert!(!settings.has_updates);
        assert_eq!(page.views, [(View::Front, Item::Updates), (View::Home, Item::Back)]);
    }
}
