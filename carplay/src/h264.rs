//! Our own pictures for the car's screen, as H.264, in the simplest form that it has: each block of 16 by 16 pixels
//! stays as it was, goes on from the edge of the one on its left or above it, or is stored as it is. So nothing is
//! lost, and what stays or is flat takes next to nothing. The bits are from the standard, ITU-T H.264.

use std::mem;

pub const HEIGHT: usize = 480;
pub const WIDTH: usize = 1280;

const BLACK: Pixel = [0, 128, 128];
const BLOCK: usize = 16;
const COLUMNS: usize = WIDTH / BLOCK;
// A block's line, in 8 bytes each
const PART: usize = size_of::<[Pixel; BLOCK]>() / 8;
const ROWS: usize = HEIGHT / BLOCK;
// How many blocks one picture stores at most, in 115 KB. The largest picture of an iPhone's in four hours had 127
const STORED: usize = 300;

// What an iPhone sends for this size, with its colors
const SEQUENCE: [u8; 20] = [
    0x27, 0x64, 0, 0x20, 0xac, 0x13, 0x14, 0x50, 0x14, 3, 0xda, 0x6e, 2, 0x1a, 0xc, 0xd, 0xa0, 0x88, 0x46, 0x58];
// It says that the bits are packed in the simpler of the two ways, and that nothing smooths the blocks' edges
const PICTURE: [u8; 4] = [0x28, 0xce, 0x3c, 0x80];
// Each begins a picture: one that needs no other, and one that goes on from the one before
const WHOLE: u8 = 0x25;
const NEXT: u8 = 0x21;

// How a block is made. In a picture that goes on from another one, these numbers are 5 higher
const FROM_ABOVE: u32 = 1;
const FROM_LEFT: u32 = 2;
const AS_IT_IS: u32 = 25;

/// How bright it is, how blue, and how red
pub type Pixel = [u8; 3];

/// One stream of pictures
#[derive(Default)]
pub struct Film {
    // How many pictures there were
    number: u32,

    // What the car has after them
    shown: Vec<Pixel>,
}

#[derive(Default)]
struct Bits {
    // Of the last byte
    free: u32,

    bytes: Vec<u8>,
}

impl Film {
    /// The next picture on the way to these `pixels`, line by line, and whether the car has all of them then. The first
    /// one is black
    pub fn picture(&mut self, pixels: &[Pixel]) -> (Vec<u8>, bool) {
        let is_first = self.number == 0;
        let mut is_whole = !is_first;

        // How many more blocks may be stored, and how many in a row stay as they are
        let mut room = STORED;
        let mut same = 0;
        let mut stored = [false; COLUMNS * ROWS];
        let mut stays = [!is_first; COLUMNS * ROWS];

        let kinds;
        let mut bits = Bits::default();
        // The first block, and which kinds of blocks come. Then the settings above, and which picture this is
        if is_first {
            self.shown = vec![BLACK; WIDTH * HEIGHT];
            kinds = 0;
            bits.bytes.push(WHOLE);
            bits.put("100010001");
            bits.count(0, 12);
            bits.put("1");
            bits.count(0, 13);
            bits.put("00");
        } else {
            // Each line is copied first, since only that reads the memory ahead, and slices are compared byte by byte
            let mut lines = [[BLACK; WIDTH]; 2];
            for (line, (shown, new)) in self.shown.chunks(WIDTH).zip(pixels.chunks(WIDTH)).enumerate() {
                lines[0].copy_from_slice(shown);
                lines[1].copy_from_slice(new);
                let [shown, new] = lines.each_ref().map(|line| line.as_flattened().as_chunks::<8>().0);
                for (column, (shown, new)) in shown.chunks(PART).zip(new.chunks(PART)).enumerate() {
                    stays[line / BLOCK * COLUMNS + column] &= shown.iter().eq(new);
                }
            }
            kinds = 5;
            bits.bytes.push(NEXT);
            bits.put("1001101");
            bits.count(self.number, 12);
            bits.count(2 * self.number, 13);
            bits.put("000");
        }
        // Again that nothing smooths the edges
        bits.put("1010");

        for at in 0..stored.len() {
            let (column, row) = (at % COLUMNS, at / COLUMNS);
            let first = (row * WIDTH + column) * BLOCK;
            if !is_first {
                if stays[at] || room == 0 {
                    is_whole &= stays[at];
                    same += 1;
                    continue;
                }
                for line in (first..).step_by(WIDTH).take(BLOCK).map(|line| line..line + BLOCK) {
                    self.shown[line.clone()].copy_from_slice(&pixels[line]);
                }
                bits.number(mem::take(&mut same));
            }

            // Of the colors, four pixels share one, so two before the block have to be the same too
            if column > 0 && (is_first || self.goes_on(first - 1, 1, BLOCK + 1, BLOCK)) {
                bits.number(kinds + FROM_LEFT);
                bits.put("0101");
            } else if row > 0 && self.goes_on(first - WIDTH, WIDTH, BLOCK, BLOCK + 1) {
                bits.number(kinds + FROM_ABOVE);
                bits.put("0111");
            } else {
                bits.number(kinds + AS_IT_IS);
                bits.store(&self.shown[first..]);
                room -= 1;
                stored[at] = true;
                continue;
            }

            // That nothing is added. How that's said goes by the blocks around it
            if column > 0 && stored[at - 1] || row > 0 && stored[at - COLUMNS] {
                bits.put("000011");
            } else {
                bits.put("1");
            }
        }
        if same > 0 {
            bits.number(same);
        }
        bits.put("1");
        self.number += 1;

        // Two zeros and a small byte would look like the beginning of the next unit
        let mut unit = Vec::with_capacity(bits.bytes.len() + 1024);
        for byte in bits.bytes {
            if byte <= 3 && unit.ends_with(&[0, 0]) {
                unit.push(3);
            }
            unit.push(byte);
        }

        ([&(unit.len() as u32).to_be_bytes(), unit.as_slice()].concat(), is_whole)
    }

    // Whether each pixel in a field is the same as the one that's so many before it
    fn goes_on(&self, first: usize, before: usize, width: usize, height: usize) -> bool {
        (first..).step_by(WIDTH).take(height).all(|line| {
            self.shown[line..line + width] == self.shown[line - before..line - before + width]
        })
    }
}

impl Bits {
    // The last `size` bits of a number
    fn count(&mut self, number: u32, size: u32) {
        for place in (0..size).rev() {
            if self.free == 0 {
                self.bytes.push(0);
                self.free = 8;
            }
            self.free -= 1;
            *self.bytes.last_mut().unwrap() |= ((number >> place & 1) as u8) << self.free;
        }
    }

    // One that says itself how long it is
    fn number(&mut self, number: u32) {
        self.count(number + 1, 2 * (number + 1).ilog2() + 1);
    }

    fn put(&mut self, bits: &str) {
        bits.bytes().for_each(|bit| self.count(u32::from(bit), 1));
    }

    // A block's `pixels` from the next whole byte on, first how bright each is. Of the colors, four pixels share one
    fn store(&mut self, pixels: &[Pixel]) {
        self.bytes.extend(pixels.chunks(WIDTH).take(BLOCK).flat_map(|line| &line[..BLOCK]).map(|pixel| pixel[0]));
        for which in [1, 2] {
            for lines in pixels.chunks(2 * WIDTH).take(BLOCK / 2) {
                self.bytes.extend((0..BLOCK).step_by(2).map(|left| {
                    let four = [left, left + 1, WIDTH + left, WIDTH + left + 1];
                    ((four.iter().map(|place| u32::from(lines[*place][which])).sum::<u32>() + 2) / 4) as u8
                }));
            }
        }
        self.free = 0;
    }
}

/// What a car has to know before the first picture, in the form that MP4 files have it in (`avcC`), but with an
/// iPhone's end
pub fn settings() -> Vec<u8> {
    [
        &[1], &SEQUENCE[1..4], &[0xff, 0xe1, 0, SEQUENCE.len() as u8], &SEQUENCE, &[1, 0, PICTURE.len() as u8],
        &PICTURE, &[2, 0, 0, 0]].concat()
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::thread;

    use super::*;

    // Each picture on the way to the `pixels`
    fn all(film: &mut Film, pixels: &[Pixel]) -> Vec<Vec<u8>> {
        let mut coded = Vec::new();
        loop {
            let (picture, is_whole) = film.picture(pixels);
            coded.push(picture);
            if is_whole {
                return coded;
            }
        }
    }

    // The three values one behind the other, as ffmpeg gives them
    fn planes(pixels: &[Pixel]) -> Vec<u8> {
        let mut planes: Vec<u8> = pixels.iter().map(|pixel| pixel[0]).collect();
        for which in [1, 2] {
            for (y, x) in (0..HEIGHT).step_by(2).flat_map(|y| (0..WIDTH).step_by(2).map(move |x| (y, x))) {
                let sum: u32 = [(y, x), (y, x + 1), (y + 1, x), (y + 1, x + 1)]
                    .iter().map(|(y, x)| u32::from(pixels[y * WIDTH + x][which])).sum();
                planes.push(((sum + 2) / 4) as u8);
            }
        }

        planes
    }

    #[test]
    fn ffmpeg_sees_what_was_drawn() {
        // Something flat, a round thing, a corner that goes off slowly, and zeros
        let mut pixels: Vec<Pixel> = (0..WIDTH * HEIGHT).map(|place| match (place % WIDTH, place / WIDTH) {
            (x, y) if x.abs_diff(400).pow(2) + y.abs_diff(200).pow(2) < 10000 => [200, (x / 4) as u8, y as u8],
            (x, y) if x > 1000 && y > 300 => [(x + y) as u8, y as u8, x as u8],
            (1000.., ..100) => [0, 0, 0],
            _ => [43, 128, 127],
        }).collect();
        let mut film = Film::default();
        let first = all(&mut film, &pixels);
        let drawn = planes(&pixels);
        // A single pixel, and a line across all of it
        pixels[WIDTH * 250 + 700] = [255, 0, 0];
        pixels[WIDTH * 50..WIDTH * 51].fill([90, 80, 70]);
        let then = all(&mut film, &pixels);

        // None is larger than an iPhone's. What stays takes nothing, and most of the line's 80 blocks go on from the
        // left
        assert_eq!((first.len(), then.len()), (3, 1));
        assert!(first.iter().all(|picture| picture.len() < 127_000));
        assert!(then[0].len() < 6 * 384);

        let mut ffmpeg = Command::new("ffmpeg")
            .args("-v error -xerror -f h264 -i - -f rawvideo -fps_mode passthrough -".split(' '))
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let pictures = first.iter().chain(&then).map(|picture| &picture[4..]);
        let units: Vec<_> = [&SEQUENCE[..], &PICTURE].into_iter().chain(pictures)
            .flat_map(|unit| [&[0, 0, 0, 1], unit].concat()).collect();
        let mut into = ffmpeg.stdin.take().unwrap();
        let writer = thread::spawn(move || into.write_all(&units).unwrap());
        let seen = ffmpeg.wait_with_output().unwrap();
        writer.join().unwrap();

        assert!(seen.status.success());
        let seen: Vec<_> = seen.stdout.chunks(drawn.len()).collect();
        assert_eq!(seen.len(), 4);
        assert!(seen[0] == planes(&vec![BLACK; WIDTH * HEIGHT]));
        assert!(seen[2] == drawn);
        assert!(seen[3] == planes(&pixels));
    }
}
