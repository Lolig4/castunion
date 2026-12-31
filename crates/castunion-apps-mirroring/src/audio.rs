//! Describes mirrored audio to the player.
//!
//! Android phones send AAC with an ADTS header on every frame, while decoders want the
//! bare frames and the stream's `AudioSpecificConfig` up front.

use std::time::Duration;

use bytes::Bytes;
use castunion_live::AudioFormat;

use crate::offer::{Codec, StreamConfig};

const ADTS_HEADER_LEN: usize = 7;
const ADTS_CRC_LEN: usize = 2;
/// Samples per AAC frame.
const AAC_FRAME_SAMPLES: u32 = 1024;
const AAC_LC: u8 = 2;
const SAMPLE_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

/// The format announced in the offer.
pub fn offered_format(config: &StreamConfig) -> AudioFormat {
    let sample_rate = config.rtp_timebase.get();
    if config.codec == Codec::Aac {
        let object_type = config.aac_object_type.unwrap_or(AAC_LC);
        return aac_format(object_type, sample_rate, config.channels);
    }
    AudioFormat {
        codec: config.codec.name(),
        sample_rate,
        channels: config.channels,
        config: None,
    }
}

fn aac_format(object_type: u8, sample_rate: u32, channels: u8) -> AudioFormat {
    let specific_config = SAMPLE_RATES
        .iter()
        .position(|rate| *rate == sample_rate)
        .map(|index| {
            let bits =
                u16::from(object_type) << 11 | (index as u16) << 7 | u16::from(channels) << 3;
            bits.to_be_bytes().to_vec()
        });
    AudioFormat {
        codec: Codec::Aac.name(),
        sample_rate,
        channels,
        config: specific_config,
    }
}

/// How long an AAC frame plays.
pub fn aac_frame_duration(format: &AudioFormat) -> Duration {
    Duration::from_secs(1) * AAC_FRAME_SAMPLES / format.sample_rate
}

/// Split an ADTS payload into bare AAC frames and the format its headers name.
///
/// `None` if the payload is not ADTS from beginning to end, so already bare.
pub fn split_adts(payload: &Bytes) -> Option<(AudioFormat, Vec<Bytes>)> {
    let mut format = None;
    let mut frames = Vec::new();
    let mut rest = payload.clone();
    while !rest.is_empty() {
        let header = rest.get(..ADTS_HEADER_LEN)?;
        // Twelve sync bits, and a layer of zero.
        if header[0] != 0xff || header[1] & 0xf6 != 0xf0 {
            return None;
        }
        let has_crc = header[1] & 1 == 0;
        let start = ADTS_HEADER_LEN + if has_crc { ADTS_CRC_LEN } else { 0 };
        let length = usize::from(header[3] & 3) << 11
            | usize::from(header[4]) << 3
            | usize::from(header[5] >> 5);
        if length < start || length > rest.len() {
            return None;
        }
        format = Some(aac_format(
            (header[2] >> 6) + 1,
            *SAMPLE_RATES.get(usize::from(header[2] >> 2 & 0xf))?,
            (header[2] & 1) << 2 | header[3] >> 6,
        ));
        frames.push(rest.split_to(length).slice(start..));
    }
    Some((format?, frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ADTS frame of AAC-LC, 44.1 kHz stereo.
    fn adts(payload: &[u8]) -> Vec<u8> {
        let length = (ADTS_HEADER_LEN + payload.len()) as u8;
        let mut frame = vec![
            0xff,
            0xf1,
            0x50,
            0x80,
            length >> 3,
            length << 5 | 0x1f,
            0xfc,
        ];
        frame.extend_from_slice(payload);
        frame
    }

    #[test]
    fn adts_headers_become_the_decoder_config() {
        let payload = Bytes::from([adts(b"one"), adts(b"second")].concat());
        let (format, frames) = split_adts(&payload).expect("adts");
        assert_eq!(frames, [&b"one"[..], b"second"]);
        assert_eq!((format.sample_rate, format.channels), (44_100, 2));
        assert_eq!(format.config, Some(vec![0x12, 0x10]));
    }

    #[test]
    fn bare_or_cut_off_frames_are_not_adts() {
        assert!(split_adts(&Bytes::from_static(&[0x21, 0x10, 5, 0, 0xa0, 0, 0, 0])).is_none());
        let mut cut = adts(b"frame");
        cut.pop();
        assert!(split_adts(&Bytes::from(cut)).is_none());
        assert!(split_adts(&Bytes::new()).is_none());
    }
}
