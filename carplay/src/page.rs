//! Our settings page on the car's screen, which a press on our icon in the iPhone's CarPlay opens: what's on it, and
//! what the touchpad does there.

mod canvas;
mod look;

use std::collections::VecDeque;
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

// How many packets may wait for the car: a whole page's, with the settings and the empty picture (counted)
const ROOM: usize = 4;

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

    // As long as not all of it is packed
    drawn: Option<Vec<Pixel>>,
    film: Film,
    // Its name
    iphone: String,
    // For the car
    packets: VecDeque<Vec<u8>>,
    // From the first drawing on
    stamps: Option<Stamps>,
    // The newest one last, each with what's highlighted there
    views: Vec<(View, Item)>,
}

impl Page {
    /// With the `iphone`'s name
    pub fn new(iphone: String) -> Self {
        Self {
            has_changed: true, drawn: None, film: Film::default(), iphone, packets: [first()].into(), stamps: None,
            views: vec![(View::Front, Item::Menu)] }
    }

    pub fn hear(&mut self, hand: Hand, settings: &mut Settings) -> Option<Order> {
        match hand {
            Hand::Back => self.go_back(),
            Hand::Press => self.press(settings),
            Hand::Step(step) => self.step(step, settings),
        }
    }

    /// Whether `work` has something to do, which the car needn't be there for
    pub fn is_busy(&self) -> bool {
        (self.has_changed || self.drawn.is_some()) && self.packets.len() < ROOM
    }

    /// The next one for the car, in the iPhone's form, once the page is there as a whole. `after` is when the picture
    /// before it was from
    pub fn packet(&mut self, after: u64) -> Option<Vec<u8>> {
        if self.is_busy() {
            return None;
        }

        let mut packet = self.packets.pop_front()?;
        // It's shown now, however long it has waited. An iPhone's pictures are from up to 0.08 s ahead, measured in the
        // car
        screen::set_time(&mut packet, clock::now().max(after + 1));

        Some(packet)
    }

    /// For when it comes on the screen, where something else was until now
    pub fn start_over(&mut self) {
        self.has_changed = true;
        self.film = Film::default();
        self.packets = [first()].into();
    }

    /// The next step on the way to the page as it is now
    pub fn work(&mut self, settings: &Settings) {
        if self.stamps.is_none() {
            self.stamps = Some(Stamps::new(&fs::read(&settings.stamps).unwrap()));
        } else if mem::replace(&mut self.has_changed, false) {
            self.drawn = Some(look::draw(self, settings));
        } else if let Some(drawn) = &self.drawn {
            let (picture, is_whole) = self.film.picture(drawn);
            self.packets.push_back(packet(PICTURE, picture));
            if is_whole {
                self.drawn = None;
            }
        }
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

// What comes before its first picture
fn first() -> Vec<u8> {
    let mut packet = packet(SETTINGS, h264::settings());
    let size = [WIDTH, HEIGHT].map(|size| (size as f32).to_le_bytes()).concat();
    SIZES.iter().for_each(|place| packet[*place..place + size.len()].copy_from_slice(&size));

    packet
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

    // What each of the hands leads to
    fn do_all<const COUNT: usize>(
        page: &mut Page, settings: &mut Settings, hands: [Hand; COUNT]) -> [Option<Order>; COUNT] {
        hands.map(|hand| page.hear(hand, settings))
    }

    fn page() -> Page {
        Page { has_changed: false, stamps: Some(Stamps::new(&[])), ..Page::new(String::new()) }
    }

    fn with_home() -> Settings {
        Settings { home: Some(vec![7; 40]), ..Settings::default() }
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

        let steps: Vec<_> = iter::from_fn(|| {
            page.is_busy().then(|| {
                assert_eq!(page.packet(0), None);
                page.work(&settings);
                page.packets.len()
            })
        }).collect();
        // The drawing behind the settings, an empty one, and the page
        assert_eq!(steps, [1, 2, 3]);
        let after = clock::now() * 2;
        let packets: Vec<_> = iter::from_fn(|| page.packet(after)).collect();
        assert_eq!(packets.iter().map(|packet| packet[KIND]).collect::<Vec<_>>(), [SETTINGS, PICTURE, PICTURE]);
        assert!(packets[1..].iter().all(|packet| screen::time(packet) == Some(after + 1)));

        // A car that takes nothing for a while gets the page as it is by then
        for _ in 0..10 {
            page.has_changed = true;
            while page.is_busy() {
                page.work(&settings);
            }
        }
        assert_eq!(page.packets.len(), ROOM);
        page.packet(0);
        assert!(page.is_busy());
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
