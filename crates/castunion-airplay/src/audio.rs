//! Streamed audio: RTP packets over UDP, put in order, decrypted and given due times.
//!
//! The wire format follows castaway's `proto-airplay`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use aes::cipher::{block_padding::NoPadding, BlockDecryptMut as _, KeyIvInit as _};
use alac::StreamInfo;
use bytes::Bytes;
use castunion_live::{AudioFormat, Packet};
use tokio::time::Instant;

use crate::clock::shifted;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

const TYPE_SYNC: u8 = 84;
const TYPE_RESENT: u8 = 86;
const TYPE_AUDIO: u8 = 96;
const RTP_HEADER: usize = 12;
/// Sent instead of a frame while nothing plays.
const NO_DATA: [u8; 4] = [0, 0x68, 0x34, 0];

/// How long before it is due audio goes to the player. The rest of the time is left
/// for lost packets to be sent again.
const LEAD: Duration = Duration::from_millis(300);
/// Audio later than this is of no use.
const TOO_LATE: Duration = Duration::from_millis(100);
/// Without word from the sender when to play, playing starts after this.
const SYNC_TIMEOUT: Duration = Duration::from_secs(1);
const RESEND_INTERVAL: Duration = Duration::from_millis(100);
/// More missing packets than this are a new start rather than a loss.
const MAX_GAP: u64 = 128;
/// About ten seconds.
const MAX_WAITING: usize = 1280;

#[derive(Clone, PartialEq, Eq)]
pub struct AudioKey {
    pub key: [u8; 16],
    pub iv: [u8; 16],
}

impl std::fmt::Debug for AudioKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AudioKey")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Codec {
    Alac(StreamInfo),
    /// Signed 16 bit, big-endian.
    Pcm,
    /// With its `AudioSpecificConfig`.
    Aac(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioConfig {
    pub codec: Codec,
    pub sample_rate: u32,
    pub channels: u8,
    /// Samples per channel in a packet.
    pub frame_len: u32,
    pub key: Option<AudioKey>,
    /// Added to every due time.
    pub delay: Duration,
}

/// The sender's word on which sample is due when.
#[derive(Debug, Clone, Copy)]
struct Sync {
    rtp: u32,
    due: Instant,
}

struct Waiting {
    rtp: u32,
    payload: Bytes,
}

pub struct AudioStream {
    config: AudioConfig,
    format: Arc<AudioFormat>,
    alac: Option<alac::Decoder>,
    sync: Option<Sync>,
    /// Since when packets have been waiting for a sync.
    unsynced_since: Option<Instant>,
    /// By sequence number, continued beyond 16 bits.
    waiting: BTreeMap<u64, Waiting>,
    missing: BTreeMap<u64, Instant>,
    highest: Option<u64>,
    /// The first packet that has not been played.
    next: u64,
    /// Where the packet after the last played one starts.
    next_rtp: Option<u32>,
}

impl AudioStream {
    pub fn new(config: AudioConfig) -> Self {
        let (codec, specific_config) = match &config.codec {
            Codec::Aac(config) => ("aac", Some(config.clone())),
            Codec::Alac(_) | Codec::Pcm => ("pcm", None),
        };
        let format = Arc::new(AudioFormat {
            codec,
            sample_rate: config.sample_rate,
            channels: config.channels,
            config: specific_config,
        });
        let alac = match &config.codec {
            Codec::Alac(info) => Some(alac::Decoder::new(info.clone())),
            _ => None,
        };
        Self {
            config,
            format,
            alac,
            sync: None,
            unsynced_since: None,
            waiting: BTreeMap::new(),
            missing: BTreeMap::new(),
            highest: None,
            next: 0,
            next_rtp: None,
        }
    }

    /// Take in a packet from the audio port, or one sent again from the control port.
    pub fn packet(&mut self, datagram: &[u8], now: Instant) {
        let mut packet = datagram;
        if kind(packet) == Some(TYPE_RESENT) {
            packet = packet.get(4..).unwrap_or_default();
        }
        let (Some(TYPE_AUDIO), Some(payload)) = (kind(packet), packet.get(RTP_HEADER..)) else {
            return;
        };
        let sequence = self.extend(u16::from_be_bytes([packet[2], packet[3]]));
        let rtp = u32_be(packet, 4).unwrap_or_default();
        self.missing.remove(&sequence);
        // The highest number is only ever raised, so this also covers repetitions.
        if sequence < self.next || self.waiting.contains_key(&sequence) {
            return;
        }
        match self.highest {
            Some(highest) if sequence > highest + 1 && sequence - highest <= MAX_GAP => {
                for lost in highest + 1..sequence {
                    self.missing.insert(lost, now);
                }
            }
            _ => {}
        }
        self.highest = Some(self.highest.unwrap_or(sequence).max(sequence));
        let payload = if payload == NO_DATA {
            Bytes::new()
        } else {
            self.decrypt(payload)
        };
        self.waiting.insert(sequence, Waiting { rtp, payload });
        if self.waiting.len() > MAX_WAITING {
            self.waiting.pop_first();
        }
        if self.sync.is_none() {
            self.unsynced_since.get_or_insert(now);
        }
    }

    /// The 16-bit number continued from the highest one so far.
    fn extend(&self, sequence: u16) -> u64 {
        // Starting high leaves room for packets from before the first one.
        let highest = self.highest.unwrap_or((1 << 32) | u64::from(sequence));
        let distance = sequence.wrapping_sub(highest as u16) as i16;
        highest.saturating_add_signed(distance.into())
    }

    fn decrypt(&self, payload: &[u8]) -> Bytes {
        let mut data = payload.to_vec();
        if let Some(AudioKey { key, iv }) = &self.config.key {
            // Every packet starts anew, and an incomplete last block is not encrypted.
            let whole = data.len() / 16 * 16;
            let _ = Aes128CbcDec::new(key.into(), iv.into())
                .decrypt_padded_mut::<NoPadding>(&mut data[..whole]);
        }
        data.into()
    }

    /// The sender says `rtp` is due at `due`.
    pub fn sync(&mut self, rtp: u32, due: Instant) {
        self.sync = Some(Sync { rtp, due });
        self.unsynced_since = None;
    }

    /// Discard everything before `sequence`, or all there is.
    pub fn flush(&mut self, sequence: Option<u16>) {
        let first = match sequence {
            Some(sequence) => self.extend(sequence),
            None => self.highest.map_or(0, |highest| highest + 1),
        };
        if self.highest.is_some() {
            self.waiting = self.waiting.split_off(&first);
            self.missing = self.missing.split_off(&first);
            self.next = self.next.max(first);
        }
        self.next_rtp = None;
        // The sample counter usually jumps, making the old sync wrong.
        self.sync = None;
        self.unsynced_since = None;
    }

    /// Lost packets to ask for now, as first number and count.
    pub fn resend_requests(&mut self, now: Instant) -> Vec<(u16, u16)> {
        let mut requests: Vec<(u64, u16)> = Vec::new();
        for (sequence, ask_at) in &mut self.missing {
            if *ask_at > now {
                continue;
            }
            *ask_at = now + RESEND_INTERVAL;
            match requests.last_mut() {
                Some((first, count)) if *first + u64::from(*count) == *sequence => *count += 1,
                _ => requests.push((*sequence, 1)),
            }
        }
        requests
            .into_iter()
            .map(|(first, count)| (first as u16, count))
            .collect()
    }

    /// Everything the player should have by now.
    pub fn poll(&mut self, now: Instant) -> Vec<Packet> {
        let mut out = Vec::new();
        if self.sync.is_none() {
            let waited_out = self
                .unsynced_since
                .is_some_and(|since| now.duration_since(since) >= SYNC_TIMEOUT);
            if let (true, Some(first)) = (waited_out, self.waiting.values().next()) {
                tracing::debug!("the sender does not say when to play");
                self.sync(first.rtp, now);
            }
        }
        let Some(sync) = self.sync else { return out };
        while let Some(entry) = self.waiting.first_entry() {
            let ahead = entry.get().rtp.wrapping_sub(sync.rtp) as i32;
            let ahead = i64::from(ahead) * 1_000_000_000 / i64::from(self.config.sample_rate);
            let due = shifted(sync.due + self.config.delay, ahead).unwrap_or(now);
            if due > now + LEAD {
                break;
            }
            let (sequence, Waiting { rtp, payload }) = entry.remove_entry();
            self.next = sequence + 1;
            self.missing = self.missing.split_off(&self.next);
            if due + TOO_LATE < now {
                self.next_rtp = None;
                continue;
            }
            let gap = self.next_rtp.map_or(0, |next| rtp.wrapping_sub(next));
            self.next_rtp = Some(rtp.wrapping_add(self.config.frame_len));
            // Raw samples have no time stamps of their own to make up for a loss.
            if self.format.codec == "pcm" && (1..=self.config.sample_rate).contains(&gap) {
                let gap_time = Duration::from_secs(1) * gap / self.config.sample_rate;
                let silence = vec![0; gap as usize * usize::from(self.config.channels) * 2];
                let due = due.checked_sub(gap_time).unwrap_or(now);
                out.push(Packet::audio(silence.into(), self.format.clone(), due));
            }
            if let Some(frame) = self.decode(payload).filter(|frame| !frame.is_empty()) {
                out.push(Packet::audio(frame, self.format.clone(), due));
            }
        }
        out
    }

    /// The player decodes AAC; the rest becomes little-endian samples here.
    fn decode(&mut self, payload: Bytes) -> Option<Bytes> {
        if payload.is_empty() {
            return None;
        }
        match (&self.config.codec, &mut self.alac) {
            (Codec::Pcm, _) => Some(
                payload
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .flat_map(|sample| [sample[1], sample[0]])
                    .collect(),
            ),
            (Codec::Alac(info), Some(decoder)) => {
                let mut samples = vec![0i16; info.max_samples_per_packet() as usize];
                match decoder.decode_packet(&payload, &mut samples) {
                    Ok(samples) => Some(
                        samples
                            .iter()
                            .flat_map(|sample| sample.to_le_bytes())
                            .collect(),
                    ),
                    Err(error) => {
                        tracing::debug!(%error, "damaged audio packet");
                        None
                    }
                }
            }
            _ => Some(payload),
        }
    }
}

fn kind(packet: &[u8]) -> Option<u8> {
    packet.get(1).map(|byte| byte & 0x7f)
}

fn u32_be(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// A sync packet: the sample due at the given NTP time.
pub fn parse_sync(packet: &[u8]) -> Option<(u32, u64)> {
    if kind(packet) != Some(TYPE_SYNC) {
        return None;
    }
    Some((u32_be(packet, 4)?, crate::clock::u64_be(packet, 8)?))
}

/// Ask for `count` packets from number `first` on.
pub fn resend_request(first: u16, count: u16) -> [u8; 8] {
    let [first_high, first_low] = first.to_be_bytes();
    let [count_high, count_low] = count.to_be_bytes();
    [
        0x80, 0xd5, 0, 1, first_high, first_low, count_high, count_low,
    ]
}

/// What a sender puts on the wire, for tests.
#[cfg(test)]
pub fn packet(sequence: u16, rtp: u32, payload: &[u8]) -> Vec<u8> {
    let mut packet = vec![0x80, TYPE_AUDIO];
    packet.extend_from_slice(&sequence.to_be_bytes());
    packet.extend_from_slice(&rtp.to_be_bytes());
    packet.extend_from_slice(&[0; 4]);
    packet.extend_from_slice(payload);
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 1000;

    fn config(codec: Codec) -> AudioConfig {
        AudioConfig {
            codec,
            sample_rate: RATE,
            channels: 1,
            frame_len: 10,
            key: None,
            delay: Duration::ZERO,
        }
    }

    fn payloads(packets: &[Packet]) -> Vec<Vec<u8>> {
        packets.iter().map(|p| p.payload.to_vec()).collect()
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn packets_are_ordered_deduplicated_and_timed_across_wraparound() {
        let now = Instant::now();
        let mut stream = AudioStream::new(config(Codec::Aac(vec![1, 2])));
        let start = u32::MAX - 4;
        for (sequence, step) in [(65534u16, 0u32), (0, 2), (65535, 1), (0, 2), (1, 3)] {
            let rtp = start.wrapping_add(step * 10);
            stream.packet(&packet(sequence, rtp, &[step as u8]), now);
        }
        // Without a sync nothing plays yet.
        assert!(stream.poll(now).is_empty());
        stream.sync(start, now + ms(280));
        let played = stream.poll(now);
        assert_eq!(payloads(&played), [[0], [1], [2]]);
        assert_eq!(played[2].due, now + ms(300));
        assert_eq!(payloads(&stream.poll(now + ms(10))), [[3]]);
        // Too late, it was already passed.
        stream.packet(&packet(0, start, &[9]), now);
        assert!(stream.poll(now + ms(20)).is_empty());
    }

    #[test]
    fn lost_packets_are_asked_for_until_they_arrive() {
        let now = Instant::now();
        let mut stream = AudioStream::new(config(Codec::Aac(vec![])));
        stream.sync(0, now + ms(300));
        for sequence in [10, 13, 15] {
            stream.packet(&packet(sequence, u32::from(sequence) * 10, &[1]), now);
        }
        assert_eq!(stream.resend_requests(now), [(11, 2), (14, 1)]);
        assert!(stream.resend_requests(now + ms(50)).is_empty());
        let mut resent = vec![0x80, 0xd6, 0, 1];
        resent.extend(packet(11, 110, &[2]));
        stream.packet(&resent, now);
        assert_eq!(stream.resend_requests(now + ms(100)), [(12, 1), (14, 1)]);
        // Once played past, they no longer matter.
        assert_eq!(stream.poll(now + ms(150)).len(), 4);
        assert!(stream.resend_requests(now + ms(300)).is_empty());
    }

    #[test]
    fn losses_in_raw_audio_become_silence() {
        let now = Instant::now();
        let mut stream = AudioStream::new(config(Codec::Pcm));
        stream.sync(0, now);
        stream.packet(&packet(1, 0, &[1, 2]), now);
        stream.packet(&packet(3, 20, &[3, 4]), now);
        let played = stream.poll(now);
        assert_eq!(payloads(&played), [vec![2, 1], vec![0; 20], vec![4, 3]]);
        assert_eq!(played[1].due, now + ms(10));
        assert_eq!(played[2].due, now + ms(20));
    }

    #[test]
    fn a_flush_drops_the_past_and_waits_for_a_new_sync() {
        let now = Instant::now();
        let mut stream = AudioStream::new(config(Codec::Aac(vec![])));
        stream.sync(0, now + ms(1000));
        for sequence in 0..4 {
            stream.packet(
                &packet(sequence, u32::from(sequence) * 10, &[sequence as u8]),
                now,
            );
        }
        stream.flush(Some(2));
        stream.packet(&packet(4, 5000, &[4]), now);
        stream.packet(&packet(1, 10, &[1]), now);
        assert!(stream.poll(now).is_empty());
        // No sync comes, so playing starts by itself after a while.
        assert_eq!(payloads(&stream.poll(now + SYNC_TIMEOUT)), [[2], [3]]);
        stream.flush(None);
        stream.sync(0, now);
        assert!(stream.poll(now).is_empty());
    }

    #[test]
    fn only_whole_blocks_are_encrypted() {
        use aes::cipher::BlockEncryptMut as _;
        let now = Instant::now();
        let (key, iv) = ([1; 16], [2; 16]);
        let mut settings = config(Codec::Aac(vec![]));
        settings.key = Some(AudioKey { key, iv });
        let mut stream = AudioStream::new(settings);
        stream.sync(0, now);
        let clear: Vec<u8> = (0..37).collect();
        for sequence in 0..2 {
            let mut data = clear.clone();
            cbc::Encryptor::<aes::Aes128>::new(&key.into(), &iv.into())
                .encrypt_padded_mut::<NoPadding>(&mut data[..32], 32)
                .expect("whole blocks");
            stream.packet(&packet(sequence, 0, &data), now);
        }
        assert_eq!(payloads(&stream.poll(now)), [clear.clone(), clear]);
    }

    #[test]
    fn alac_is_decoded() {
        let info =
            StreamInfo::from_sdp_format_parameters("4096 0 16 40 10 14 2 0 16388 1411200 44100")
                .expect("parameters");
        let now = Instant::now();
        let mut stream = AudioStream::new(AudioConfig {
            codec: Codec::Alac(info),
            sample_rate: 44_100,
            channels: 2,
            frame_len: 4096,
            key: None,
            delay: Duration::ZERO,
        });
        stream.sync(0, now);
        let mut records = &include_bytes!("../testdata/alac-tone.bin")[..];
        let mut sequence = 0u16;
        while let Some((len, rest)) = records.split_first_chunk() {
            let (record, rest) = rest.split_at(u32::from_le_bytes(*len) as usize);
            stream.packet(&packet(sequence, u32::from(sequence) * 4096, record), now);
            sequence += 1;
            records = rest;
        }
        // A damaged packet costs only itself.
        stream.packet(
            &packet(sequence, u32::from(sequence) * 4096, &[0x20, 0xff]),
            now,
        );
        let mut samples = Vec::new();
        for elapsed in [0, 300, 600, 900] {
            for packet in stream.poll(now + ms(elapsed)) {
                samples.extend(
                    packet
                        .payload
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|frame| i16::from_le_bytes([frame[0], frame[1]])),
                );
            }
        }
        assert_eq!(samples.len(), 44_100);
        // 440 Hz at 0.7 of full scale.
        for (index, sample) in samples.iter().enumerate() {
            let phase = index as f64 / 44_100.0 * 440.0 * std::f64::consts::TAU;
            let expected = phase.sin() * 0.7 * 32768.0;
            assert!(
                (f64::from(*sample) - expected).abs() < 16.0,
                "sample {index}"
            );
        }
    }
}
