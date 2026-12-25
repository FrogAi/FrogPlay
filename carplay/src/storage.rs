//! What outlives a loss of power, by name: the settings and the pairing. Each change is a new record behind the last
//! one, and the newest whole one with a name counts. Two blocks take turns: when one is full, the other gets all that
//! counts, and the first stays as it is until then.

use std::collections::BTreeMap;
use std::io;

use crate::flash::{self, BLOCK, Flash};

const NAME: usize = 8;
// The name, a number that goes up with each record, and how many bytes follow. All numbers have their lowest byte first
const HEAD: usize = NAME + 8;
const CHECKSUM: usize = 4;

type Records = BTreeMap<String, (u32, Vec<u8>)>;

pub struct Storage<F> {
    block: usize,
    // Where the next record goes in that block
    end: usize,
    number: u32,

    flash: F,
    kept: Records,
}

impl<F: Flash> Storage<F> {
    pub fn open(flash: F) -> io::Result<Self> {
        let blocks = [read_block(&flash, 0)?, read_block(&flash, 1)?];

        let mut kept = Records::new();
        for (name, record) in blocks.iter().flat_map(|(records, _)| records) {
            if kept.get(name).is_none_or(|(number, _)| record.0 > *number) {
                kept.insert(name.clone(), record.clone());
            }
        }
        let number = kept.values().map(|(number, _)| *number).max().unwrap_or(0);

        // The other one may be the start of a copy that was cut off, or what was there before the last copy
        let whole = |records: &Records| {
            kept.iter().all(|(name, (_, data))| records.get(name).is_some_and(|(_, there)| there == data))
        };
        let block = usize::from(!whole(&blocks[0].0));

        Ok(Self { block, end: blocks[block].1, number, flash, kept })
    }

    /// Makes what isn't there yet
    pub fn fill(&mut self, name: &str, make: impl FnOnce() -> Vec<u8>) {
        if self.get(name).is_none() {
            self.set(name, &make());
        }
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.kept.get(name).map(|(_, data)| data.as_slice()).filter(|data| !data.is_empty())
    }

    /// Without any `data`, nothing has the name anymore. The program goes on with the new data also when it couldn't be
    /// written
    pub fn set(&mut self, name: &str, data: &[u8]) {
        if self.get(name).unwrap_or_default() == data {
            return;
        }

        self.kept.insert(name.into(), (0, data.into()));
        if let Err(error) = self.write(name) {
            println!("the storage didn't take {name}: {error}");
        }
    }

    fn add(&mut self, name: &str) -> io::Result<()> {
        self.number += 1;
        let (number, data) = self.kept.get_mut(name).unwrap();
        *number = self.number;

        let mut record = name.as_bytes().to_vec();
        record.resize(NAME, 0);
        record.extend(number.to_le_bytes());
        record.extend((data.len() as u32).to_le_bytes());
        record.extend(&*data);
        record.extend(flash::checksum(&record).to_le_bytes());

        let place = self.block * BLOCK + self.end;
        self.end += record.len();
        if self.end > BLOCK || !flash::write_and_compare(&mut self.flash, place, &record)? {
            return Err(io::Error::other("no room, or a place that takes nothing"));
        }

        Ok(())
    }

    fn move_over(&mut self, name: &str) -> io::Result<()> {
        self.block = 1 - self.block;
        self.end = 0;
        self.flash.erase(self.block)?;
        // The new one goes last, so until it's there, this block has nothing that the other one hasn't
        let mut names: Vec<_> = self.kept.keys().filter(|other| *other != name).cloned().collect();
        names.push(name.into());

        names.iter().try_for_each(|name| self.add(name))
    }

    fn write(&mut self, name: &str) -> io::Result<()> {
        if self.add(name).is_ok() {
            return Ok(());
        }

        let moved = self.move_over(name);
        if moved.is_err() {
            // The first one still has all that counted, so it's never the one that's erased next
            self.block = 1 - self.block;
            self.end = BLOCK;
        }

        moved
    }
}

/// The newest record with each name in this block, and where the next one goes. That's the block's end when a record
/// was cut off, since nobody knows how far it got
fn read_block(flash: &impl Flash, block: usize) -> io::Result<(Records, usize)> {
    let mut data = vec![0; BLOCK];
    flash.read(block * BLOCK, &mut data)?;

    let mut records = Records::new();
    let mut end = 0;
    while let Some(head) = data[end..].first_chunk::<HEAD>() {
        if *head == [0xff; HEAD] {
            return Ok((records, end));
        }

        let [number, size] = [&head[NAME..NAME + 4], &head[NAME + 4..]]
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()));
        let Some((record, rest)) = data[end..].split_at_checked((size as usize).saturating_add(HEAD)) else {
            break;
        };
        if rest.first_chunk() != Some(&flash::checksum(record).to_le_bytes()) {
            break;
        }

        let name = String::from_utf8_lossy(&head[..NAME]).trim_end_matches('\0').to_string();
        records.insert(name, (number, record[HEAD..].to_vec()));
        end += record.len() + CHECKSUM;
    }

    Ok((records, BLOCK))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flash::tests::Pretend;

    fn opened(flash: &Pretend) -> Storage<Pretend> {
        Storage::open(flash.clone()).unwrap()
    }

    #[test]
    fn a_cut_at_any_byte_leaves_the_old_or_the_new() {
        let mut storage = opened(&Pretend::new(2));
        storage.set("country", b"US");
        storage.set("iphone", b"the old key");
        // Close enough to the end that the next one goes to the other block
        for count in 0u32.. {
            if storage.end + 90 > BLOCK {
                break;
            }
            storage.set("count", &count.to_le_bytes());
        }
        let count = storage.get("count").unwrap().to_vec();
        assert_eq!(storage.block, 0);

        // The erase of the other block, and all bytes of the records behind it
        for left in (0..BLOCK).step_by(4099).chain(BLOCK - 2..BLOCK + 300) {
            let mut cut = opened(&Pretend { left, ..storage.flash.clone() });
            cut.set("iphone", &[8; 90]);
            let mut after = opened(&Pretend { left: usize::MAX, ..cut.flash.clone() });

            assert_eq!(after.get("country"), Some(b"US".as_slice()), "{left}");
            assert_eq!(after.get("count"), Some(count.as_slice()), "{left}");
            assert!([b"the old key".as_slice(), &[8; 90]].contains(&after.get("iphone").unwrap()), "{left}");

            after.set("serial", b"1234");
            let again = opened(&after.flash);
            assert_eq!(again.get("serial"), Some(b"1234".as_slice()), "{left}");
            assert_eq!(again.get("iphone"), after.get("iphone"), "{left}");

            // And once more, right behind the next erase
            let mut twice = opened(&Pretend { left: BLOCK, ..cut.flash });
            twice.end = BLOCK;
            twice.set("serial", b"1234");
            let last = opened(&Pretend { left: usize::MAX, ..twice.flash });
            assert_eq!(last.get("country"), Some(b"US".as_slice()), "{left}");
        }
    }

    #[test]
    fn a_damaged_block_never_costs_the_good_one() {
        let mut storage = opened(&Pretend::new(2));
        storage.set("country", b"US");
        storage.end = BLOCK;
        storage.flash.dead = BLOCK + 20..BLOCK + 21;
        let good = storage.flash.data[..BLOCK].to_vec();

        for name in ["iphone", "serial"] {
            storage.set(name, b"new");
            assert_eq!(storage.flash.data[..BLOCK], good);
        }
        assert_eq!(opened(&storage.flash).get("country"), Some(b"US".as_slice()));

        // Once it works again, all that came since is there
        storage.flash.dead = 0..0;
        storage.set("id", b"1234");
        let storage = opened(&storage.flash);
        assert_eq!(storage.kept.keys().collect::<Vec<_>>(), ["country", "id", "iphone", "serial"]);
    }

    #[test]
    fn a_place_that_takes_nothing_ends_its_block() {
        let mut storage = opened(&Pretend::new(2));
        storage.flash.data[storage.end] = 0;
        storage.flash.dead = BLOCK + 20..BLOCK + 21;
        storage.set("iphone", b"a key");

        storage.flash.dead = 0..0;
        storage.set("country", b"US");

        let storage = opened(&storage.flash);
        assert_eq!(storage.kept.keys().collect::<Vec<_>>(), ["country", "iphone"]);
    }

    #[test]
    fn many_changes_go_around() {
        let mut storage = opened(&Pretend::new(2));
        storage.set("country", b"US");
        for round in 0..5000u32 {
            storage.set("count", &round.to_le_bytes());
            if round % 700 == 0 {
                storage = opened(&storage.flash);
            }
        }

        let storage = opened(&storage.flash);
        assert_eq!(storage.get("count"), Some(4999u32.to_le_bytes().as_slice()));
        assert_eq!(storage.get("country"), Some(b"US".as_slice()));
    }

    #[test]
    fn nothing_is_there_once_its_forgotten() {
        let mut storage = opened(&Pretend::new(2));
        storage.set("iphone", b"a key");
        storage.set("iphone", &[]);
        assert_eq!(storage.get("iphone"), None);

        assert_eq!(opened(&storage.flash).get("iphone"), None);
    }

    #[test]
    fn whatever_was_there_before_is_no_record() {
        let mut flash = Pretend::new(2);
        flash.data.fill(0x19);
        let mut storage = opened(&flash);
        assert!(storage.kept.is_empty());

        storage.set("country", b"US");
        assert_eq!(opened(&storage.flash).get("country"), Some(b"US".as_slice()));
    }
}
