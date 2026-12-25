//! Draws ahead what our page on the car's screen is put together from: each letter in each of its styles, and the
//! pictures in the folder `art`. Of each it keeps how much of every pixel is covered, in one file named `stamps`, since
//! the page picks the colors (carplay/src/page/canvas.rs). The icon becomes a picture of its own in each of its sizes.
//! It takes the font's file and the folder that all of it goes into.

use std::error::Error;
use std::ops::Range;
use std::path::Path;
use std::{env, fs};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::fontdb::Database;
use resvg::usvg::{FontdbResolver, Options, Resolvers, Tree};

// The sizes that the Lexus has for its own icon
const ICONS: [u32; 3] = [120, 180, 256];

// Weight, size, and whether the names of an iPhone and a Wi-Fi are written in it
const STYLES: [(u32, u32, bool); 5] =
    [(400, 22, true), (500, 22, false), (500, 23, false), (500, 26, true), (600, 27, false)];
// Beside the plain letters, what our English has, and what names in Western and Central Europe have
const ENGLISH: &str = "‘’“”…";
const EUROPE: [char; 2] = ['¡', 'ſ'];
// How many pixels closer to each other the letters are than the font has them, as in the picked design
const CLOSER: f32 = 0.26;
// How many pixels closer or further apart two letters are at the least to be named. Less is hardly seen, since each
// stands on a whole one
const LEAST: f32 = 0.5;
// Where a letter begins on its picture, whose sides are twice as long. None goes further
const BEGIN: i32 = 40;

struct Artist<'fonts> {
    options: Options,
    resolvers: Resolvers<'fonts>,
}

impl Artist<'_> {
    /// How far on the next letter begins behind the `letters`
    fn advance(&self, letters: &str, weight: u32, size: u32) -> Result<f32, Box<dyn Error>> {
        // A space has a width only between two others
        let with = self.write(&format!("|{letters}|"), weight, size)?;
        let without = self.write("||", weight, size)?;
        let [with, without] = [with, without].map(|text| text.root().children()[0].abs_bounding_box().unwrap().width());

        Ok(with - without - CLOSER * letters.chars().count() as f32)
    }

    fn read(&self, svg: &str) -> Result<Tree, Box<dyn Error>> {
        Ok(Tree::from_str(svg, &self.options, &self.resolvers)?)
    }

    fn write(&self, text: &str, weight: u32, size: u32) -> Result<Tree, Box<dyn Error>> {
        let text: String = text.chars().map(|letter| format!("&#{};", u32::from(letter))).collect();

        self.read(&format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='{0}' height='{0}'><text x='{BEGIN}' y='{BEGIN}' \
            font-family='Inter' font-optical-sizing='none' font-size='{size}' font-weight='{weight}'>{text}</text>\
            </svg>", 2 * BEGIN))
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let [font, folder] = [1, 2].map(|number| env::args().nth(number).unwrap());
    let fonts = FontdbResolver::new(move || {
        let mut fonts = Database::new();
        fonts.load_font_file(font).unwrap();
        fonts
    });
    let artist = Artist { options: Options::default(), resolvers: Resolvers { font: &fonts, ..Default::default() } };
    let folder = Path::new(&folder);

    let mut stamps = vec![];
    let mut add = |name: &str, stamp: Vec<u8>| {
        stamps.push(name.len() as u8);
        stamps.extend(name.as_bytes());
        stamps.extend(stamp);
    };
    for (weight, size, has_names) in STYLES {
        let mut letters: Vec<_> = (' '..='~').chain(ENGLISH.chars()).map(String::from).collect();
        let advances =
            letters.iter().map(|letter| artist.advance(letter, weight, size)).collect::<Result<Vec<_>, _>>()?;
        // Two letters may stand closer to each other than each does to the rest
        for (first, first_advance) in letters.iter().zip(&advances) {
            for (second, second_advance) in letters.iter().zip(&advances) {
                let pair = format!("{first}{second}");
                let closer = artist.advance(&pair, weight, size)? - first_advance - second_advance;
                if closer.abs() >= LEAST {
                    add(&format!("{weight} {size} {pair}"), stamp(&Pixmap::new(1, 1).unwrap(), 0, closer));
                }
            }
        }

        if has_names {
            letters.extend((EUROPE[0]..=EUROPE[1]).map(String::from));
        }
        for letter in letters {
            let picture = draw(&artist.write(&letter, weight, size)?, 1.0);
            add(&format!("{weight} {size} {letter}"), stamp(&picture, BEGIN, artist.advance(&letter, weight, size)?));
        }
    }

    let mut files = fs::read_dir("art")?.map(|entry| Ok(entry?.path())).collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    files.sort();
    for file in files {
        let art = artist.read(&fs::read_to_string(&file)?)?;
        let name = file.file_stem().unwrap().to_str().unwrap();
        if name != "icon" {
            add(name, stamp(&draw(&art, 1.0), 0, 0.0));
            continue;
        }
        for size in ICONS {
            draw(&art, size as f32 / art.size().width()).save_png(folder.join(format!("icon-{size}.png")))?;
        }
    }
    fs::write(folder.join("stamps"), stamps)?;

    Ok(())
}

fn draw(art: &Tree, scale: f32) -> Pixmap {
    let [width, height] = [art.size().width(), art.size().height()].map(|side| (side * scale).round() as u32);
    let mut picture = Pixmap::new(width, height).unwrap();
    resvg::render(art, Transform::from_scale(scale, scale), &mut picture.as_mut());

    picture
}

// From the first place to the last. A space has none
fn range(places: &[usize]) -> Range<usize> {
    places.iter().min().zip(places.iter().max()).map_or(0..0, |(first, last)| *first..last + 1)
}

/// In 16 bits each: how far on the next one begins, in 64ths of a pixel, how far to the right of `begin` and below it
/// this one does, and how wide and how high it is. Then each pixel's cover, line by line
fn stamp(picture: &Pixmap, begin: i32, advance: f32) -> Vec<u8> {
    let covers: Vec<_> = picture.pixels().iter().map(|pixel| pixel.alpha()).collect();
    let width = picture.width() as usize;
    let (columns, rows): (Vec<_>, Vec<_>) = covers.iter().enumerate().filter(|(_, cover)| **cover > 0)
        .map(|(place, _)| (place % width, place / width)).unzip();
    let [columns, rows] = [range(&columns), range(&rows)];

    let numbers = [
        (advance * 64.0).round() as i32, columns.start as i32 - begin, rows.start as i32 - begin, columns.len() as i32,
        rows.len() as i32];
    let mut stamp: Vec<_> = numbers.iter().flat_map(|number| (*number as i16).to_le_bytes()).collect();
    for row in rows {
        stamp.extend(&covers[row * width..][columns.clone()]);
    }

    stamp
}
