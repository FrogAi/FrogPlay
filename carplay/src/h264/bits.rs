//! How the bits of a picture are packed: the first ones as they are, and those about its blocks by how likely each is,
//! in less than a bit where it was to be expected (the standard's part 9.3, CABAC). The numbers of places are the
//! standard's too.

use std::mem;

use super::{BLOCK, Pixel, WIDTH};

// How each place begins: its number, and a line over the pictures' quality for which bit is likely there. Some begin
// in another way where a picture goes on from another one
const PLACES: [(usize, i32, i32); 13] = [
    (11, 23, 33), (12, 23, 2), (13, 21, 0), (14, 1, 9), (17, 5, 57), (18, -13, 78), (19, -11, 65), (20, 1, 62),
    (60, 0, 41), (64, -9, 83), (65, 4, 86), (66, 0, 97), (67, -7, 72)];
const FIRST: [(usize, i32, i32); 11] = [
    (3, 20, -15), (4, 2, 54), (5, 3, 74), (6, -28, 127), (7, -23, 104), (9, -1, 54), (10, 7, 51), (85, -17, 123),
    (86, -12, 115), (87, -16, 122), (88, -11, 115)];
const NEXT: [(usize, i32, i32); 4] = [(85, -7, 92), (86, -5, 89), (87, -7, 96), (88, -13, 108)];
// The one that the pictures say they have
const QUALITY: i32 = 26;

// How much of the range the unlikely bit gets, by how sure its place is of the other one and by the range's size
const SHARES: [[u32; 4]; 63] = [
    [128, 176, 208, 240], [128, 167, 197, 227], [128, 158, 187, 216], [123, 150, 178, 205], [116, 142, 169, 195],
    [111, 135, 160, 185], [105, 128, 152, 175], [100, 122, 144, 166], [95, 116, 137, 158], [90, 110, 130, 150],
    [85, 104, 123, 142], [81, 99, 117, 135], [77, 94, 111, 128], [73, 89, 105, 122], [69, 85, 100, 116],
    [66, 80, 95, 110], [62, 76, 90, 104], [59, 72, 86, 99], [56, 69, 81, 94], [53, 65, 77, 89], [51, 62, 73, 85],
    [48, 59, 69, 80], [46, 56, 66, 76], [43, 53, 63, 72], [41, 50, 59, 69], [39, 48, 56, 65], [37, 45, 54, 62],
    [35, 43, 51, 59], [33, 41, 48, 56], [32, 39, 46, 53], [30, 37, 43, 50], [29, 35, 41, 48], [27, 33, 39, 45],
    [26, 31, 37, 43], [24, 30, 35, 41], [23, 28, 33, 39], [22, 27, 32, 37], [21, 26, 30, 35], [20, 24, 29, 33],
    [19, 23, 27, 31], [18, 22, 26, 30], [17, 21, 25, 28], [16, 20, 23, 27], [15, 19, 22, 25], [14, 18, 21, 24],
    [14, 17, 20, 23], [13, 16, 19, 22], [12, 15, 18, 21], [12, 14, 17, 20], [11, 14, 16, 19], [11, 13, 15, 18],
    [10, 12, 15, 17], [10, 12, 14, 16], [9, 11, 13, 15], [9, 11, 12, 14], [8, 10, 12, 14], [8, 9, 11, 13],
    [7, 9, 11, 12], [7, 9, 10, 12], [7, 8, 10, 11], [6, 8, 9, 11], [6, 7, 9, 10], [6, 7, 8, 9]];
// How sure it is once the unlikely bit came
const DOUBTS: [usize; 63] = [
    0, 0, 1, 2, 2, 4, 4, 5, 6, 7, 8, 9, 9, 11, 11, 12, 13, 13, 15, 15, 16, 16, 18, 18, 19, 19, 21, 21, 22, 22, 23, 24,
    24, 25, 26, 26, 27, 27, 28, 29, 29, 30, 30, 30, 31, 32, 32, 33, 33, 33, 34, 34, 35, 35, 35, 36, 36, 36, 37, 37, 37,
    38, 38];

pub struct Bits {
    // Whether the next one that's packed is the first, which says nothing
    is_first: bool,

    // Of the last byte
    free: u32,
    low: u32,
    // How many wait, since they're the opposite of the next one that's clear
    open: u32,
    range: u32,

    pub bytes: Vec<u8>,
    // Which bit is likely at each place, and how sure that is
    places: [(bool, usize); 89],
}

impl Bits {
    /// Of a picture that needs no other, or of one that goes on from the one before
    pub fn new(is_whole: bool) -> Self {
        let mut bits =
            Self { is_first: true, free: 0, low: 0, open: 0, range: 510, bytes: vec![], places: [(false, 0); 89] };

        let others: &[_];
        if is_whole {
            others = &FIRST;
        } else {
            others = &NEXT;
        }
        for (place, slope, start) in PLACES.iter().chain(others) {
            let state = (((slope * QUALITY) >> 4) + start).clamp(1, 126) as usize;
            bits.places[*place] = match state.checked_sub(64) {
                Some(sure) => (true, sure),
                None => (false, 63 - state),
            };
        }

        bits
    }

    /// The last `size` bits of a number, as they are
    pub fn count(&mut self, number: u32, size: u32) {
        for place in (0..size).rev() {
            if self.free == 0 {
                self.bytes.push(0);
                self.free = 8;
            }
            self.free -= 1;
            *self.bytes.last_mut().unwrap() |= ((number >> place & 1) as u8) << self.free;
        }
    }

    /// Says, packed, whether this is the end of them, which has to come before anything that isn't packed
    pub fn end(&mut self, is_end: bool) {
        self.range -= 2;
        if is_end {
            self.low += self.range;
            self.range = 2;
        }
        self.widen();

        if is_end {
            self.settle(self.low >> 9 & 1);
            self.count(self.low >> 7 | 1, 2);
        }
    }

    /// Ones up to the next whole byte, where what's packed begins
    pub fn fill(&mut self) {
        self.count(u32::MAX, self.free);
    }

    /// One bit, packed by what came at its `place` before
    pub fn pack(&mut self, place: usize, bit: bool) {
        let (likely, sure) = &mut self.places[place];
        let share = SHARES[*sure][(self.range >> 6 & 3) as usize];

        self.range -= share;
        if bit == *likely {
            *sure = (*sure + 1).min(SHARES.len() - 1);
        } else {
            self.low += self.range;
            self.range = share;
            *likely ^= *sure == 0;
            *sure = DOUBTS[*sure];
        }
        self.widen();
    }

    pub fn put(&mut self, bits: &str) {
        bits.bytes().for_each(|bit| self.count(u32::from(bit), 1));
    }

    /// A block's `pixels` from the next whole byte on, first how bright each is. Of the colors, four pixels share one.
    /// What's packed begins anew behind them
    pub fn store(&mut self, pixels: &[Pixel]) {
        self.bytes.extend(pixels.chunks(WIDTH).take(BLOCK).flat_map(|line| &line[..BLOCK]).map(|pixel| pixel[0]));
        for which in [1, 2] {
            for lines in pixels.chunks(2 * WIDTH).take(BLOCK / 2) {
                self.bytes.extend((0..BLOCK).step_by(2).map(|left| {
                    let four = [left, left + 1, WIDTH + left, WIDTH + left + 1];
                    ((four.iter().map(|place| u32::from(lines[*place][which])).sum::<u32>() + 2) / 4) as u8
                }));
            }
        }

        self.is_first = true;
        self.free = 0;
        self.low = 0;
        self.range = 510;
    }

    fn settle(&mut self, bit: u32) {
        if !mem::take(&mut self.is_first) {
            self.count(bit, 1);
        }
        for _ in 0..mem::take(&mut self.open) {
            self.count(1 - bit, 1);
        }
    }

    // Gives out what's clear by now, until the range is large enough for the next one
    fn widen(&mut self) {
        while self.range < 256 {
            match self.low {
                ..256 => self.settle(0),
                256..512 => {
                    self.low -= 256;
                    self.open += 1;
                }
                _ => {
                    self.low -= 512;
                    self.settle(1);
                }
            }
            self.low <<= 1;
            self.range <<= 1;
        }
    }
}
