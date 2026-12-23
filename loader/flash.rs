//! Reads the flash through the V831's first SPI port (V833/V831 datasheet 1.0, chapters 3.3.5 and 11.3). Its pins are
//! as Ottocast's first startup stage left them, which has just read from it too.

use core::hint;

// In words of 32 bits
const PORT_CLOCK: usize = 0x940 / 4;
const PORT_GATE: usize = 0x96C / 4;

const CONTROL: usize = 0x04 / 4;
const TRANSFER: usize = 0x08 / 4;
const QUEUES: usize = 0x18 / 4;
const QUEUED: usize = 0x1C / 4;
const SPEED: usize = 0x24 / 4;
const BYTES: usize = 0x30 / 4;
const BYTES_SENT: usize = 0x34 / 4;
const BYTES_ON_ONE_LINE: usize = 0x38 / 4;
const SEND: usize = 0x200 / 4;
const RECEIVED: usize = 0x300 / 4;

const BUSY: u32 = 1 << 31;
const TWO_LINES: u32 = 1 << 28;

unsafe extern "C" {
    static mut CLOCKS: [u32; 0x400];
    static mut FLASH_PORT: [u32; 0x400];
}

fn get(word: usize) -> u32 {
    unsafe { (&raw const FLASH_PORT[word]).read_volatile() }
}

pub fn read(from: u32, words: u32) -> impl Iterator<Item = u32> {
    let [_, high, middle, low] = from.to_be_bytes();
    // The command that answers on two lines, where to read, and a byte of time for the flash to get ready
    let question = [0x3B, high, middle, low, 0];
    let size = question.len() as u32;

    unsafe {
        // Resets the port, so nothing is left in it of what came before. Then a fifteenth of 600 MHz, the most that its
        // way of taking in the bits allows
        (&raw mut CLOCKS[PORT_GATE]).write_volatile(1);
        (&raw mut CLOCKS[PORT_GATE]).write_volatile(1 << 16 | 1);
        (&raw mut CLOCKS[PORT_CLOCK]).write_volatile(1 << 31 | 1 << 24 | 14);
    }
    // On, as the one that asks, and it waits while the queue is full
    set(CONTROL, 1 << 7 | 1 << 1 | 1);
    set(SPEED, 0);
    set(QUEUES, 1 << 31 | 1 << 15);

    set(BYTES, size + 4 * words);
    set(BYTES_SENT, size);
    set(BYTES_ON_ONE_LINE, TWO_LINES | size);
    for byte in question {
        // A whole word would send four
        unsafe { (&raw mut FLASH_PORT[SEND]).cast::<u8>().write_volatile(byte) }
    }
    // What comes in while the question goes out is left out. The flash is chosen with a low line
    set(TRANSFER, BUSY | 1 << 8 | 1 << 2);

    (0..words).map(|_| {
        while get(QUEUED) & 0xFF < 4 {
            hint::spin_loop();
        }
        // Bytes can get lost when a whole word is read while more come in (Linux's commit 171f8a49f212)
        u32::from_le_bytes([(); 4].map(|_| unsafe { (&raw const FLASH_PORT[RECEIVED]).cast::<u8>().read_volatile() }))
    })
}

fn set(word: usize, value: u32) {
    unsafe { (&raw mut FLASH_PORT[word]).write_volatile(value) }
}
