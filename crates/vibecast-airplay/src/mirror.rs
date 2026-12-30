//! The mirrored screen: encrypted H.264 pictures in a TCP stream, each behind a
//! 128-byte header.
//!
//! Derived from castaway's `proto-airplay`.

use aes::cipher::{KeyIvInit as _, StreamCipher as _};
use bytes::Bytes;

use crate::pairing::digest_prefix;
use crate::AirPlayError;

type Aes128Ctr = ctr::Ctr128BE<aes::Aes128>;

pub const HEADER_LEN: usize = 128;
const MAX_PAYLOAD: usize = 16 * 1024 * 1024;
const START_CODE: [u8; 4] = [0, 0, 0, 1];
const TYPE_VIDEO: u8 = 0;
const TYPE_CONFIG: u8 = 1;
const NAL_IDR: u8 = 5;

/// The keys of one video stream.
#[derive(Clone, PartialEq, Eq)]
pub struct VideoKeys {
    key: [u8; 16],
    iv: [u8; 16],
}

impl std::fmt::Debug for VideoKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VideoKeys")
    }
}

impl VideoKeys {
    pub fn derive(media_key: &[u8; 16], connection_id: u64) -> Self {
        let part =
            |label| digest_prefix(&[format!("{label}{connection_id}").as_bytes(), media_key]);
        Self {
            key: part("AirPlayStreamKey"),
            iv: part("AirPlayStreamIV"),
        }
    }

    pub fn cipher(&self) -> Aes128Ctr {
        Aes128Ctr::new(&self.key.into(), &self.iv.into())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Header {
    pub payload_len: usize,
    kind: u8,
    timestamp: u64,
}

impl Header {
    pub fn parse(bytes: &[u8; HEADER_LEN]) -> Result<Self, AirPlayError> {
        let payload_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        if payload_len > MAX_PAYLOAD {
            return Err(AirPlayError::Media("video packet too long"));
        }
        let mut timestamp = [0; 8];
        timestamp.copy_from_slice(&bytes[8..16]);
        Ok(Self {
            payload_len,
            kind: bytes[4],
            timestamp: u64::from_le_bytes(timestamp),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Picture {
    /// H.264 with start codes, including the parameter sets after they changed.
    pub data: Bytes,
    pub key_frame: bool,
    /// The sender's NTP time.
    pub timestamp: u64,
}

pub struct VideoStream {
    cipher: Aes128Ctr,
    parameter_sets: Vec<u8>,
}

impl VideoStream {
    pub fn new(keys: &VideoKeys) -> Self {
        Self {
            cipher: keys.cipher(),
            parameter_sets: Vec::new(),
        }
    }

    /// Process one packet; yields the picture if it holds one.
    pub fn packet(&mut self, header: Header, mut payload: Vec<u8>) -> Option<Picture> {
        match header.kind {
            TYPE_CONFIG => {
                match parameter_sets(&payload) {
                    Some(sets) => self.parameter_sets = sets,
                    None => tracing::warn!(len = payload.len(), "unusable video configuration"),
                }
                None
            }
            TYPE_VIDEO => {
                // One key stream runs through all pictures, so none may be left out.
                self.cipher.apply_keystream(&mut payload);
                let Some(key_frame) = add_start_codes(&mut payload) else {
                    tracing::warn!(len = payload.len(), "damaged video picture");
                    return None;
                };
                let mut data = std::mem::take(&mut self.parameter_sets);
                data.append(&mut payload);
                Some(Picture {
                    data: data.into(),
                    key_frame,
                    timestamp: header.timestamp,
                })
            }
            _ => None,
        }
    }
}

/// Replace the length before each NAL unit by a start code of the same size. Returns
/// whether the picture decodes on its own, or `None` if it is damaged.
fn add_start_codes(data: &mut [u8]) -> Option<bool> {
    let mut key_frame = false;
    let mut at = 0;
    while at < data.len() {
        let prefix: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
        let start = at + 4;
        let end = start.checked_add(u32::from_be_bytes(prefix) as usize)?;
        let nal = data.get(start..end)?.first()?;
        // The highest bit is always clear, so a wrong key shows here.
        if nal & 0x80 != 0 {
            return None;
        }
        key_frame |= nal & 0x1f == NAL_IDR;
        data[at..start].copy_from_slice(&START_CODE);
        at = end;
    }
    (at > 0).then_some(key_frame)
}

/// The SPS and PPS of an `AVCDecoderConfigurationRecord`, with start codes.
fn parameter_sets(record: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = record.get(5..)?;
    for count_mask in [0x1f, 0xff] {
        let (count, after) = rest.split_first()?;
        rest = after;
        for _ in 0..count & count_mask {
            let len = u16::from_be_bytes([*rest.first()?, *rest.get(1)?]);
            let (set, after) = rest.get(2..)?.split_at_checked(len.into())?;
            out.extend_from_slice(&START_CODE);
            out.extend_from_slice(set);
            rest = after;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// What a sender puts on the wire, for tests.
#[cfg(test)]
pub fn packet(kind: u8, timestamp: u64, payload: &[u8]) -> Vec<u8> {
    let mut header = [0; HEADER_LEN];
    header[..4].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    header[4] = kind;
    header[8..16].copy_from_slice(&timestamp.to_le_bytes());
    [&header[..], payload].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(stream: &mut VideoStream, packet: &[u8]) -> Option<Picture> {
        let header: &[u8; HEADER_LEN] = packet[..HEADER_LEN].try_into().expect("header");
        let header = Header::parse(header).expect("valid");
        assert_eq!(header.payload_len, packet.len() - HEADER_LEN);
        stream.packet(header, packet[HEADER_LEN..].to_vec())
    }

    #[test]
    fn pictures_are_decrypted_and_get_their_parameter_sets() {
        let keys = VideoKeys::derive(&[3; 16], 42);
        let mut sender = keys.cipher();
        let mut encrypt = |data: &[u8]| {
            let mut data = data.to_vec();
            sender.apply_keystream(&mut data);
            data
        };
        let mut stream = VideoStream::new(&keys);
        let config = [1, 100, 0, 31, 0xff, 0xe1, 0, 2, 0x67, 9, 1, 0, 1, 0x68];
        assert_eq!(feed(&mut stream, &packet(TYPE_CONFIG, 1, &config)), None);

        let first = encrypt(&[0, 0, 0, 1, 6, 0, 0, 0, 2, 0x65, 8]);
        let first = feed(&mut stream, &packet(TYPE_VIDEO, 7, &first)).expect("picture");
        assert!(first.key_frame);
        assert_eq!(first.timestamp, 7);
        assert_eq!(
            first.data[..],
            [0, 0, 0, 1, 0x67, 9, 0, 0, 0, 1, 0x68, 0, 0, 0, 1, 6, 0, 0, 0, 1, 0x65, 8]
        );
        // The key stream continues in the middle of a cipher block.
        let second = encrypt(&[0, 0, 0, 3, 0x41, 1, 2]);
        let second = feed(&mut stream, &packet(TYPE_VIDEO, 8, &second)).expect("picture");
        assert!(!second.key_frame);
        assert_eq!(second.data[..], [0, 0, 0, 1, 0x41, 1, 2]);
    }

    #[test]
    fn damaged_packets_are_skipped() {
        let mut stream = VideoStream::new(&VideoKeys::derive(&[3; 16], 1));
        for payload in [&[][..], &[1], &[9; 40]] {
            assert_eq!(feed(&mut stream, &packet(TYPE_VIDEO, 1, payload)), None);
            assert_eq!(feed(&mut stream, &packet(TYPE_CONFIG, 1, payload)), None);
            assert_eq!(feed(&mut stream, &packet(5, 1, payload)), None);
        }
        let mut header = [0; HEADER_LEN];
        header[3] = 0xff;
        assert!(Header::parse(&header).is_err());
    }
}
