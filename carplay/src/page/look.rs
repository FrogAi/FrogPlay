//! How our page looks, by night and by day, in the design picked from mockups on 2026-12-24. Its sizes and colors are
//! measured from an iPhone's CarPlay on a screen like the Lexus's, but for the highlight by day, which is a guess.

use crate::h264::{HEIGHT, Pixel, WIDTH};
use crate::home;
use crate::page::canvas::{Canvas, color};
use crate::page::{Item, Page, View};
use crate::pairing;
use crate::settings::Settings;

// Weight and size of the letters, as page/src/main.rs has them
const BUTTON: &str = "500 22";
const NAME: &str = "500 26";
const QUESTION: &str = "500 23";
const QUIET: &str = "400 22";
const TITLE: &str = "600 27";

const BLUE: Pixel = color(0x0a84ff);
const GREEN: Pixel = color(0x1f9d44);
const WARNING: Pixel = color(0xd70015);
const WHITE: Pixel = color(0xffffff);

struct Colors {
    art: Pixel,
    focus: Pixel,
    focus_text: Pixel,
    page: Pixel,
    quiet: Pixel,
    red: Pixel,
    row: Pixel,
    text: Pixel,

    // How much darker the page gets behind a question, of 255
    veil: u8,
}

const DAY: Colors = Colors {
    art: color(0x38393d), focus: color(0x2f3033), focus_text: WHITE, page: color(0xe9e9ee), quiet: color(0x5b5c61),
    red: color(0xc9000f), row: WHITE, text: color(0), veil: 0x66 };
const NIGHT: Colors = Colors {
    art: color(0xe9e9ec), focus: color(0xd8d8d6), focus_text: color(0), page: color(0x2b2c2e), quiet: color(0xb9babd),
    red: color(0xff7b72), row: color(0x48494b), text: WHITE, veil: 0xa8 };

struct Look<'page> {
    canvas: Canvas<'page>,
    colors: &'static Colors,
    focus: Option<Item>,
    iphone: &'page str,
    settings: &'page Settings,
}

impl Look<'_> {
    fn back(&mut self) {
        let [field, symbol] = self.field(Item::Back);

        self.canvas.fill([28, 16, 56, 56], 28, field);
        self.canvas.stamp("back", 41, 29, symbol);
    }

    // What something that can be pressed is filled with, and what's on it
    fn field(&self, item: Item) -> [Pixel; 2] {
        let is_warning = matches!(item, Item::ForgetHome | Item::ForgetIphone | Item::Restart);

        match (self.focus == Some(item), is_warning) {
            (false, false) => [self.colors.row, self.colors.text],
            (false, true) => [self.colors.row, self.colors.red],
            (true, false) => [self.colors.focus, self.colors.focus_text],
            (true, true) => [WARNING, WHITE],
        }
    }

    fn front(&mut self) {
        let Colors { art, focus, page, quiet, row, text, .. } = *self.colors;
        let settings = self.settings;

        self.back();
        for (name, color) in [("scene-links", GREEN), ("scene", art), ("scene-light", BLUE)] {
            self.canvas.stamp(name, 190, 26, color);
        }
        let columns = [
            (295, self.iphone, "Connected".into()), (640, pairing::NAME, settings.version()),
            (980, "Lexus", settings.start())];
        for (middle, name, news) in columns {
            self.write_around(&self.canvas.fit(name, NAME, 330), NAME, middle, 219, text);
            self.write_around(&news, QUIET, middle, 246, quiet);
        }

        let home;
        let updates;
        if let Some(there) = &settings.home {
            home = self.canvas.fit(&home::name(there), QUIET, 190);
            updates = switch(settings.has_updates, ["On", "Off"]);
        } else {
            home = "Not set up".into();
            updates = (false, "Needs Wi-Fi");
        }
        let buttons = [
            (Item::Menu, "car", "Lexus Menu", (false, "")),
            (Item::ForgetIphone, "iphone", "Forget iPhone", (false, "")),
            (
                Item::FullAccess, "siri", "Full Access",
                switch(settings.has_full_access, ["Also while driving", "Only when parked"])),
            (Item::Updates, "update", "Updates", updates), (Item::Home, "wifi", "Home Wi-Fi", (false, &home)),
            (Item::Restart, "restart", "Restart", (false, ""))];
        for (number, (item, symbol, name, (is_on, state))) in (0..).zip(buttons) {
            let middle = 145 + 198 * number;
            let mut disc = |radius, color| {
                self.canvas.fill([middle - radius, 334 - radius, 2 * radius, 2 * radius], radius, color);
            };

            if self.focus == Some(item) {
                disc(54, focus);
                disc(49, page);
            }
            if is_on {
                disc(44, art);
                self.canvas.stamp(symbol, middle - 23, 311, page);
            } else {
                disc(44, row);
                self.canvas.stamp(symbol, middle - 23, 311, text);
            }
            self.write_around(name, BUTTON, middle, 409, text);
            self.write_around(state, QUIET, middle, 436, quiet);
        }
    }

    fn home(&mut self) {
        let (news, what) = match (&self.settings.home, self.settings.has_updates) {
            (None, _) => ("The dongle needs your home Wi-Fi to get updates.".into(), "add it"),
            (_, is_on) => {
                let how;
                if is_on {
                    how = "The dongle gets its updates over this Wi-Fi.";
                } else {
                    how = "Updates are off. The Updates button turns them on.";
                }
                (format!("{how} {}", self.settings.last_look()), "change this Wi-Fi")
            }
        };
        let lines = [news, format!("To {what}, connect the dongle to a PC. The README shows how.")];

        self.back();
        self.write_around("Home Wi-Fi", TITLE, 640, 53, self.colors.text);
        for (foot, line) in [111, 138].into_iter().zip(lines) {
            self.canvas.write(&line, QUIET, 44, foot, self.colors.quiet);
        }
        if let Some(home) = &self.settings.home {
            let [field, text] = self.field(Item::ForgetHome);
            self.canvas.fill([28, 162, 1224, 82], 25, field);
            self.canvas.write(&format!("Forget “{}”", home::name(home)), NAME, 52, 212, text);
        }
    }

    fn question(&mut self, item: Item) {
        let there = format!("If that iPhone already has “{}” in its Bluetooth", pairing::NAME);
        let (title, lines, answer): (_, &[&str], _) = match item {
            Item::ForgetHome => (
                "Forget the home Wi-Fi?",
                &[
                    "CarPlay goes on as before, but the dongle gets no more",
                    "updates until you add a Wi-Fi on a PC again."],
                "Forget"),
            Item::ForgetIphone => (
                "Forget this iPhone?",
                &[
                    "CarPlay stops, and the dongle can then pair with any iPhone.", &there,
                    "settings, forget it there first. Then tap it to pair."],
                "Forget"),
            _ => ("Restart the dongle?", &["CarPlay stops, and comes back by itself."], "Restart"),
        };
        let height = 192 + 31 * lines.len() as i32;
        let top = (HEIGHT as i32 - height) / 2;

        self.canvas.fill([280, top, 720, height], 37, self.colors.page);
        self.write_around(title, TITLE, 640, top + 56, self.colors.text);
        for (number, line) in (0..).zip(lines) {
            self.write_around(line, QUESTION, 640, top + 97 + 31 * number, self.colors.text);
        }
        for (left, item, answer) in [(312, Item::Cancel, "Cancel"), (647, item, answer)] {
            let [field, text] = self.field(item);
            self.canvas.fill([left, top + height - 94, 321, 66], 33, field);
            self.write_around(answer, NAME, left + 160, top + height - 52, text);
        }
    }

    fn show(&mut self, view: View) {
        match view {
            View::Front => self.front(),
            View::Home => self.home(),
            View::Question(item) => self.question(item),
        }
    }

    fn write_around(&mut self, text: &str, style: &str, middle: i32, foot: i32, color: Pixel) {
        self.canvas.write(text, style, middle - self.canvas.length(text, style) / 2, foot, color);
    }
}

pub fn draw(page: &Page, settings: &Settings) -> Vec<Pixel> {
    let colors;
    if page.is_night {
        colors = &NIGHT;
    } else {
        colors = &DAY;
    }
    let mut look = Look { canvas: Canvas::new(&page.stamps), colors, focus: None, iphone: &page.iphone, settings };
    look.canvas.fill([0, 0, WIDTH as i32, HEIGHT as i32], 37, colors.page);

    let (view, item) = page.views[page.views.len() - 1];
    // It stands in front of what it was asked on
    if let View::Question(_) = view {
        look.show(page.views[page.views.len() - 2].0);
        look.canvas.darken(colors.veil);
    }
    look.focus = Some(item);
    look.show(view);

    look.canvas.pixels
}

fn switch(is_on: bool, [on, off]: [&str; 2]) -> (bool, &str) {
    if is_on {
        return (true, on);
    }

    (false, off)
}
