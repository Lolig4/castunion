//! The mirroring receive loop: UDP in, feedback out, decrypted frames to the player.
//!
//! Adapted from castaway's `rtp_actor`. What a datagram means is decided in
//! [`crate::rtp`], [`crate::receiver`] and [`crate::rtcp`]; this adds the socket and
//! the clock. Both streams share one socket and are told apart by SSRC.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use castunion_live::{AudioFormat, Packet, PlayerLink, KIND_AUDIO, KIND_VIDEO};
use tokio::net::UdpSocket;
use tokio::sync::Notify;
use tokio::time::{Instant, MissedTickBehavior};

use crate::audio::{aac_frame_duration, offered_format, split_adts};
use crate::clock::{ntp_to_us, SenderClock, StreamClock};
use crate::offer::{crypt_frame, Codec, MirrorConfig, StreamConfig};
use crate::receiver::{CastRtpReceiver, Consume};
use crate::rtcp;
use crate::rtp::{self, Dependency, FrameId};

/// Feedback cadence while the checkpoint stands still; an advance is acknowledged at
/// once, or the sender takes the delay for congestion and lowers its bitrate.
const FEEDBACK_INTERVAL: Duration = Duration::from_millis(33);
const MAX_DATAGRAM: usize = 1500;
/// Delay from capture to playout, unless the sender plans with less.
const MAX_PLAYOUT_DELAY_MS: u32 = 200;
/// A sender that has gone away without saying so ends the session after this long.
const SENDER_TIMEOUT: Duration = Duration::from_secs(10);
/// Phones end mirroring by just closing the Cast connection. Silence right after that
/// is the end; a stream that carries on has only lost its control connection.
const LEFT_TIMEOUT: Duration = Duration::from_millis(300);
const LEFT_WINDOW: Duration = Duration::from_secs(3);
const NTP_EPOCH_OFFSET_SECS: u64 = 2_208_988_800;

pub struct MirrorStream {
    socket: UdpSocket,
    link: PlayerLink,
    video: Stream,
    audio: Option<Stream>,
    sender_clock: SenderClock,
    /// Zero point of the local timeline.
    epoch: Instant,
    playout_delay: Duration,
    peer: Option<SocketAddr>,
    /// Signalled when a sender closed its Cast connection.
    sender_left: Arc<Notify>,
}

impl MirrorStream {
    pub fn new(
        socket: UdpSocket,
        config: &MirrorConfig,
        link: PlayerLink,
        sender_left: Arc<Notify>,
    ) -> Self {
        let delay = config.video.target_delay_ms.min(MAX_PLAYOUT_DELAY_MS);
        Self {
            socket,
            link,
            video: Stream::new(KIND_VIDEO, &config.video),
            audio: config
                .audio
                .as_ref()
                .map(|audio| Stream::new(KIND_AUDIO, audio)),
            sender_clock: SenderClock::default(),
            epoch: Instant::now(),
            playout_delay: Duration::from_millis(u64::from(delay)),
            peer: None,
            sender_left,
        }
    }

    /// Receive until the sender leaves or falls silent.
    pub async fn run(mut self) {
        let mut buf = vec![0u8; MAX_DATAGRAM];
        let mut ticker = tokio::time::interval(FEEDBACK_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last_heard = Instant::now();
        let mut left_at: Option<Instant> = None;
        let sender_left = Arc::clone(&self.sender_left);

        loop {
            let checkpoints_before = self.checkpoints();
            let fed_back = tokio::select! {
                result = self.socket.recv_from(&mut buf) => match result {
                    Ok((len, from)) => {
                        let now = Instant::now();
                        if self.dispatch(&Bytes::copy_from_slice(&buf[..len]), now) {
                            if self.peer.is_none() {
                                tracing::info!("mirroring stream started");
                            }
                            self.peer = Some(from);
                            last_heard = now;
                        }
                        false
                    }
                    Err(error) => {
                        // Linux reports a peer's ICMP errors here; the timeout decides.
                        tracing::debug!(%error, "mirroring socket error");
                        false
                    }
                },
                () = sender_left.notified() => {
                    left_at = Some(Instant::now());
                    false
                }
                _ = ticker.tick() => {
                    let just_left = left_at.is_some_and(|at| at.elapsed() < LEFT_WINDOW);
                    if just_left && last_heard.elapsed() >= LEFT_TIMEOUT {
                        tracing::info!("mirroring sender left");
                        return;
                    }
                    if last_heard.elapsed() >= SENDER_TIMEOUT {
                        tracing::info!("mirroring sender fell silent");
                        return;
                    }
                    if self.link.take_key_frame_request() {
                        self.video.receiver.request_key_frame();
                    }
                    self.send_feedback().await;
                    true
                }
            };

            self.deliver(Instant::now());
            if !fed_back && self.checkpoints() != checkpoints_before {
                self.send_feedback().await;
                ticker.reset();
            }
        }
    }

    fn checkpoints(&self) -> (FrameId, Option<FrameId>) {
        (
            self.video.receiver.checkpoint(),
            self.audio.as_ref().map(|s| s.receiver.checkpoint()),
        )
    }

    /// Take in one datagram; `false` if it does not belong to this session.
    fn dispatch(&mut self, datagram: &Bytes, now: Instant) -> bool {
        if rtcp::is_rtcp(datagram) {
            let Some(report) = rtcp::find_sender_report(datagram) else {
                return false;
            };
            let Some(stream) = stream_for(&mut self.video, &mut self.audio, report.sender_ssrc)
            else {
                return false;
            };
            let sender_us = ntp_to_us(report.ntp_timestamp);
            stream.clock.observe(report.rtp_timestamp, sender_us);
            stream.last_sender_report = Some((rtcp::status_report_id(report.ntp_timestamp), now));
            self.sender_clock
                .observe(sender_us, micros(now.duration_since(self.epoch)));
            return true;
        }
        let Some(ssrc) = datagram.get(8..12) else {
            return false;
        };
        let ssrc = u32::from_be_bytes([ssrc[0], ssrc[1], ssrc[2], ssrc[3]]);
        let Some(stream) = stream_for(&mut self.video, &mut self.audio, ssrc) else {
            return false;
        };
        match stream.receiver.receive(datagram) {
            Ok(_) => true,
            Err(error) => {
                tracing::debug!(%error, "malformed RTP datagram dropped");
                false
            }
        }
    }

    /// Hand every deliverable frame to the player.
    fn deliver(&mut self, now: Instant) {
        let now_us = micros(now.duration_since(self.epoch));
        for stream in std::iter::once(&mut self.video).chain(self.audio.as_mut()) {
            while let Some((key_frame, rtp, payload)) = stream.next_frame(now, self.playout_delay) {
                let captured = stream.clock.capture_time(rtp, now_us, &self.sender_clock);
                let due = captured.saturating_add(micros(self.playout_delay));
                let mut due = self.epoch + Duration::from_micros(u64::try_from(due).unwrap_or(0));
                let (payloads, spacing) = stream.unwrap_audio(payload);
                for payload in payloads {
                    let packet = Packet {
                        kind: stream.kind,
                        key_frame,
                        due,
                        payload,
                        audio_format: stream.audio_format.clone(),
                    };
                    if !self.link.send(packet) {
                        stream.receiver.request_key_frame();
                    }
                    due += spacing;
                }
            }
        }
    }

    async fn send_feedback(&mut self) {
        let Some(peer) = self.peer else {
            return;
        };
        let ntp = ntp_now();
        let now = Instant::now();
        for stream in std::iter::once(&mut self.video).chain(self.audio.as_mut()) {
            let mut feedback = stream.receiver.feedback(ntp);
            feedback.last_sender_report =
                stream
                    .last_sender_report
                    .map(|(report_id, heard_at)| rtcp::SenderReportEcho {
                        report_id,
                        delay: ntp_short(now.duration_since(heard_at)),
                    });
            let (packet, _) = rtcp::build(&feedback, rtp::MAX_PACKET_SIZE_IPV4);
            if let Err(error) = self.socket.send_to(&packet, peer).await {
                tracing::debug!(%error, "could not send mirroring feedback");
            }
        }
    }
}

fn stream_for<'a>(
    video: &'a mut Stream,
    audio: &'a mut Option<Stream>,
    ssrc: u32,
) -> Option<&'a mut Stream> {
    std::iter::once(video)
        .chain(audio.as_mut())
        .find(|stream| stream.config.sender_ssrc == ssrc)
}

struct Stream {
    kind: u8,
    config: StreamConfig,
    receiver: CastRtpReceiver,
    clock: StreamClock,
    /// Since when the next frame has been missing although later ones arrived.
    stalled_since: Option<Instant>,
    /// Id and arrival of the latest sender report, echoed for round-trip estimates.
    last_sender_report: Option<(u32, Instant)>,
    /// What the player is told about this stream, if it is audio.
    audio_format: Option<Arc<AudioFormat>>,
}

impl Stream {
    fn new(kind: u8, config: &StreamConfig) -> Self {
        Self {
            kind,
            receiver: CastRtpReceiver::new(config.sender_ssrc, config.receiver_ssrc),
            clock: StreamClock::new(config.rtp_timebase.get()),
            config: config.clone(),
            stalled_since: None,
            last_sender_report: None,
            audio_format: (kind == KIND_AUDIO).then(|| Arc::new(offered_format(config))),
        }
    }

    /// The bare frames in a payload and how far apart they play.
    fn unwrap_audio(&mut self, payload: Bytes) -> (Vec<Bytes>, Duration) {
        if self.config.codec == Codec::Aac {
            if let Some((format, frames)) = split_adts(&payload) {
                let spacing = aac_frame_duration(&format);
                if self.audio_format.as_deref() != Some(&format) {
                    self.audio_format = Some(Arc::new(format));
                }
                return (frames, spacing);
            }
        }
        (vec![payload], Duration::ZERO)
    }

    /// The next frame in order, or a later decodable one once `patience` ran out.
    fn next_frame(&mut self, now: Instant, patience: Duration) -> Option<(bool, u32, Bytes)> {
        let overdue = self
            .stalled_since
            .is_some_and(|since| now.duration_since(since) >= patience);
        let policy = if overdue {
            Consume::SkipToDecodable
        } else {
            Consume::InOrder
        };
        let Some(delivered) = self.receiver.next_frame(policy) else {
            if !self.receiver.is_awaiting_frames() {
                self.stalled_since = None;
            } else if self.stalled_since.is_none() {
                self.stalled_since = Some(now);
            } else if overdue {
                // Nothing decodable is on its way, so only a key frame helps.
                self.receiver.request_key_frame();
            }
            return None;
        };
        self.stalled_since = None;
        if delivered.skipped > 0 {
            tracing::debug!(
                skipped = delivered.skipped,
                kind = self.kind,
                "skipped late mirroring frames"
            );
        }
        let header = delivered.frame.header;
        let payload = crypt_frame(&self.config, header.frame_id, &delivered.frame.payload)
            .inspect_err(|error| tracing::warn!(%error, "cannot decrypt mirroring frame"))
            .ok()?;
        Some((
            header.dependency == Dependency::KeyFrame,
            header.rtp_timestamp.value() as u32,
            Bytes::from(payload),
        ))
    }
}

fn micros(duration: Duration) -> i64 {
    i64::try_from(duration.as_micros()).unwrap_or(i64::MAX)
}

/// A duration in RTCP's 16.16 fixed-point seconds.
fn ntp_short(duration: Duration) -> u32 {
    let ticks = duration.as_micros() * 65_536 / 1_000_000;
    u32::try_from(ticks).unwrap_or(u32::MAX)
}

fn ntp_now() -> Option<u64> {
    let unix = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let seconds = unix.as_secs().checked_add(NTP_EPOCH_OFFSET_SECS)?;
    let fraction = (u64::from(unix.subsec_nanos()) << 32) / 1_000_000_000;
    Some((seconds << 32) | fraction)
}
