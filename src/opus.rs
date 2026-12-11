//! Opus, which Symphonia can unpack but not decode.

use crate::resample::Frame;
use symphonia::core::packet::Packet;
use unsafe_libopus::{opus_multistream_decode_float, opus_multistream_decoder_create, opus_multistream_decoder_destroy, OpusMSDecoder};

/// Everything Opus decodes to.
pub const RATE: u32 = 48_000;
/// A decoder dropped into the middle of a song needs this long to settle.
pub const RUN_UP: f64 = 0.2;
/// The longest packet there is: 120 ms.
const LONGEST: usize = 5760;

pub struct Opus {
    /// Made in `new`, freed in `drop`, and never handed out.
    decoder: *mut OpusMSDecoder,
    channels: usize,
    gain: f32,
    /// How long the silence is that the encoder put before the song. Its timestamps count that too.
    pub lead: f64,
    samples: Vec<f32>,
}

// SAFETY: the decoder is plain memory with nothing tied to a thread, and only `&mut self` reaches it.
unsafe impl Send for Opus {}

impl Drop for Opus {
    fn drop(&mut self) {
        // SAFETY: it came from opus_multistream_decoder_create, and this is the only place that frees it.
        unsafe { opus_multistream_decoder_destroy(self.decoder) }
    }
}

impl Opus {
    /// From the header at the start of the file: "OpusHead", then RFC 7845 section 5.1.
    pub fn new(head: &[u8]) -> Result<Self, String> {
        let short = "its Opus header is damaged";
        let &[version, channels, s0, s1, _, _, _, _, g0, g1, family, ref rest @ ..] = head.get(8..).ok_or(short)? else {
            return Err(short.into());
        };
        let channels = channels as usize;
        let (streams, coupled, map) = match (family, channels) {
            (0, 1) => (1, 0, &[0][..]),
            (0, 2) => (1, 1, &[0, 1][..]),
            (1, 1..=8) => match rest {
                [s, c, map @ ..] if map.len() >= channels => (*s as i32, *c as i32, &map[..channels]),
                _ => return Err(short.into()),
            },
            _ => return Err("its Opus channels are laid out in a way Homescar doesn't know".into()),
        };
        // Opus puts the centre second; everyone else puts left and right first, then the centre, the bass and the rest
        let order: &[usize] = match channels {
            3 => &[0, 2, 1],
            5 => &[0, 2, 1, 3, 4],
            6 => &[0, 2, 1, 5, 3, 4],
            7 => &[0, 2, 1, 6, 3, 4, 5],
            8 => &[0, 2, 1, 7, 3, 4, 5, 6],
            _ => &[0, 1, 2, 3][..channels],
        };
        let map: Vec<u8> = order.iter().map(|&i| map[i]).collect();
        let mut error = 0;
        // SAFETY: `map` holds one byte for each channel. The decoder checks the numbers itself.
        let decoder = unsafe { opus_multistream_decoder_create(RATE as i32, channels as i32, streams, coupled, map.as_ptr(), &mut error) };
        if decoder.is_null() {
            return Err(short.into());
        }
        // an MP4 stores the same header the other way round, and has its own way of marking the silence
        let (gain, lead) = match version {
            0 => (i16::from_be_bytes([g0, g1]), 0),
            _ => (i16::from_le_bytes([g0, g1]), u16::from_le_bytes([s0, s1])),
        };
        Ok(Self { decoder, channels, lead: lead as f64 / RATE as f64, gain: 10f32.powf(gain as f32 / 256.0 / 20.0), samples: vec![0.0; LONGEST * channels] })
    }

    /// The sound in one packet, or nothing if it's damaged.
    pub fn decode(&mut self, p: &Packet, out: &mut Vec<Frame>, fold: fn(&[f32]) -> Frame) {
        // SAFETY: `samples` has room for the LONGEST frames it's told about, in every channel.
        let n = unsafe {
            opus_multistream_decode_float(self.decoder, p.data.as_ptr(), p.data.len() as i32, self.samples.as_mut_ptr(), LONGEST as i32, 0)
        }
        .max(0) as usize;
        let to = n.saturating_sub(p.trim_end.get() as usize);
        let frames = self.samples[..n * self.channels].chunks_exact(self.channels).map(fold);
        out.extend(frames.take(to).map(|f| f.map(|v| v * self.gain)));
    }
}
