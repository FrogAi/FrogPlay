//! Opus, which is in C. It unpacks to any rate of its own and to one channel or two, whatever its packets were made
//! from.

use std::ffi::c_int;
use std::ptr::{self, NonNull};

use opusic_sys::{
    OPUS_APPLICATION_RESTRICTED_LOWDELAY, OPUS_OK, OPUS_SET_BITRATE_REQUEST, OPUS_SET_COMPLEXITY_REQUEST, OpusDecoder,
    OpusEncoder, opus_decode, opus_decoder_create, opus_decoder_destroy, opus_encode, opus_encoder_create,
    opus_encoder_ctl, opus_encoder_destroy};

// In milliseconds: the longest packet there is (RFC 6716, 2.1.4), and the iPhone's
const LONGEST: usize = 120;
const USUAL: usize = 20;
// The most bytes in a packet with one part, which those of the usual length are (RFC 6716, 3.1 and 3.2.1)
const MOST: usize = 1 + 1275;

// What a voice is packed with: so many bits a second (chosen), and the least of Opus's efforts, which go up to 10.
// More of it made a voice no better
const BITS: c_int = 64_000;
const EFFORT: c_int = 0;

/// For a voice in one channel. It only uses Opus's part for music. With so many bits, that keeps more of a voice than
/// Opus's own choices do, measured at 16 and 24 kHz, and takes less of the processor (docs/design.md)
pub struct Packer {
    encoder: NonNull<OpusEncoder>,
}

pub struct Unpacker {
    channels: usize,
    rate: usize,

    decoder: NonNull<OpusDecoder>,
}

impl Packer {
    /// `rate` is how many samples there are in a second: 8, 12, 16, 24 or 48 thousand
    pub fn new(rate: usize) -> Self {
        let mut error = OPUS_OK;
        let encoder = unsafe { opus_encoder_create(rate as i32, 1, OPUS_APPLICATION_RESTRICTED_LOWDELAY, &mut error) };
        let encoder = NonNull::new(encoder).expect("Opus has no such rate");
        for (what, value) in [(OPUS_SET_BITRATE_REQUEST, BITS), (OPUS_SET_COMPLEXITY_REQUEST, EFFORT)] {
            // Each of them takes one number
            assert_eq!(unsafe { opus_encoder_ctl(encoder.as_ptr(), what, value) }, OPUS_OK);
        }

        Self { encoder }
    }

    /// `samples` are [`usual`]
    pub fn pack(&mut self, samples: &[i16]) -> Vec<u8> {
        let mut packet = vec![0; MOST];
        let size = unsafe {
            opus_encode(
                self.encoder.as_ptr(), samples.as_ptr(), samples.len() as c_int, packet.as_mut_ptr(), MOST as i32)
        };
        packet.truncate(size.try_into().expect("Opus packs no such length"));

        packet
    }
}

impl Unpacker {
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

impl Drop for Packer {
    fn drop(&mut self) {
        unsafe { opus_encoder_destroy(self.encoder.as_ptr()) };
    }
}

impl Drop for Unpacker {
    fn drop(&mut self) {
        unsafe { opus_decoder_destroy(self.decoder.as_ptr()) };
    }
}

/// How many samples of a channel are in a packet, with `rate` of them in a second
pub fn usual(rate: usize) -> usize {
    rate * USUAL / 1000
}
