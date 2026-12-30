//! Hands decrypted frames to the player over a loopback TCP connection.
//!
//! The player connects to `tcp://127.0.0.1:<port>/<token>`, sends the token and a
//! newline, and then reads packets: an 18-byte big-endian header of kind (`u8`), flags
//! (`u8`, bit 0 = key frame), due time (`i64`, microseconds from now until the frame
//! should be shown or heard), a reserved `u32` and the payload length (`u32`),
//! followed by the payload. The first packet names the video codec as JSON, and one with
//! the audio format precedes the first audio frame and any change of it. The player may
//! send [`REQUEST_KEY_FRAME`] at any time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::Instant;

pub const KIND_CONFIG: u8 = 0;
pub const KIND_VIDEO: u8 = 1;
pub const KIND_AUDIO: u8 = 2;
pub const KIND_AUDIO_FORMAT: u8 = 3;
pub const HEADER_LEN: usize = 18;
pub const REQUEST_KEY_FRAME: u8 = b'K';

/// Frames waiting for a slow player: about two seconds of audio and video.
const QUEUE_DEPTH: usize = 256;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Packet {
    pub kind: u8,
    pub key_frame: bool,
    pub due: Instant,
    pub payload: Bytes,
    /// The audio format this frame needs; the player is told when it changes.
    pub audio_format: Option<Bytes>,
}

/// The receive loop's end of the player connection.
#[derive(Debug)]
pub struct PlayerLink {
    packets: mpsc::Sender<Packet>,
    connected: Arc<AtomicBool>,
    key_frame_requests: mpsc::Receiver<()>,
    /// Video is held back until the next key frame, since something was dropped.
    needs_key_frame: bool,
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
            tracing::debug!("mirroring player is behind; dropping video");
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
}

/// Create a link and the future serving it, which runs until the link is dropped.
pub fn open(
    listener: TcpListener,
    token: String,
    config: Bytes,
) -> (PlayerLink, impl std::future::Future<Output = ()>) {
    let (packets, mut queue) = mpsc::channel(QUEUE_DEPTH);
    let (requests, key_frame_requests) = mpsc::channel(4);
    let connected = Arc::new(AtomicBool::new(false));
    let link = PlayerLink {
        packets,
        connected: connected.clone(),
        key_frame_requests,
        needs_key_frame: true,
    };
    let serve = async move {
        loop {
            let stream = tokio::select! {
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => stream,
                    Err(error) => {
                        tracing::warn!(%error, "mirroring player connection failed");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                },
                // Nothing is queued while disconnected, so this only sees the end.
                packet = queue.recv() => match packet {
                    Some(_) => continue,
                    None => return,
                },
            };
            let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake(stream, &token));
            let Ok(Some(stream)) = handshake.await else {
                tracing::warn!("rejected an unknown mirroring player connection");
                continue;
            };
            tracing::info!("mirroring player connected");
            connected.store(true, Ordering::Release);
            let _ = requests.try_send(());
            let open = relay(stream, &config, &mut queue, &requests).await;
            connected.store(false, Ordering::Release);
            if !open {
                return;
            }
            tracing::info!("mirroring player disconnected");
            while queue.try_recv().is_ok() {}
        }
    };
    (link, serve)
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

/// Forward packets until the player leaves (`true`) or the session ends (`false`).
async fn relay(
    stream: TcpStream,
    config: &Bytes,
    queue: &mut mpsc::Receiver<Packet>,
    requests: &mpsc::Sender<()>,
) -> bool {
    let (mut reader, mut writer) = stream.into_split();
    let greeting = announcement(KIND_CONFIG, config.clone());
    let mut audio_format = None;
    if write_packet(&mut writer, &greeting).await.is_err() {
        return true;
    }
    let mut request = [0; 1];
    loop {
        tokio::select! {
            packet = queue.recv() => {
                let Some(packet) = packet else { return false; };
                if packet.audio_format.is_some() && packet.audio_format != audio_format {
                    audio_format.clone_from(&packet.audio_format);
                    let format = audio_format.clone().unwrap_or_default();
                    let packet = announcement(KIND_AUDIO_FORMAT, format);
                    if write_packet(&mut writer, &packet).await.is_err() {
                        return true;
                    }
                }
                if write_packet(&mut writer, &packet).await.is_err() {
                    return true;
                }
            }
            read = reader.read(&mut request) => match read {
                Ok(1) if request[0] == REQUEST_KEY_FRAME => {
                    let _ = requests.try_send(());
                }
                Ok(1..) => {}
                Ok(0) | Err(_) => return true,
            },
        }
    }
}

fn announcement(kind: u8, payload: Bytes) -> Packet {
    Packet {
        kind,
        key_frame: false,
        due: Instant::now(),
        payload,
        audio_format: None,
    }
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
