//! A new version of our software: what its file says, whether it's one for this dongle, and how it gets into the spare
//! copy. tools/update.py makes the file, and says there what's in it.

use std::io;

use aws_lc_rs::digest::{self, SHA256, SHA256_OUTPUT_LEN};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};

use crate::copies::Copies;
use crate::flash::{BLOCK, Flash};

/// What the file has before its blocks
pub const HEAD: usize = 4096;
const MODEL: &[u8; 16] = b"Ottocast U2-Air\0";
const NUMBER: usize = 4;
const SIGNATURE: usize = 64;

#[derive(Debug, PartialEq)]
pub struct Update {
    pub version: u32,

    // Of its Linux, as the loader wants them
    checksum: u32,
    size: u32,

    // Of each block, first of its Linux and then of its files
    hashes: [Vec<[u8; SHA256_OUTPUT_LEN]>; 2],
}

impl Update {
    /// By the file's head, if it's signed by whoever has the other half of `key`, for this model, and above the version
    /// `highest`
    pub fn new(head: &[u8; HEAD], key: &[u8], highest: u32) -> Result<Self, &'static str> {
        let (said, signature) = head.split_last_chunk::<SIGNATURE>().unwrap();
        if UnparsedPublicKey::new(&ED25519, key).verify(said, signature).is_err() {
            return Err("the update isn't signed with our key");
        }

        let (model, said) = said.split_at(MODEL.len());
        if model != MODEL {
            return Err("the update is for another model");
        }
        let (numbers, hashes) = said.split_at(4 * NUMBER);
        let [version, size, checksum, files] = [0, 1, 2, 3].map(|place| {
            u32::from_le_bytes(*numbers[place * NUMBER..].first_chunk().unwrap())
        });
        if version <= highest {
            return Err("there's no newer version");
        }

        let (linux, rest) = hashes.as_chunks().0.split_at((size as usize).div_ceil(BLOCK));

        Ok(Self { version, checksum, size, hashes: [linux.to_vec(), rest[..files as usize].to_vec()] })
    }

    /// Puts it into the spare copy, which goes first from then on. `open` gives a part of the flash by its name, and
    /// `fetch` a block of the file by its place there. What an earlier try got done stays, so after a cut this goes on
    /// where it was
    pub fn install<F: Flash>(
        &self, start: u32, open: impl Fn(&str) -> F,
        mut fetch: impl FnMut(usize) -> io::Result<Vec<u8>>) -> io::Result<()> {
        // Closed again each time, since `init` changes the record too
        let mut copies = Copies::open(open("records"), start)?;
        copies.replace(0, 0, 0)?;
        let parts = copies.spare_parts();
        drop(copies);

        let mut place = HEAD;
        for (part, hashes) in parts.into_iter().zip(&self.hashes) {
            let mut flash = open(part);
            for (block, hash) in hashes.iter().enumerate() {
                if !holds(&flash, block, hash)? {
                    let data = fetch(place)?;
                    if hashed(&data) != *hash {
                        return Err(io::Error::other("a block of the update is damaged"));
                    }
                    flash.erase(block)?;
                    flash.write(block * BLOCK, &data)?;
                    if !holds(&flash, block, hash)? {
                        return Err(io::Error::other("the flash didn't take a block"));
                    }
                }
                place += BLOCK;
            }
        }

        Copies::open(open("records"), start)?.replace(self.checksum, self.size, self.version)
    }
}

fn hashed(data: &[u8]) -> [u8; SHA256_OUTPUT_LEN] {
    digest::digest(&SHA256, data).as_ref().try_into().unwrap()
}

fn holds(flash: &impl Flash, block: usize, hash: &[u8; SHA256_OUTPUT_LEN]) -> io::Result<bool> {
    let mut data = vec![0; BLOCK];
    flash.read(block * BLOCK, &mut data)?;

    Ok(hashed(&data) == *hash)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    use super::*;
    use crate::flash;
    use crate::flash::tests::Pretend;

    // Where docs/design.md has the Linux of each copy. A runs in these tests
    const A: u32 = 0xb_0000;
    const B: u32 = 0x2d_0000;

    // One flash with all that an update needs, two blocks each, and with one loss of power for all of them
    const PARTS: [&str; 5] = ["records", "linux-a", "linux-b", "files-a", "files-b"];
    const SIZE: usize = 2 * BLOCK;

    struct Part<'a> {
        number: usize,
        whole: &'a RefCell<Pretend>,
    }

    impl Flash for Part<'_> {
        fn erase(&mut self, block: usize) -> io::Result<()> {
            self.whole.borrow_mut().erase(2 * self.number + block)
        }

        fn read(&self, place: usize, data: &mut [u8]) -> io::Result<()> {
            self.whole.borrow().read(self.number * SIZE + place, data)
        }

        fn write(&mut self, place: usize, data: &[u8]) -> io::Result<()> {
            self.whole.borrow_mut().write(self.number * SIZE + place, data)
        }
    }

    // A version's Linux and files. The first block of its Linux is the same in each
    fn software(version: u8) -> [Vec<u8>; 2] {
        [[vec![7; BLOCK], vec![version; 100]].concat(), vec![version; SIZE]]
    }

    // The flash with version 1 as both copies, and a first record as the install writes it
    fn installed() -> RefCell<Pretend> {
        let mut flash = Pretend::new(2 * PARTS.len());
        let [linux, files] = software(1);
        let [size, checksum] = [linux.len() as u32, flash::checksum(&linux)];

        let record = [1, A, size, checksum, B, size, checksum, 1, 0, 0, 1, 0, 0, 1, 0];
        let mut record: Vec<_> = record.iter().flat_map(|number: &u32| number.to_le_bytes()).collect();
        record.extend(flash::checksum(&record).to_le_bytes());
        for (number, data) in [record, linux.clone(), linux, files.clone(), files].into_iter().enumerate() {
            flash.write(number * SIZE, &data).unwrap();
        }

        flash.into()
    }

    // What the loader finds in the newest record: where the Linux of the first copy lies, its size and its checksum
    fn first(flash: &RefCell<Pretend>) -> [u32; 3] {
        flash.borrow().data[..SIZE].as_chunks::<64>().0.iter()
            .filter(|record| flash::checksum(&record[..60]).to_le_bytes() == record[60..])
            .map(|record| [0, 4, 8, 12].map(|place| u32::from_le_bytes(*record[place..].first_chunk().unwrap())))
            .max().unwrap()[1..].try_into().unwrap()
    }

    fn in_flash(flash: &RefCell<Pretend>, name: &str) -> Vec<u8> {
        let number = PARTS.iter().position(|part| *part == name).unwrap();
        flash.borrow().data[number * SIZE..][..SIZE].to_vec()
    }

    fn key(number: u8) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[number; 32]).unwrap()
    }

    fn file(model: &[u8; 16], version: u8, key: &Ed25519KeyPair) -> Vec<u8> {
        let software = software(version);
        let blocks = software.each_ref().map(|part| {
            let mut blocks = part.clone();
            blocks.resize(part.len().next_multiple_of(BLOCK), 0xff);
            blocks
        }).concat();

        let mut file = model.to_vec();
        for number in [version.into(), software[0].len() as u32, flash::checksum(&software[0]), 2] {
            file.extend(number.to_le_bytes());
        }
        blocks.chunks(BLOCK).for_each(|block| file.extend(hashed(block)));
        file.resize(HEAD - SIGNATURE, 0);
        file.extend(key.sign(&file).as_ref());
        file.extend(blocks);

        file
    }

    fn update(file: &[u8], highest: u32) -> Result<Update, &'static str> {
        Update::new(file.first_chunk().unwrap(), key(1).public_key().as_ref(), highest)
    }

    // Gives how many blocks it had to fetch too
    fn install(flash: &RefCell<Pretend>, file: &[u8]) -> (io::Result<()>, usize) {
        let mut fetched = 0;
        let open = |name: &str| Part { number: PARTS.iter().position(|part| *part == name).unwrap(), whole: flash };
        let result = update(file, 1).unwrap().install(A | 3, open, |place| {
            fetched += 1;
            Ok(file[place..place + BLOCK].to_vec())
        });

        (result, fetched)
    }

    #[test]
    fn a_cut_anywhere_leaves_a_copy_that_starts() {
        let file = file(MODEL, 2, &key(1));
        let [linux, files] = software(2);
        let new = [B, linux.len() as u32, flash::checksum(&linux)];
        let before = installed();
        let old = first(&before);

        // One record, then an erase and a write for each block but the first, and the other record
        let all = 64 + 3 * 2 * BLOCK + 64;
        for left in (0..all).step_by(4099).chain((0..=6).flat_map(|step| {
            [0, 63, 64, 65].map(|more| step * BLOCK + more)
        })).chain([all - 1, all]) {
            let flash = RefCell::new(Pretend { left, ..before.borrow().clone() });
            let (result, fetched) = install(&flash, &file);
            assert_eq!(result.is_ok(), left >= all, "{left}");

            for part in ["linux-a", "files-a"] {
                assert_eq!(in_flash(&flash, part), in_flash(&before, part), "{left}");
            }
            if left < all {
                assert_eq!(first(&flash), old, "{left}");
            }

            // Only the block that was cut comes a second time
            flash.borrow_mut().left = usize::MAX;
            let (result, again) = install(&flash, &file);
            result.unwrap();
            assert!((3..=4).contains(&(fetched + again)), "{fetched} and {again} blocks for {left}");
            assert_eq!(first(&flash), new, "{left}");
            assert_eq!(in_flash(&flash, "linux-b")[..linux.len()], linux, "{left}");
            assert_eq!(in_flash(&flash, "files-b"), files, "{left}");
        }
    }

    #[test]
    fn a_block_that_takes_nothing_ends_it() {
        let flash = installed();
        let old = first(&flash);
        flash.borrow_mut().dead = 4 * BLOCK + 9..4 * BLOCK + 10;

        let (result, _) = install(&flash, &file(MODEL, 2, &key(1)));
        assert_eq!(result.unwrap_err().to_string(), "the flash didn't take a block");

        assert_eq!(first(&flash), old);
    }

    #[test]
    fn a_damaged_block_never_gets_in() {
        let flash = installed();
        let old = first(&flash);
        let mut file = file(MODEL, 2, &key(1));
        *file.last_mut().unwrap() ^= 1;

        let (result, _) = install(&flash, &file);
        assert_eq!(result.unwrap_err().to_string(), "a block of the update is damaged");

        assert_eq!(first(&flash), old);
        assert_eq!(in_flash(&flash, "files-b")[BLOCK..], software(1)[1][BLOCK..]);
    }

    #[test]
    fn only_ours_and_only_newer_ones() {
        let good = file(MODEL, 2, &key(1));
        assert_eq!(update(&good, 1).unwrap().version, 2);

        for highest in [2, 3] {
            assert_eq!(update(&good, highest), Err("there's no newer version"));
        }
        assert_eq!(update(&file(b"Ottocast U2-X\0\0\0", 2, &key(1)), 1), Err("the update is for another model"));
        assert_eq!(update(&file(MODEL, 2, &key(2)), 1), Err("the update isn't signed with our key"));
        for place in 0..HEAD {
            let mut changed = good.clone();
            changed[place] ^= 1;
            assert_eq!(update(&changed, 1), Err("the update isn't signed with our key"), "{place}");
        }
    }
}
