//! Hands frames to the player over a loopback TCP connection.
//!
//! The player connects to `tcp://127.0.0.1:<port>/<token>`, sends the token and a
//! newline, and then reads packets: an 18-byte big-endian header of kind (`u8`), flags
//! (`u8`, bit 0 = key frame), due time (`i64`, microseconds from now until the frame
//! should be shown or heard), a reserved `u32` and the payload length (`u32`),
//! followed by the payload. The first packet describes the video as JSON. One with the
//! audio format precedes the first audio frame and any change of it; the current track
//! and its artwork follow as they change. The player may send [`REQUEST_KEY_FRAME`] at
//! any time.

use std::future::Future;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

pub const KIND_CONFIG: u8 = 0;
pub const KIND_VIDEO: u8 = 1;
pub const KIND_AUDIO: u8 = 2;
pub const KIND_AUDIO_FORMAT: u8 = 3;
pub const KIND_NOW_PLAYING: u8 = 4;
pub const KIND_ARTWORK: u8 = 5;
pub const HEADER_LEN: usize = 18;
pub const REQUEST_KEY_FRAME: u8 = b'K';

/// Frames waiting for a slow player: about two seconds of audio and video.
const QUEUE_DEPTH: usize = 256;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// Video kept to repeat it to a player that starts over, at most.
const MAX_REPLAY_BYTES: usize = 32 * 1024 * 1024;

/// The video in a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Video {
    /// Codec name: `h264`, `hevc`, `vp8` or `vp9`.
    pub codec: &'static str,
    /// Whether the sender can be asked for a key frame. If not, no frame may be lost:
    /// send with [`PlayerLink::send_reliable`].
    pub key_frames_on_request: bool,
}

/// What a decoder needs to know before the first audio frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFormat {
    /// `opus`, `aac` or `pcm` (signed 16 bit, little-endian).
    pub codec: &'static str,
    pub sample_rate: u32,
    pub channels: u8,
    /// Decoder configuration, such as AAC's `AudioSpecificConfig`.
    pub config: Option<Vec<u8>>,
}

impl AudioFormat {
    fn to_json(&self) -> Bytes {
        let config: Option<String> = self
            .config
            .as_ref()
            .map(|bytes| bytes.iter().map(|byte| format!("{byte:02x}")).collect());
        let format = json!({
            "codec": self.codec,
            "sampleRate": self.sample_rate,
            "channels": self.channels,
            "config": config,
        });
        Bytes::from(format.to_string())
    }
}

/// The track shown while audio plays without video.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// An encoded image; empty if there is none.
    pub artwork: Bytes,
}

#[derive(Debug, Clone)]
pub struct Packet {
    pub kind: u8,
    pub key_frame: bool,
    pub due: Instant,
    pub payload: Bytes,
    /// The audio format this frame needs; the player is told when it changes.
    pub audio_format: Option<Arc<AudioFormat>>,
}

impl Packet {
    #[must_use]
    pub fn video(payload: Bytes, key_frame: bool, due: Instant) -> Self {
        Self {
            kind: KIND_VIDEO,
            key_frame,
            due,
            payload,
            audio_format: None,
        }
    }

    #[must_use]
    pub fn audio(payload: Bytes, format: Arc<AudioFormat>, due: Instant) -> Self {
        Self {
            kind: KIND_AUDIO,
            key_frame: true,
            due,
            payload,
            audio_format: Some(format),
        }
    }

    fn announcement(kind: u8, payload: Bytes) -> Self {
        Self {
            kind,
            key_frame: false,
            due: Instant::now(),
            payload,
            audio_format: None,
        }
    }
}

/// Sends audio, independently of the video in the same link.
#[derive(Debug, Clone)]
pub struct AudioSender {
    packets: mpsc::Sender<Packet>,
    connected: Arc<AtomicBool>,
}

impl AudioSender {
    /// Queue a frame, dropping it if the player is absent or too slow.
    pub fn send(&self, packet: Packet) {
        if self.connected.load(Ordering::Acquire) && self.packets.try_send(packet).is_err() {
            tracing::debug!("live player is behind; dropping audio");
        }
    }
}

/// The receiving end's side of the player connection.
#[derive(Debug)]
pub struct PlayerLink {
    packets: mpsc::Sender<Packet>,
    connected: Arc<AtomicBool>,
    key_frame_requests: mpsc::Receiver<()>,
    now_playing: Arc<watch::Sender<NowPlaying>>,
    /// Video is held back until the next key frame, since something was dropped.
    needs_key_frame: bool,
    /// Every video frame since the last key frame, for [`Self::send_reliable`].
    replay: Vec<Packet>,
    replay_bytes: usize,
}

impl PlayerLink {
    /// Queue a frame, dropping it if the player is absent or too slow.
    ///
    /// Returns `false` when the sender must be asked for a key frame.
    pub fn send(&mut self, packet: Packet) -> bool {
        let video = packet.kind == KIND_VIDEO;
        if !self.connected.load(Ordering::Acquire) {
            self.needs_key_frame = true;
            // The player asks for a key frame itself once it is there.
            return true;
        }
        if video && self.needs_key_frame {
            if !packet.key_frame {
                return false;
            }
            self.needs_key_frame = false;
        }
        if self.packets.try_send(packet).is_err() && video {
            tracing::debug!("live player is behind; dropping video");
            self.needs_key_frame = true;
            return false;
        }
        true
    }

    /// Whether the player asked for a key frame since the last call.
    pub fn take_key_frame_request(&mut self) -> bool {
        let mut requested = false;
        while self.key_frame_requests.try_recv().is_ok() {
            requested = true;
        }
        requested
    }

    /// Queue a video frame of a sender that cannot repeat itself, waiting for a slow
    /// player. Call [`Self::replay_if_requested`] regularly as well.
    pub async fn send_reliable(&mut self, packet: Packet) {
        self.replay_if_requested().await;
        if packet.key_frame {
            self.replay.clear();
            self.replay_bytes = 0;
        }
        // An incomplete run is useless, so once too long it is given up as a whole.
        if packet.key_frame || !self.replay.is_empty() {
            self.replay_bytes += packet.payload.len();
            self.replay.push(packet.clone());
            if self.replay_bytes > MAX_REPLAY_BYTES {
                tracing::debug!("too long without a key frame; nothing to repeat to the player");
                self.replay = Vec::new();
            }
        }
        if self.connected.load(Ordering::Acquire) {
            let _ = self.packets.send(packet).await;
        }
    }

    /// Give a player that starts over everything since the last key frame.
    pub async fn replay_if_requested(&mut self) {
        if !self.take_key_frame_request() {
            return;
        }
        for packet in &self.replay {
            if self.packets.send(packet.clone()).await.is_err() {
                return;
            }
        }
    }

    /// A handle for sending audio from another task.
    #[must_use]
    pub fn audio(&self) -> AudioSender {
        AudioSender {
            packets: self.packets.clone(),
            connected: self.connected.clone(),
        }
    }

    /// A handle for changing what the player shows as the current track.
    #[must_use]
    pub fn now_playing(&self) -> Arc<watch::Sender<NowPlaying>> {
        self.now_playing.clone()
    }
}

/// Open a link: the URL for the player, the sending end, and the future serving it,
/// which runs until every sending end is dropped.
///
/// # Errors
/// If no loopback port can be bound.
pub async fn listen(
    video: Option<Video>,
) -> std::io::Result<(String, PlayerLink, impl Future<Output = ()> + Send)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let url = format!("tcp://127.0.0.1:{}/{token}", listener.local_addr()?.port());
    let config = json!({
        "video": video.map(|video| video.codec),
        "lossless": video.is_some_and(|video| !video.key_frames_on_request),
    });
    let config = Bytes::from(config.to_string());

    let (packets, queue) = mpsc::channel(QUEUE_DEPTH);
    let (requests, key_frame_requests) = mpsc::channel(4);
    let (now_playing, track) = watch::channel(NowPlaying::default());
    let connected = Arc::new(AtomicBool::new(false));
    let link = PlayerLink {
        packets,
        connected: connected.clone(),
        key_frame_requests,
        now_playing: Arc::new(now_playing),
        needs_key_frame: true,
        replay: Vec::new(),
        replay_bytes: 0,
    };
    let server = Server {
        token,
        config,
        queue,
        requests,
        track,
        connected,
    };
    Ok((url, link, server.run(listener)))
}

struct Server {
    token: String,
    config: Bytes,
    queue: mpsc::Receiver<Packet>,
    requests: mpsc::Sender<()>,
    track: watch::Receiver<NowPlaying>,
    connected: Arc<AtomicBool>,
}

impl Server {
    async fn run(mut self, listener: TcpListener) {
        loop {
            let stream = tokio::select! {
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => stream,
                    Err(error) => {
                        tracing::warn!(%error, "live player connection failed");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                },
                // Nothing is queued while disconnected, so this only sees the end.
                packet = self.queue.recv() => match packet {
                    Some(_) => continue,
                    None => return,
                },
            };
            let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake(stream, &self.token));
            let Ok(Some(stream)) = handshake.await else {
                tracing::warn!("rejected an unknown live player connection");
                continue;
            };
            tracing::info!("live player connected");
            self.connected.store(true, Ordering::Release);
            let _ = self.requests.try_send(());
            let open = self.relay(stream).await;
            self.connected.store(false, Ordering::Release);
            if !open {
                return;
            }
            tracing::info!("live player disconnected");
            while self.queue.try_recv().is_ok() {}
        }
    }

    /// Forward packets until the player leaves (`true`) or the session ends (`false`).
    async fn relay(&mut self, stream: TcpStream) -> bool {
        let (mut reader, mut writer) = stream.into_split();
        let greeting = Packet::announcement(KIND_CONFIG, self.config.clone());
        if write_packet(&mut writer, &greeting).await.is_err() {
            return true;
        }
        let mut audio_format = None;
        let mut artwork = Bytes::new();
        self.track.mark_changed();
        let mut request = [0; 1];
        loop {
            tokio::select! {
                packet = self.queue.recv() => {
                    let Some(packet) = packet else { return false; };
                    if packet.audio_format.is_some() && packet.audio_format != audio_format {
                        audio_format.clone_from(&packet.audio_format);
                        let format = packet.audio_format.as_ref().map(|format| format.to_json());
                        let format = Packet::announcement(KIND_AUDIO_FORMAT, format.unwrap_or_default());
                        if write_packet(&mut writer, &format).await.is_err() {
                            return true;
                        }
                    }
                    if write_packet(&mut writer, &packet).await.is_err() {
                        return true;
                    }
                }
                Ok(()) = self.track.changed() => {
                    let track = self.track.borrow_and_update().clone();
                    let text = json!({
                        "title": track.title,
                        "artist": track.artist,
                        "album": track.album,
                    });
                    let text = Packet::announcement(KIND_NOW_PLAYING, Bytes::from(text.to_string()));
                    if write_packet(&mut writer, &text).await.is_err() {
                        return true;
                    }
                    if track.artwork != artwork {
                        artwork = track.artwork;
                        let image = Packet::announcement(KIND_ARTWORK, artwork.clone());
                        if write_packet(&mut writer, &image).await.is_err() {
                            return true;
                        }
                    }
                }
                read = reader.read(&mut request) => match read {
                    Ok(1) if request[0] == REQUEST_KEY_FRAME => {
                        let _ = self.requests.try_send(());
                    }
                    Ok(1..) => {}
                    Ok(0) | Err(_) => return true,
                },
            }
        }
    }
}

async fn handshake(mut stream: TcpStream, token: &str) -> Option<TcpStream> {
    let mut sent = vec![0; token.len() + 1];
    stream.read_exact(&mut sent).await.ok()?;
    if sent.strip_suffix(b"\n") != Some(token.as_bytes()) {
        return None;
    }
    let _ = stream.set_nodelay(true);
    Some(stream)
}

async fn write_packet(
    writer: &mut (impl AsyncWriteExt + Unpin),
    packet: &Packet,
) -> std::io::Result<()> {
    let now = Instant::now();
    let due_us = match packet.due.checked_duration_since(now) {
        Some(ahead) => i64::try_from(ahead.as_micros()).unwrap_or(i64::MAX),
        None => -i64::try_from((now - packet.due).as_micros()).unwrap_or(i64::MAX),
    };
    let len = u32::try_from(packet.payload.len()).map_err(std::io::Error::other)?;
    let mut frame = Vec::with_capacity(HEADER_LEN + packet.payload.len());
    frame.push(packet.kind);
    frame.push(u8::from(packet.key_frame));
    frame.extend_from_slice(&due_us.to_be_bytes());
    frame.extend_from_slice(&0u32.to_be_bytes());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&packet.payload);
    writer.write_all(&frame).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn connect(url: &str) -> TcpStream {
        let (address, token) = url
            .strip_prefix("tcp://")
            .and_then(|rest| rest.split_once('/'))
            .expect("url");
        let mut player = TcpStream::connect(address).await.expect("player");
        let greeting = format!("{token}\n");
        player.write_all(greeting.as_bytes()).await.expect("token");
        player
    }

    async fn read(player: &mut TcpStream) -> (u8, String) {
        let mut header = [0; HEADER_LEN];
        player.read_exact(&mut header).await.expect("header");
        let len = u32::from_be_bytes(header[14..18].try_into().expect("len"));
        let mut payload = vec![0; len as usize];
        player.read_exact(&mut payload).await.expect("payload");
        (header[0], String::from_utf8_lossy(&payload).into_owned())
    }

    async fn read_frame(player: &mut TcpStream) -> String {
        loop {
            if let (KIND_VIDEO, payload) = read(player).await {
                return payload;
            }
        }
    }

    fn frame(payload: &'static str, key_frame: bool) -> Packet {
        Packet::video(Bytes::from(payload), key_frame, Instant::now())
    }

    #[tokio::test]
    async fn a_late_or_returning_player_gets_everything_since_the_key_frame() {
        let (url, mut link, serve) = listen(Some(Video {
            codec: "h264",
            key_frames_on_request: false,
        }))
        .await
        .expect("listen");
        tokio::spawn(serve);
        link.send_reliable(frame("old", true)).await;
        link.send_reliable(frame("key", true)).await;
        link.send_reliable(frame("delta", false)).await;

        for _ in 0..2 {
            let mut player = connect(&url).await;
            let (kind, config) = read(&mut player).await;
            assert_eq!(kind, KIND_CONFIG);
            assert_eq!(config, r#"{"lossless":true,"video":"h264"}"#);
            link.replay_if_requested().await;
            assert_eq!(read_frame(&mut player).await, "key");
            assert_eq!(read_frame(&mut player).await, "delta");
        }
    }

    #[tokio::test]
    async fn the_player_learns_the_track_and_audio_format() {
        let (url, link, serve) = listen(None).await.expect("listen");
        tokio::spawn(serve);
        let track = link.now_playing();
        track.send_modify(|track| {
            track.title = Some("Song".into());
            track.artwork = Bytes::from_static(b"png");
        });
        let mut player = connect(&url).await;
        assert_eq!(read(&mut player).await.0, KIND_CONFIG);
        let (kind, text) = read(&mut player).await;
        assert_eq!(kind, KIND_NOW_PLAYING);
        assert_eq!(text, r#"{"album":null,"artist":null,"title":"Song"}"#);
        assert_eq!(read(&mut player).await, (KIND_ARTWORK, "png".into()));

        let format = Arc::new(AudioFormat {
            codec: "aac",
            sample_rate: 44_100,
            channels: 2,
            config: Some(vec![0x12, 0x10]),
        });
        let audio = link.audio();
        for payload in ["one", "two"] {
            audio.send(Packet::audio(
                Bytes::from(payload),
                format.clone(),
                Instant::now(),
            ));
        }
        let (kind, json) = read(&mut player).await;
        assert_eq!(kind, KIND_AUDIO_FORMAT);
        assert_eq!(
            json,
            r#"{"channels":2,"codec":"aac","config":"1210","sampleRate":44100}"#
        );
        assert_eq!(read(&mut player).await, (KIND_AUDIO, "one".into()));
        assert_eq!(read(&mut player).await, (KIND_AUDIO, "two".into()));
    }
}
