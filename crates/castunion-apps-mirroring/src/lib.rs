//! Cast Streaming receiver: Android's "Cast screen" tile and Chrome's tab and desktop
//! casting.
//!
//! The sender does not hand over a media URL but offers live, encrypted RTP streams.
//! The session answers the offer ([`offer`]), receives and decrypts the streams
//! ([`stream`]) and passes the frames to the player over a [`castunion_live`] link.
//!
//! `offer`, `receiver`, `rtp` and `rtcp` derive from castaway's `proto-cast`.

#![forbid(unsafe_code)]

mod audio;
mod clock;
mod error;
mod offer;
mod receiver;
mod rtcp;
mod rtp;
mod stream;

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use castunion_live::{Video, CONTENT_TYPE};
use castunion_sdk::{
    AppContext, AppManifest, AppProvider, AppSession, IdleReason, LaunchCredentials, LaunchError,
    LoadRequest, MediaResolveError, MessageDisposition, PlaybackController, PlaybackMedia,
    PlaybackState, PlaybackStream, PlayerState, StreamType,
};
use serde_json::{json, Value};
use tokio::net::UdpSocket;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::error::CastError;
use crate::offer::WEBRTC_NS;
use crate::stream::MirrorStream;

/// Chrome's and Android's audio + video mirroring apps.
pub const APP_IDS: &[&str] = &["0F5096E8", "674A0243"];

/// After a new offer, the player's report about the replaced stream is still to come.
const REPLACE_GRACE: Duration = Duration::from_secs(2);

/// Screen mirroring app provider.
#[derive(Debug, Default)]
pub struct Mirroring;

impl Mirroring {
    /// Construct the provider.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl AppProvider for Mirroring {
    fn manifest(&self) -> AppManifest {
        AppManifest::without_settings("mirroring", APP_IDS, "Screen Mirroring")
            .with_namespaces(&[WEBRTC_NS])
    }

    async fn launch(
        &self,
        _ctx: &AppContext,
        _credentials: LaunchCredentials,
    ) -> Result<Arc<dyn AppSession>, LaunchError> {
        Ok(Arc::new(MirroringSession::default()))
    }
}

#[derive(Default)]
struct MirroringSession {
    active: Mutex<Option<ActiveStream>>,
}

struct ActiveStream {
    started: Instant,
    sender_left: Arc<Notify>,
    tasks: [JoinHandle<()>; 2],
}

impl Drop for ActiveStream {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

#[async_trait]
impl AppSession for MirroringSession {
    async fn resolve_media(
        &self,
        _ctx: &AppContext,
        _request: &LoadRequest,
    ) -> Result<PlaybackMedia, MediaResolveError> {
        Err(MediaResolveError::invalid_request("MIRRORING_ONLY"))
    }

    async fn on_message(
        &self,
        ctx: &AppContext,
        namespace: &str,
        data: &Value,
    ) -> MessageDisposition {
        if namespace != WEBRTC_NS {
            return MessageDisposition::Unhandled;
        }
        let kind = data.get("type").and_then(Value::as_str).unwrap_or_default();
        if kind != "OFFER" {
            tracing::debug!(kind, "ignoring mirroring message");
            return MessageDisposition::Unhandled;
        }
        match self.accept(data, ctx.playback_controller()).await {
            Ok((answer, media_url)) => {
                ctx.send_custom(WEBRTC_NS, answer).await;
                let mut media = PlaybackMedia::new(
                    ctx.session_id.clone(),
                    vec![PlaybackStream::url(media_url, CONTENT_TYPE)],
                    StreamType::Live,
                );
                media.title = Some("Screen Mirroring".into());
                ctx.playback_controller().load(media).await;
            }
            Err(error) => {
                tracing::warn!(%error, "mirroring offer declined");
                let answer = json!({
                    "type": "ANSWER",
                    "seqNum": data.get("seqNum"),
                    "result": "error",
                    "error": { "code": 1, "description": error.to_string() },
                });
                ctx.send_custom(WEBRTC_NS, answer).await;
            }
        }
        MessageDisposition::Handled
    }

    async fn on_playback_update(&self, ctx: &AppContext, state: PlaybackState) {
        if state.player_state != PlayerState::Idle || state.idle_reason.is_none() {
            return;
        }
        let replaced = {
            let active = self.active.lock().expect("mirroring state poisoned");
            match active.as_ref() {
                Some(active) => active.started.elapsed() < REPLACE_GRACE,
                None => return,
            }
        };
        if replaced && state.idle_reason != Some(IdleReason::Cancelled) {
            return;
        }
        tracing::info!(reason = ?state.idle_reason, "mirroring player stopped");
        self.stop();
        ctx.playback_controller().exit().await;
    }

    async fn on_sender_disconnected(&self, _ctx: &AppContext) {
        self.sender_left();
    }

    async fn on_stop(&self, _ctx: &AppContext) {
        self.stop();
    }
}

impl MirroringSession {
    /// Answer an offer and start receiving, replacing any earlier stream.
    async fn accept(
        &self,
        offer: &Value,
        playback: Arc<dyn PlaybackController>,
    ) -> Result<(Value, String), CastError> {
        // Bound before answering: the sender starts streaming to this port at once.
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
        let (answer, config) = offer::negotiate(offer, socket.local_addr()?.port())?;

        let (url, link, serve) = castunion_live::listen(Some(Video {
            codec: config.video.codec.name(),
            key_frames_on_request: true,
        }))
        .await?;
        let sender_left = Arc::new(Notify::new());
        let stream = MirrorStream::new(socket, &config, link, Arc::clone(&sender_left));
        let receive = async move {
            stream.run().await;
            playback.exit().await;
        };

        let active = ActiveStream {
            started: Instant::now(),
            sender_left,
            tasks: [tokio::spawn(serve), tokio::spawn(receive)],
        };
        *self.active.lock().expect("mirroring state poisoned") = Some(active);
        Ok((answer, url))
    }

    fn sender_left(&self) {
        if let Some(active) = &*self.active.lock().expect("mirroring state poisoned") {
            active.sender_left.notify_one();
        }
    }

    fn stop(&self) {
        self.active.lock().expect("mirroring state poisoned").take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offer::{crypt_frame, negotiate};
    use crate::rtp::FrameId;
    use castunion_live::{HEADER_LEN, KIND_CONFIG, KIND_NOW_PLAYING, KIND_VIDEO};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    const SSRC: u32 = 100;

    #[derive(Default)]
    struct Playback {
        exited: tokio::sync::Notify,
    }

    #[async_trait]
    impl PlaybackController for Playback {
        async fn load(&self, _media: PlaybackMedia) {}
        async fn play(&self) {}
        async fn pause(&self) {}
        async fn seek(&self, _position: f64) {}
        async fn stop(&self) {}
        async fn exit(&self) {
            self.exited.notify_one();
        }
    }

    fn offer() -> Value {
        json!({"type": "OFFER", "seqNum": 1, "offer": {"castMode": "mirroring",
            "supportedStreams": [{"index": 0, "type": "video_source", "codecName": "h264",
            "rtpPayloadType": 96, "ssrc": SSRC, "timeBase": "1/90000", "targetDelay": 400,
            "aesKey": "000102030405060708090a0b0c0d0e0f",
            "aesIvMask": "0f0e0d0c0b0a09080706050403020100"}]}})
    }

    /// A single-packet frame, encrypted as a sender would.
    fn rtp(frame_id: u8, key_frame: bool, payload: &[u8]) -> Vec<u8> {
        let (_, config) = negotiate(&offer(), 1).expect("offer");
        let mut packet = vec![0x80, 0x80 | 96, 0, frame_id];
        packet.extend_from_slice(&(u32::from(frame_id) * 3_000).to_be_bytes());
        packet.extend_from_slice(&SSRC.to_be_bytes());
        packet.extend_from_slice(&[u8::from(key_frame) << 7, frame_id, 0, 0, 0, 0]);
        let id = FrameId::new(i64::from(frame_id));
        packet.extend(crypt_frame(&config.video, id, payload).expect("encrypt"));
        packet
    }

    async fn read_packet(player: &mut TcpStream) -> (u8, u8, i64, Vec<u8>) {
        let mut header = [0; HEADER_LEN];
        player.read_exact(&mut header).await.expect("header");
        let due = i64::from_be_bytes(header[2..10].try_into().expect("due"));
        let len = u32::from_be_bytes(header[14..18].try_into().expect("len"));
        let mut payload = vec![0; len as usize];
        player.read_exact(&mut payload).await.expect("payload");
        (header[0], header[1], due, payload)
    }

    #[tokio::test]
    async fn frames_reach_the_player_decrypted_and_in_order() {
        let session = MirroringSession::default();
        let playback = Arc::new(Playback::default());
        let (answer, url) = session
            .accept(&offer(), playback.clone())
            .await
            .expect("offer");
        let udp_port = answer["answer"]["udpPort"].as_u64().expect("port") as u16;

        let (address, token) = url
            .strip_prefix("tcp://")
            .and_then(|rest| rest.split_once('/'))
            .expect("url");
        let mut player = TcpStream::connect(address).await.expect("player");
        let greeting = format!("{token}\n");
        player.write_all(greeting.as_bytes()).await.expect("token");
        let (kind, _, _, codecs) = read_packet(&mut player).await;
        assert_eq!(kind, KIND_CONFIG);
        assert_eq!(codecs, br#"{"lossless":false,"video":"h264"}"#);
        assert_eq!(read_packet(&mut player).await.0, KIND_NOW_PLAYING);

        let sender = UdpSocket::bind("127.0.0.1:0").await.expect("sender");
        sender
            .connect(("127.0.0.1", udp_port))
            .await
            .expect("route");
        // The first two frames arrive swapped.
        for packet in [
            rtp(1, false, b"delta"),
            rtp(0, true, b"key"),
            rtp(2, false, b"last"),
        ] {
            sender.send(&packet).await.expect("send");
        }

        for (flags, expected) in [(1, "key"), (0, "delta"), (0, "last")] {
            let (kind, got_flags, due, payload) = read_packet(&mut player).await;
            assert_eq!((kind, got_flags), (KIND_VIDEO, flags));
            assert_eq!(payload, expected.as_bytes());
            assert!((0..=300_000).contains(&due), "due in {due} us");
        }
        // Every frame was acknowledged to the sender.
        let mut feedback = [0; 1500];
        let heard = sender.recv(&mut feedback).await.expect("feedback");
        assert!(crate::rtcp::is_rtcp(&feedback[..heard]));

        session.stop();
        assert_eq!(player.read(&mut feedback).await.expect("end"), 0);
    }

    #[tokio::test]
    async fn a_player_with_the_wrong_token_gets_nothing() {
        let session = MirroringSession::default();
        let (_, url) = session
            .accept(&offer(), Arc::new(Playback::default()))
            .await
            .expect("offer");
        let address = url.trim_start_matches("tcp://").split('/').next();
        let mut player = TcpStream::connect(address.expect("address"))
            .await
            .expect("player");
        player.write_all(&[b'x'; 33]).await.expect("token");
        let mut byte = [0; 1];
        assert_eq!(player.read(&mut byte).await.unwrap_or(0), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_sender_closes_the_app() {
        let session = MirroringSession::default();
        let playback = Arc::new(Playback::default());
        session
            .accept(&offer(), playback.clone())
            .await
            .expect("offer");
        tokio::time::timeout(Duration::from_secs(12), playback.exited.notified())
            .await
            .expect("exit");
    }

    #[tokio::test(start_paused = true)]
    async fn a_sender_that_left_closes_the_app_at_once() {
        let session = MirroringSession::default();
        let playback = Arc::new(Playback::default());
        session
            .accept(&offer(), playback.clone())
            .await
            .expect("offer");
        session.sender_left();
        tokio::time::timeout(Duration::from_secs(2), playback.exited.notified())
            .await
            .expect("exit");
    }

    #[tokio::test]
    async fn a_stream_outlives_its_control_connection() {
        let session = MirroringSession::default();
        let playback = Arc::new(Playback::default());
        let (answer, _) = session
            .accept(&offer(), playback.clone())
            .await
            .expect("offer");
        let port = answer["answer"]["udpPort"].as_u64().expect("port") as u16;
        let sender = UdpSocket::bind("127.0.0.1:0").await.expect("sender");
        session.sender_left();
        for frame in 0..8 {
            let packet = rtp(frame, frame == 0, b"frame");
            sender
                .send_to(&packet, ("127.0.0.1", port))
                .await
                .expect("send");
            let exited = playback.exited.notified();
            let wait = tokio::time::timeout(Duration::from_millis(250), exited);
            assert!(wait.await.is_err(), "stream ended while frames arrived");
        }
    }
}
