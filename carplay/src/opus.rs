//! Opus's decoder, which is in C. It gives any rate and one channel or two, whatever its packets were made from.

use std::ffi::c_int;
use std::ptr::{self, NonNull};

use opusic_sys::{OPUS_OK, OpusDecoder, opus_decode, opus_decoder_create, opus_decoder_destroy};

// In milliseconds: the longest packet there is (RFC 6716, 2.1.4), and the iPhone's
const LONGEST: usize = 120;
const USUAL: usize = 20;

pub struct Opus {
    channels: usize,
    rate: usize,

    decoder: NonNull<OpusDecoder>,
}

impl Opus {
    /// `rate` is how many samples each channel has in a second: 8, 12, 16, 24 or 48 thousand
    pub fn new(channels: usize, rate: usize) -> Self {
        let mut error = OPUS_OK;
        let decoder = unsafe { opus_decoder_create(rate as i32, channels as c_int, &mut error) };

        Self { channels, rate, decoder: NonNull::new(decoder).expect("Opus has no such rate") }
    }

    /// The samples of the next packet, for one channel and the other, unless it's broken. For one that's missing Opus
    /// makes them up from those before
    pub fn unpack(&mut self, packet: Option<&[u8]>) -> Option<Vec<i16>> {
        let (length, start, time);
        if let Some(packet) = packet {
            length = packet.len();
            start = packet.as_ptr();
            time = LONGEST;
        } else {
            length = 0;
            start = ptr::null();
            time = USUAL;
        }

        let most = self.rate * time / 1000;
        let mut samples = vec![0; most * self.channels];
        let count = unsafe {
            opus_decode(self.decoder.as_ptr(), start, length as i32, samples.as_mut_ptr(), most as c_int, 0)
        };
        samples.truncate(usize::try_from(count).ok()? * self.channels);

        Some(samples)
    }
}

impl Drop for Opus {
    fn drop(&mut self) {
        unsafe { opus_decoder_destroy(self.decoder.as_ptr()) };
    }
}
