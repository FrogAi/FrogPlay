//! What our page is drawn on, and what it's put together from: fields with round corners, and stamps, which are letters
//! and symbols that page/src/main.rs has drawn ahead.

use std::collections::HashMap;

use crate::h264::{HEIGHT, Pixel, WIDTH};

/// How far to the right and down something begins, and how wide and how high it is
pub type Area = [i32; 4];

pub struct Canvas<'stamps> {
    pub pixels: Vec<Pixel>,
    stamps: &'stamps Stamps,
}

/// By their names: a symbol's own, or a letter behind its style. Two letters there have none of their own, but how much
/// closer to each other they are
pub struct Stamps(HashMap<String, Stamp>);

struct Stamp {
    // How far on the next letter begins, in 64ths of a pixel
    advance: i32,
    // Where it begins, from the place that it goes to
    left: i32,
    top: i32,
    width: usize,

    // How much it covers of each pixel, line by line
    covers: Vec<u8>,
}

impl<'stamps> Canvas<'stamps> {
    /// All black
    pub fn new(stamps: &'stamps Stamps) -> Self {
        Self { pixels: vec![color(0); WIDTH * HEIGHT], stamps }
    }

    /// The whole canvas gets this much darker, of 255
    pub fn darken(&mut self, cover: u8) {
        // Most are like the one before
        let [mut last, mut darker] = [color(0); 2];
        for pixel in &mut self.pixels {
            if *pixel != last {
                last = *pixel;
                darker = last;
                blend(&mut darker, color(0), cover);
            }
            *pixel = darker;
        }
    }

    /// With corners of this `radius`
    pub fn fill(&mut self, [left, top, width, height]: Area, radius: i32, color: Pixel) {
        for y in 0..height {
            let first = (top + y) as usize * WIDTH + left as usize;
            let corner;
            if y.min(height - 1 - y) < radius {
                corner = radius;
            } else {
                corner = 0;
            }

            self.pixels[first + corner as usize..first + (width - corner) as usize].fill(color);
            for x in (0..corner).chain(width - corner..width) {
                // How far the pixel's middle is into the corner's square
                let [across, down] = [(x, width), (y, height)].map(|(place, size)| {
                    radius as f32 - 0.5 - place.min(size - 1 - place) as f32
                });
                let away = (across * across + down * down).sqrt();
                let cover = ((radius as f32 + 0.5 - away).clamp(0.0, 1.0) * 255.0) as u8;
                blend(&mut self.pixels[first + x as usize], color, cover);
            }
        }
    }

    /// The `text` as far as it goes in that many pixels
    pub fn fit(&self, text: &str, style: &str, width: i32) -> String {
        let mut short = text.to_string();
        let mut fitting = text.to_string();
        while self.length(&fitting, style) > width {
            short.pop();
            fitting = format!("{}…", short.trim_end());
        }

        fitting
    }

    /// In pixels
    pub fn length(&self, text: &str, style: &str) -> i32 {
        self.stamps.lay(text, style).1 / 64
    }

    pub fn stamp(&mut self, name: &str, left: i32, top: i32, color: Pixel) {
        let stamps = self.stamps;
        self.put(&stamps.0[name], left, top, color);
    }

    /// The letters stand on the line `foot`
    pub fn write(&mut self, text: &str, style: &str, left: i32, foot: i32, color: Pixel) {
        let stamps = self.stamps;
        for (letter, place) in stamps.lay(text, style).0 {
            self.put(letter, left + (place + 32) / 64, foot, color);
        }
    }

    fn put(&mut self, stamp: &Stamp, left: i32, top: i32, color: Pixel) {
        let first = (top + stamp.top) as usize * WIDTH + (left + stamp.left) as usize;
        let lines = self.pixels[first..].chunks_mut(WIDTH);
        // A space covers nothing
        for (line, covers) in lines.zip(stamp.covers.chunks(stamp.width.max(1))) {
            line.iter_mut().zip(covers).for_each(|(pixel, cover)| blend(pixel, color, *cover));
        }
    }
}

impl Stamps {
    /// In a `file` of page/src/main.rs
    pub fn new(mut file: &[u8]) -> Self {
        let mut stamps = HashMap::new();
        while let Some(length) = file.split_off_first() {
            let name = String::from_utf8_lossy(file.split_off(..usize::from(*length)).unwrap()).into();
            let [advance, left, top, width, height] =
                [0; 5].map(|_| i32::from(i16::from_le_bytes(*file.split_off(..2).unwrap().first_chunk().unwrap())));
            let covers = file.split_off(..(width * height) as usize).unwrap().into();
            stamps.insert(name, Stamp { advance, left, top, width: width as usize, covers });
        }

        Self(stamps)
    }

    // Each letter with where it begins, and where the text ends, in 64ths of a pixel. What has no stamp is left out
    fn lay(&self, text: &str, style: &str) -> (Vec<(&Stamp, i32)>, i32) {
        let mut before = ' ';
        let mut letters = Vec::new();
        let mut place = 0;
        for letter in text.chars() {
            let Some(stamp) = self.0.get(&format!("{style} {letter}")) else {
                continue;
            };
            if let Some(pair) = self.0.get(&format!("{style} {before}{letter}")) && place > 0 {
                place += pair.advance;
            }
            letters.push((stamp, place));
            before = letter;
            place += stamp.advance;
        }

        (letters, place)
    }
}

/// From RGB to what the car's screen gets (h264.rs), by the numbers in ITU-T H.273 for BT.601 with the full range
pub const fn color(rgb: u32) -> Pixel {
    let [_, red, green, blue] = rgb.to_be_bytes();
    let [red, green, blue] = [red as i32, green as i32, blue as i32];
    // In 65536ths, with a half of one for rounding
    let bright = 19595 * red + 38470 * green + 7471 * blue + 32768;
    let bluer = -11058 * red - 21710 * green + 32768 * blue + (128 << 16) + 32767;
    let redder = 32768 * red - 27439 * green - 5329 * blue + (128 << 16) + 32767;

    [(bright >> 16) as u8, (bluer >> 16) as u8, (redder >> 16) as u8]
}

fn blend(under: &mut Pixel, color: Pixel, cover: u8) {
    match i32::from(cover) {
        0 => {}
        255 => *under = color,
        cover => {
            for (under, color) in under.iter_mut().zip(color) {
                *under = ((i32::from(*under) * (255 - cover) + i32::from(color) * cover + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Of a letter or a pair that's so many pixels wide
    fn stamp(name: &str, width: i16) -> Vec<u8> {
        [&[name.len() as u8], name.as_bytes(), &(64 * width).to_le_bytes(), &[0; 8]].concat()
    }

    #[test]
    fn a_long_name_ends_early() {
        let stamps = Stamps::new(&[
            stamp("a a", 10), stamp("a b", 10), stamp("a  ", 5), stamp("a …", 8), stamp("a ab", -2)].concat());
        let canvas = Canvas::new(&stamps);

        assert_eq!(canvas.length("abba", "a"), 38);
        // Letters that aren't there take no room
        assert_eq!(canvas.length("a猫b", "a"), 18);

        assert_eq!(canvas.fit("abba", "a", 38), "abba");
        assert_eq!(canvas.fit("abba", "a", 37), "abb…");
        assert_eq!(canvas.fit("a bba", "a", 25), "a…");
    }
}
