//! Stands in for the flash, with memory that a test filled in before the start

// Where the flash's first byte would be. U-Boot leaves this memory alone, and the part that the tests fill in ends
// before the place where the loader puts Linux
const FLASH: *const u32 = 0x4020_0000 as *const u32;

pub fn read(from: u32, words: u32) -> impl Iterator<Item = u32> {
    (from / 4..from / 4 + words).map(|place| unsafe { FLASH.add(place as usize).read_volatile() })
}
