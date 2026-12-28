//! The log of starts, as text in a ring of blocks. Each line has the number of its start and the milliseconds since
//! Linux started. When the ring is full, the oldest block goes.

use std::io;

use crate::flash::{self, BLOCK, Flash};

const BLOCKS: usize = 8;
// What the flash writes at once. Behind something that was cut off, only the next page is sure to be blank
const PAGE: usize = 256;
// When a block has less than this left, the next one is emptied ahead of time. That's about what a start with CarPlay
// takes, measured in two of them
const ROOM: usize = 8 << 10;
// The number of the block, which goes up, the number of the start that began it, and the checksum of both, since a cut
// in the middle of an erase can leave anything there
const HEAD: usize = 12;

pub struct Log<F> {
    /// The number of this start
    pub start: u32,

    block: usize,
    end: usize,
    number: u32,

    flash: F,
}

impl<F: Flash> Log<F> {
    /// Begins a new start
    pub fn open(flash: F) -> io::Result<Self> {
        let mut newest: Option<(u32, u32, usize)> = None;
        for block in 0..BLOCKS {
            let mut head = [0; HEAD];
            flash.read(block * BLOCK, &mut head)?;
            let [number, start, sum] =
                [&head[..4], &head[4..8], &head[8..]].map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()));
            if sum == flash::checksum(&head[..8]) && newest.is_none_or(|(newest, ..)| number > newest) {
                newest = Some((number, start, block));
            }
        }
        let Some((number, start, block)) = newest else {
            let mut log = Self { start: 1, block: BLOCKS - 1, end: BLOCK, number: 0, flash };
            log.next_block()?;
            return Ok(log);
        };

        let mut data = vec![0; BLOCK];
        flash.read(block * BLOCK, &mut data)?;
        let end = data.iter().rposition(|&byte| byte != 0xff).unwrap() + 1;
        // One that was cut off ends where the flash is blank, and a block may have none yet
        let start = data[HEAD..end.max(HEAD)].split(|byte| [b'\n', 0xff].contains(byte)).rev()
            .find_map(|line| str::from_utf8(line).ok()?.split_once(' ')?.0.parse().ok()).unwrap_or(start);

        Ok(Self { start: start + 1, block, end: end.next_multiple_of(PAGE), number, flash })
    }

    pub fn add(&mut self, lines: &str) -> io::Result<()> {
        for line in lines.split_inclusive('\n') {
            if self.end + line.len() > BLOCK {
                self.next_block()?;
            }

            self.flash.write(self.block * BLOCK + self.end, line.as_bytes())?;
            self.end += line.len();
        }

        Ok(())
    }

    /// Emptying a block holds up all that's read from the flash, so it's done here, when nobody waits for that. Only a
    /// start that writes a lot does it once more, in the middle of CarPlay
    pub fn make_room(&mut self) -> io::Result<()> {
        if BLOCK - self.end < ROOM {
            self.next_block()?;
        }

        Ok(())
    }

    fn next_block(&mut self) -> io::Result<()> {
        self.block = (self.block + 1) % BLOCKS;
        self.number += 1;
        self.end = HEAD;
        self.flash.erase(self.block)?;

        let mut head = [self.number.to_le_bytes(), self.start.to_le_bytes()].concat();
        head.extend(flash::checksum(&head).to_le_bytes());
        self.flash.write(self.block * BLOCK, &head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flash::tests::Pretend;

    fn text(flash: &Pretend) -> String {
        // As the PC reads it: the blocks by their numbers
        let mut blocks: Vec<_> = flash.data.chunks(BLOCK).filter(|block| block[..4] != [0xff; 4]).collect();
        blocks.sort_by_key(|block| u32::from_le_bytes(*block.first_chunk().unwrap()));

        blocks.iter().map(|block| {
            String::from_utf8(block[HEAD..].iter().copied().filter(|&byte| byte != 0xff).collect()).unwrap()
        }).collect()
    }

    #[test]
    fn a_cut_line_does_not_spoil_the_next_start() {
        let mut log = Log::open(Pretend::new(BLOCKS)).unwrap();
        log.add("1 300 the first line\n").unwrap();
        log.flash.left = 10;
        assert!(log.add("1 400 the second line\n").is_err());

        let mut log = Log::open(Pretend { left: usize::MAX, ..log.flash }).unwrap();
        assert_eq!(log.start, 2);
        log.add("2 300 the first line\n").unwrap();

        assert_eq!(text(&log.flash), "1 300 the first line\n1 400 the 2 300 the first line\n");
        assert_eq!(Log::open(log.flash).unwrap().start, 3);
    }

    #[test]
    fn a_half_erased_block_is_not_the_newest() {
        let mut log = Log::open(Pretend::new(BLOCKS)).unwrap();
        log.add("1 300 the first line\n").unwrap();
        log.flash.data[3 * BLOCK..][..HEAD].fill(0xfe);

        assert_eq!(Log::open(log.flash).unwrap().start, 2);
    }

    #[test]
    fn makes_room_ahead_of_time() {
        let mut log = Log::open(Pretend::new(BLOCKS)).unwrap();
        log.make_room().unwrap();
        assert_eq!(log.number, 1);

        log.add(&"1 300 a line\n".repeat((BLOCK - ROOM) / 13)).unwrap();
        log.make_room().unwrap();
        assert_eq!(log.number, 2);
        log.add("1 400 the last line\n").unwrap();

        assert!(text(&log.flash).ends_with("1 300 a line\n1 400 the last line\n"));
        assert_eq!(Log::open(log.flash).unwrap().start, 2);
    }

    #[test]
    fn the_last_hundred_starts_are_there() {
        let line = "the car's network is there, and so is much else";
        let mut flash = Pretend::new(BLOCKS);
        for start in 1..=400 {
            let mut log = Log::open(flash).unwrap();
            assert_eq!(log.start, start);
            for time in 0..60 {
                log.add(&format!("{start} {time} {line}\n")).unwrap();
            }
            flash = log.flash;
        }

        let text = text(&flash);
        for start in 300..=400 {
            assert_eq!(text.matches(&format!("\n{start} ")).count(), 60, "{start}");
        }
    }
}
