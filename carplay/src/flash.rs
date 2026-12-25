//! Parts of the flash, as Linux hands them out by name. An erase sets all bits of a block, and a write only clears
//! some.

use std::ffi::{c_int, c_uint};
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;

pub const BLOCK: usize = 0x1_0000;

// MEMERASE (include/uapi/mtd/mtd-abi.h)
const ERASE: c_int = 0x4008_4d02;

pub trait Flash {
    fn erase(&mut self, block: usize) -> io::Result<()>;
    fn read(&self, place: usize, data: &mut [u8]) -> io::Result<()>;
    fn write(&mut self, place: usize, data: &[u8]) -> io::Result<()>;
}

pub struct Part(File);

unsafe extern "C" {
    fn ioctl(file: c_int, what: c_int, ...) -> c_int;
}

impl Part {
    /// Waits until no other program has it open
    pub fn open(name: &str) -> Self {
        let file = File::options().read(true).write(true).open(format!("/dev/mtd{}", number(name))).unwrap();
        file.lock().unwrap();

        Self(file)
    }
}

impl Flash for Part {
    fn erase(&mut self, block: usize) -> io::Result<()> {
        let range = [(block * BLOCK) as c_uint, BLOCK as c_uint];
        // Linux only reads where it starts and how long it is
        if unsafe { ioctl(self.0.as_raw_fd(), ERASE, &range) } < 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(())
    }

    fn read(&self, place: usize, data: &mut [u8]) -> io::Result<()> {
        self.0.read_exact_at(data, place as u64)
    }

    fn write(&mut self, place: usize, data: &[u8]) -> io::Result<()> {
        self.0.write_all_at(data, place as u64)
    }
}

/// CRC-32, as the loader and Python's zlib have it
pub fn checksum(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| (sum >> 1) ^ ((sum & 1) * 0xEDB8_8320))
    })
}

/// The number that Linux gave the part with this name
pub fn number(name: &str) -> String {
    let parts = fs::read_to_string("/proc/mtd").unwrap();
    // Such as `mtd8: 00190000 00010000 "storage"`
    let line = parts.lines().find(|line| line.ends_with(&format!("\"{name}\"")))
        .unwrap_or_else(|| panic!("the flash has no part named {name}"));

    line.strip_prefix("mtd").unwrap().split(':').next().unwrap().to_string()
}

/// Writes, and says whether it's there now
pub fn write_and_compare(flash: &mut impl Flash, place: usize, data: &[u8]) -> io::Result<bool> {
    flash.write(place, data)?;
    let mut there = vec![0; data.len()];
    flash.read(place, &mut there)?;

    Ok(there == data)
}

#[cfg(test)]
pub mod tests {
    use std::ops::Range;

    use super::*;

    /// Goes by what a real one does, and loses its power after `left` bytes that it has written or erased. What's
    /// `dead` stays at 0
    #[derive(Clone)]
    pub struct Pretend {
        pub left: usize,

        pub data: Vec<u8>,
        pub dead: Range<usize>,
    }

    impl Pretend {
        pub fn new(blocks: usize) -> Self {
            Self { data: vec![0xff; blocks * BLOCK], dead: 0..0, left: usize::MAX }
        }

        fn change(&mut self, place: usize, data: impl ExactSizeIterator<Item = u8>) -> io::Result<()> {
            let size = data.len();
            for (byte, new) in self.data[place..place + size].iter_mut().zip(data).take(self.left) {
                *byte = new;
            }
            self.data[self.dead.clone()].fill(0);
            if self.left < size {
                self.left = 0;
                return Err(io::Error::other("no power"));
            }
            if self.left != usize::MAX {
                self.left -= size;
            }

            Ok(())
        }
    }

    impl Flash for Pretend {
        fn erase(&mut self, block: usize) -> io::Result<()> {
            self.change(block * BLOCK, std::iter::repeat_n(0xff, BLOCK))
        }

        fn read(&self, place: usize, data: &mut [u8]) -> io::Result<()> {
            data.copy_from_slice(&self.data[place..place + data.len()]);
            Ok(())
        }

        fn write(&mut self, place: usize, data: &[u8]) -> io::Result<()> {
            let cleared: Vec<_> = self.data[place..].iter().zip(data).map(|(old, new)| old & new).collect();
            assert_eq!(cleared.len(), data.len(), "past the end");
            self.change(place, cleared.into_iter())
        }
    }
}
