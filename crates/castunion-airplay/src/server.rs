//! Connections from senders and the media sockets that belong to them.

use std::future::pending;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use bytes::{Buf, BytesMut};
use castunion_core::{DeviceHubHandle, Guest};
use castunion_live::{AudioSender, NowPlaying, Packet, PlayerLink, Video, CONTENT_TYPE};
use castunion_sdk::{
    AppContext, AppSession, LoadRequest, MediaResolveError, PlaybackController, PlaybackMedia,
    PlaybackState, PlaybackStream, PlayerState, StreamType,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use crate::audio::{parse_sync, resend_request, AudioConfig, AudioStream};
use crate::clock::Clock;
use crate::control::{Update, Volume};
use crate::identity::Identity;
use crate::mirror::{Header, VideoKeys, VideoStream, HEADER_LEN};
use crate::rtsp;
use crate::session::{Action, Ports, Session, MIRROR_DELAY};
use crate::AirPlayError;

const MAX_CONNECTIONS: usize = 32;
/// Senders that report in at all do so every two seconds.
const FEEDBACK_TIMEOUT: Duration = Duration::from_secs(20);
const KEEPALIVE: Duration = Duration::from_secs(10);
const AUDIO_TICK: Duration = Duration::from_millis(10);
const REPLAY_TICK: Duration = Duration::from_millis(100);
/// Clock requests come quickly at first, to know the offset before anything is due.
const CLOCK_INTERVALS: [Duration; 2] = [Duration::from_millis(300), Duration::from_secs(3)];
const QUICK_CLOCK_REQUESTS: u32 = 3;

/// Where media is played.
#[async_trait]
pub trait Stage: Send + Sync {
    /// Play the guest's media, ending what runs there. `None` if the stage is gone.
    async fn present(&self, guest: Guest) -> Option<Arc<dyn PlaybackController>>;
}

#[async_trait]
impl Stage for DeviceHubHandle {
    async fn present(&self, guest: Guest) -> Option<Arc<dyn PlaybackController>> {
        DeviceHubHandle::present(self, guest).await.ok()
    }
}

pub async fn run(
    listener: TcpListener,
    identity: Identity,
    stage: Arc<dyn Stage>,
    shutdown: CancellationToken,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            () = shutdown.cancelled() => break,
            Some(_) = connections.join_next() => {}
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) if connections.len() < MAX_CONNECTIONS => {
                    let session = Session::new(identity.clone());
                    let (stage, shutdown) = (stage.clone(), shutdown.clone());
                    connections.spawn(async move {
                        if let Err(error) = serve(stream, session, stage, shutdown).await {
                            tracing::debug!(%peer, %error, "AirPlay connection failed");
                        }
                    });
                }
                Ok((_, peer)) => tracing::warn!(%peer, "too many AirPlay connections"),
                Err(error) => {
                    tracing::warn!(%error, "AirPlay connection not accepted");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
        }
    }
    // They see the shutdown too and hand back the screen.
    while connections.join_next().await.is_some() {}
}

async fn serve(
    stream: TcpStream,
    session: Session,
    stage: Arc<dyn Stage>,
    shutdown: CancellationToken,
) -> Result<(), AirPlayError> {
    let _ = stream.set_nodelay(true);
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(KEEPALIVE)
        .with_interval(KEEPALIVE);
    let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&keepalive);
    let mut connection = Connection {
        local: stream.local_addr()?.ip(),
        peer: stream.peer_addr()?.ip(),
        session,
        stage,
        media: None,
        presentation: None,
        volume: Volume::default(),
    };
    let result = tokio::select! {
        result = connection.talk(stream) => result,
        () = shutdown.cancelled() => Ok(()),
    };
    connection.end_presentation().await;
    result
}

struct Connection {
    local: IpAddr,
    peer: IpAddr,
    session: Session,
    stage: Arc<dyn Stage>,
    media: Option<Media>,
    presentation: Option<Presentation>,
    volume: Volume,
}

impl Connection {
    async fn talk(&mut self, mut stream: TcpStream) -> Result<(), AirPlayError> {
        let mut buffer = BytesMut::new();
        let mut timeout = None;
        loop {
            while let Some(request) = rtsp::decode(&mut buffer)? {
                tracing::debug!(method = %request.method, path = %request.path, "AirPlay request");
                if request.path == "/feedback" {
                    timeout = Some(FEEDBACK_TIMEOUT);
                }
                let ports = if request.method == "SETUP" {
                    self.media().await?.ports
                } else {
                    Ports::default()
                };
                let (response, actions) = self.session.handle(&request, ports);
                let close = actions.contains(&Action::Close);
                // Acting first means nothing the sender sends next can be missed.
                for action in actions {
                    self.act(action).await?;
                }
                stream.write_all(&response.encode(&request)).await?;
                if close {
                    return Ok(());
                }
            }
            let stopped = self.presentation.as_ref().map(|p| p.stopped.clone());
            tokio::select! {
                read = stream.read_buf(&mut buffer) => if read? == 0 {
                    return Ok(());
                },
                () = async { match stopped {
                    Some(stopped) => stopped.cancelled().await,
                    None => pending().await,
                } } => {
                    tracing::info!("AirPlay playback was stopped here");
                    return Ok(());
                }
                () = async { match timeout {
                    Some(timeout) => tokio::time::sleep(timeout).await,
                    None => pending().await,
                } } => {
                    tracing::info!("AirPlay sender went silent");
                    return Ok(());
                }
            }
        }
    }

    /// The media sockets, opened when first needed.
    async fn media(&mut self) -> Result<&Media, AirPlayError> {
        let media = match self.media.take() {
            Some(media) => media,
            None => Media::open(self.local, self.peer).await?,
        };
        Ok(self.media.insert(media))
    }

    async fn act(&mut self, action: Action) -> Result<(), AirPlayError> {
        match action {
            Action::StartVideo(keys) => self.present(Some(keys)).await?,
            Action::StartAudio { config, mirroring } => {
                tracing::info!(codec = ?config.codec, mirroring, "AirPlay audio starts");
                self.command(Command::Start(Box::new(config))).await?;
                if !mirroring {
                    self.present(None).await?;
                }
            }
            Action::StopVideo => self.end_presentation().await,
            Action::StopAudio => {
                self.command(Command::Stop).await?;
                if self.presentation.as_ref().is_some_and(|p| !p.video) {
                    self.end_presentation().await;
                }
            }
            Action::TimingPort(port) => self.command(Command::TimingPort(port)).await?,
            Action::ControlPort(port) => self.command(Command::ControlPort(port)).await?,
            Action::Flush(sequence) => self.command(Command::Flush(sequence)).await?,
            Action::Update(update) => self.update(update).await,
            Action::Close => {}
        }
        Ok(())
    }

    async fn command(&mut self, command: Command) -> Result<(), AirPlayError> {
        let media = self.media().await?;
        let _ = media.commands.send(command).await;
        Ok(())
    }

    async fn update(&mut self, update: Update) {
        if let Update::Volume(volume) = update {
            self.volume = volume;
        }
        let Some(presentation) = &self.presentation else {
            return;
        };
        match update {
            Update::Volume(volume) => {
                let controls = &presentation.controls;
                controls.set_volume(volume.level(), volume.muted()).await;
            }
            Update::Track {
                title,
                artist,
                album,
            } => presentation.track.send_modify(|track| {
                track.title = title;
                track.artist = artist;
                track.album = album;
            }),
            Update::Artwork(image) => {
                presentation
                    .track
                    .send_modify(|track| track.artwork = image);
            }
        }
    }

    /// Take the screen, for mirroring or for the audio alone.
    async fn present(&mut self, video: Option<VideoKeys>) -> Result<(), AirPlayError> {
        let peer = self.peer;
        let media = self.media().await?;
        let (url, link, serve) = castunion_live::listen(video.as_ref().map(|_| Video {
            codec: "h264",
            key_frames_on_request: false,
        }))
        .await?;
        let mut tasks = JoinSet::new();
        tasks.spawn(serve);
        let output = media.output.clone();
        set_output(&output, Some(link.audio()));
        let track = link.now_playing();
        let has_video = video.is_some();
        if let Some(keys) = video {
            let receiver = VideoReceiver {
                listener: media.video.clone(),
                peer,
                clock: media.clock.clone(),
                stream: VideoStream::new(&keys),
                link,
            };
            tasks.spawn(async move {
                if let Err(error) = receiver.run().await {
                    tracing::warn!(%error, "AirPlay video failed");
                }
            });
        }

        let stopped = CancellationToken::new();
        let mut media = PlaybackMedia::new(
            "",
            vec![PlaybackStream::url(url, CONTENT_TYPE)],
            StreamType::Live,
        );
        media.title = Some("AirPlay".into());
        let guest = Guest {
            key: "airplay",
            app: Arc::new(GuestApp {
                stopped: stopped.clone(),
            }),
            media,
        };
        let controls = self
            .stage
            .present(guest)
            .await
            .ok_or(AirPlayError::Media("no player"))?;
        controls
            .set_volume(self.volume.level(), self.volume.muted())
            .await;
        self.presentation = Some(Presentation {
            video: has_video,
            stopped,
            controls,
            track,
            _tasks: tasks,
        });
        Ok(())
    }

    async fn end_presentation(&mut self) {
        let Some(presentation) = self.presentation.take() else {
            return;
        };
        if let Some(media) = &self.media {
            set_output(&media.output, None);
        }
        presentation.controls.exit().await;
    }
}

/// The time on the screen of one connection.
struct Presentation {
    video: bool,
    /// Set once something else took the screen or the user stopped playback.
    stopped: CancellationToken,
    controls: Arc<dyn PlaybackController>,
    track: Arc<watch::Sender<NowPlaying>>,
    /// Ended by dropping them.
    _tasks: JoinSet<()>,
}

/// What the hub sees in place of a Cast app.
struct GuestApp {
    stopped: CancellationToken,
}

#[async_trait]
impl AppSession for GuestApp {
    async fn resolve_media(
        &self,
        _ctx: &AppContext,
        _request: &LoadRequest,
    ) -> Result<PlaybackMedia, MediaResolveError> {
        Err(MediaResolveError::invalid_request("AIRPLAY_ONLY"))
    }

    async fn on_playback_update(&self, _ctx: &AppContext, state: PlaybackState) {
        if state.player_state == PlayerState::Idle && state.idle_reason.is_some() {
            self.stopped.cancel();
        }
    }

    async fn on_stop(&self, _ctx: &AppContext) {
        self.stopped.cancel();
    }
}

/// Where decoded audio goes, if anywhere at the moment.
type Output = Arc<Mutex<Option<AudioSender>>>;

fn set_output(output: &Output, sender: Option<AudioSender>) {
    *output.lock().unwrap_or_else(PoisonError::into_inner) = sender;
}

/// A connection's media sockets.
struct Media {
    ports: Ports,
    video: Arc<TcpListener>,
    clock: Arc<Clock>,
    commands: mpsc::Sender<Command>,
    output: Output,
    _tasks: JoinSet<()>,
}

enum Command {
    TimingPort(u16),
    ControlPort(u16),
    Start(Box<AudioConfig>),
    Stop,
    Flush(Option<u16>),
}

impl Media {
    async fn open(local: IpAddr, peer: IpAddr) -> Result<Self, AirPlayError> {
        let video = TcpListener::bind((local, 0)).await?;
        let audio = UdpSocket::bind((local, 0)).await?;
        let control = UdpSocket::bind((local, 0)).await?;
        let timing = UdpSocket::bind((local, 0)).await?;
        let ports = Ports {
            video: video.local_addr()?.port(),
            audio: audio.local_addr()?.port(),
            control: control.local_addr()?.port(),
            timing: timing.local_addr()?.port(),
        };
        let clock = Arc::new(Clock::new(Instant::now()));
        let output = Output::default();
        let (commands, queue) = mpsc::channel(16);
        let receiver = AudioReceiver {
            peer,
            audio,
            control,
            timing,
            timing_port: None,
            control_port: None,
            clock: clock.clone(),
            output: output.clone(),
            stream: None,
        };
        let mut tasks = JoinSet::new();
        tasks.spawn(receiver.run(queue));
        Ok(Self {
            ports,
            video: Arc::new(video),
            clock,
            commands,
            output,
            _tasks: tasks,
        })
    }
}

/// Runs the UDP sockets: audio, its control packets and the clock.
struct AudioReceiver {
    peer: IpAddr,
    audio: UdpSocket,
    control: UdpSocket,
    timing: UdpSocket,
    timing_port: Option<u16>,
    control_port: Option<u16>,
    clock: Arc<Clock>,
    output: Output,
    stream: Option<AudioStream>,
}

impl AudioReceiver {
    async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        let mut tick = tokio::time::interval(AUDIO_TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut clock_requests = 0;
        let mut next_clock_request = Instant::now();
        let (mut audio, mut control, mut timing) = ([0; 2048], [0; 2048], [0; 128]);
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(Command::TimingPort(port)) => {
                        self.timing_port = Some(port);
                        next_clock_request = Instant::now();
                    }
                    Some(Command::ControlPort(port)) => self.control_port = Some(port),
                    Some(Command::Start(config)) => self.stream = Some(AudioStream::new(*config)),
                    Some(Command::Stop) => self.stream = None,
                    Some(Command::Flush(sequence)) => if let Some(stream) = &mut self.stream {
                        stream.flush(sequence);
                    },
                    None => return,
                },
                Ok((len, from)) = self.audio.recv_from(&mut audio) => {
                    if let (true, Some(stream)) = (from.ip() == self.peer, &mut self.stream) {
                        stream.packet(&audio[..len], Instant::now());
                    }
                }
                Ok((len, from)) = self.control.recv_from(&mut control) => {
                    if from.ip() == self.peer {
                        self.on_control(&control[..len]);
                    }
                }
                Ok((len, from)) = self.timing.recv_from(&mut timing) => {
                    if from.ip() == self.peer {
                        self.clock.on_reply(&timing[..len], Instant::now());
                    }
                }
                _ = tick.tick() => {
                    let now = Instant::now();
                    if let (Some(port), true) = (self.timing_port, now >= next_clock_request) {
                        let to = SocketAddr::new(self.peer, port);
                        let _ = self.timing.send_to(&self.clock.request(now), to).await;
                        let settled = clock_requests >= QUICK_CLOCK_REQUESTS;
                        next_clock_request = now + CLOCK_INTERVALS[usize::from(settled)];
                        clock_requests += 1;
                    }
                    self.play(now).await;
                }
            }
        }
    }

    fn on_control(&mut self, packet: &[u8]) {
        let Some(stream) = &mut self.stream else {
            return;
        };
        let now = Instant::now();
        match parse_sync(packet) {
            // With no known clock offset, the packet itself marks the moment.
            Some((rtp, ntp)) => stream.sync(rtp, self.clock.to_local(ntp, now).unwrap_or(now)),
            None => stream.packet(packet, now),
        }
    }

    async fn play(&mut self, now: Instant) {
        let Some(stream) = &mut self.stream else {
            return;
        };
        let packets = stream.poll(now);
        if let Some(output) = &*self.output.lock().unwrap_or_else(PoisonError::into_inner) {
            for packet in packets {
                output.send(packet);
            }
        }
        let Some(port) = self.control_port else {
            return;
        };
        for (first, count) in stream.resend_requests(now) {
            tracing::debug!(first, count, "AirPlay audio lost");
            let to = SocketAddr::new(self.peer, port);
            let _ = self
                .control
                .send_to(&resend_request(first, count), to)
                .await;
        }
    }
}

/// Receives the mirrored screen over the connection the sender opens for it.
struct VideoReceiver {
    listener: Arc<TcpListener>,
    peer: IpAddr,
    clock: Arc<Clock>,
    stream: VideoStream,
    link: PlayerLink,
}

impl VideoReceiver {
    async fn run(mut self) -> Result<(), AirPlayError> {
        let mut connection = loop {
            let (connection, from) = self.listener.accept().await?;
            if from.ip() == self.peer {
                break connection;
            }
        };
        tracing::info!("AirPlay screen mirroring starts");
        let mut buffer = BytesMut::with_capacity(256 * 1024);
        let mut tick = tokio::time::interval(REPLAY_TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut open = true;
        loop {
            tokio::select! {
                read = connection.read_buf(&mut buffer), if open => {
                    open = read? != 0;
                    self.take_packets(&mut buffer).await?;
                }
                // A screen that does not change sends nothing, but a player may join.
                _ = tick.tick() => self.link.replay_if_requested().await,
            }
        }
    }

    async fn take_packets(&mut self, buffer: &mut BytesMut) -> Result<(), AirPlayError> {
        while let Some(header) = buffer.first_chunk::<HEADER_LEN>() {
            let header = Header::parse(header)?;
            if buffer.len() < HEADER_LEN + header.payload_len {
                buffer.reserve(HEADER_LEN + header.payload_len - buffer.len());
                return Ok(());
            }
            buffer.advance(HEADER_LEN);
            let payload = buffer.split_to(header.payload_len).to_vec();
            if let Some(picture) = self.stream.packet(header, payload) {
                let now = Instant::now();
                let taken = self.clock.to_local(picture.timestamp, now);
                let due = taken.unwrap_or(now) + MIRROR_DELAY;
                let packet = Packet::video(picture.data, picture.key_frame, due);
                self.link.send_reliable(packet).await;
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "fairplay"))]
mod tests {
    use bytes::Bytes;
    use castunion_live::{HEADER_LEN as LINK_HEADER_LEN, KIND_AUDIO, KIND_NOW_PLAYING, KIND_VIDEO};
    use plist::{Dictionary, Value};

    use super::*;
    use crate::clock::to_ntp;
    use crate::identity::dictionary;
    use crate::pairing::{digest_prefix, sender::Sender};
    use crate::session::plist_bytes;

    /// The first of the vectors in `castunion-playfair`.
    const KEY_MESSAGE: &str = "46504c590301030000000098008f1a9ca548fdd57560a52926ff399f2eb154d0a7a0fffc997f58e27e00499eb9f310110d019e550e328047aea54308ab71b647041406878af96e06cf74127ae35941dceb58931b5543b39903f9f76a376248ee52e3656b561e1c1a0106ec6608df0ab4f2df528e65db6d622d3892d5b49c6c025606a574f19ebea7d93500bdd69db23333f22edcb3ccf7a6acde7389f2facabfa61b0b50";
    const WRAPPED_KEY: &str = "46504c59010201000000003c000000006d44ba12b91f48e061eb230fc53abfa2000000108a1060465d51b808df112d08b604501f9e3ea29ce0902f3c43b81d5319d0575f78517e01";
    const MEDIA_KEY: &str = "0496a612172f41e0fd71912acc33fc54";
    const EVENT_TIMEOUT: Duration = Duration::from_secs(5);

    #[derive(Debug)]
    enum Event {
        Present(String),
        Volume(f64, bool),
        Exit,
    }

    #[derive(Clone)]
    struct FakeStage(mpsc::UnboundedSender<Event>);

    #[async_trait]
    impl Stage for FakeStage {
        async fn present(&self, guest: Guest) -> Option<Arc<dyn PlaybackController>> {
            let url = guest.media.streams[0].source.as_url()?;
            let _ = self.0.send(Event::Present(url.to_string()));
            Some(Arc::new(self.clone()))
        }
    }

    #[async_trait]
    impl PlaybackController for FakeStage {
        async fn load(&self, _media: PlaybackMedia) {}
        async fn play(&self) {}
        async fn pause(&self) {}
        async fn seek(&self, _position: f64) {}
        async fn stop(&self) {}
        async fn set_volume(&self, level: f64, muted: bool) {
            let _ = self.0.send(Event::Volume(level, muted));
        }
        async fn exit(&self) {
            let _ = self.0.send(Event::Exit);
        }
    }

    struct Phone {
        control: TcpStream,
        events: mpsc::UnboundedReceiver<Event>,
        shutdown: CancellationToken,
    }

    impl Phone {
        async fn connect() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
            let address = listener.local_addr().expect("address");
            let (sender, events) = mpsc::unbounded_channel();
            let shutdown = CancellationToken::new();
            let identity = Identity::new("TV", "id");
            let stage = Arc::new(FakeStage(sender));
            tokio::spawn(run(listener, identity, stage, shutdown.clone()));
            Self {
                control: TcpStream::connect(address).await.expect("connect"),
                events,
                shutdown,
            }
        }

        async fn request(&mut self, head: &str, body: &[u8]) -> Vec<u8> {
            self.request_with(head, "CSeq: 1", body).await
        }

        async fn request_with(&mut self, head: &str, header: &str, body: &[u8]) -> Vec<u8> {
            let head = format!(
                "{head} RTSP/1.0\r\n{header}\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            let request = [head.as_bytes(), body].concat();
            self.control.write_all(&request).await.expect("request");
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(self.control.read_u8().await.expect("reply"));
            }
            let head = String::from_utf8(head).expect("text");
            assert!(head.starts_with("RTSP/1.0 200 "), "{head}");
            let (_, len) = head.split_once("Content-Length: ").expect("length");
            let len = len
                .lines()
                .next()
                .unwrap_or_default()
                .parse()
                .expect("length");
            let mut body = vec![0; len];
            self.control.read_exact(&mut body).await.expect("body");
            body
        }

        async fn setup_stream(&mut self, stream: &[(&str, Value)]) -> Dictionary {
            let stream: Dictionary = stream
                .iter()
                .map(|(key, value)| ((*key).to_string(), value.clone()))
                .collect();
            let mut setup = Dictionary::new();
            setup.insert("streams".into(), Value::Array(vec![stream.into()]));
            let reply = self.request("SETUP rtsp://x/1", &plist_bytes(&setup)).await;
            let reply = dictionary(&reply).expect("plist");
            let streams = reply.get("streams").and_then(Value::as_array);
            streams.expect("streams")[0]
                .as_dictionary()
                .expect("stream")
                .clone()
        }

        async fn event(&mut self) -> Event {
            let event = tokio::time::timeout(EVENT_TIMEOUT, self.events.recv()).await;
            event.expect("in time").expect("event")
        }

        async fn player(&mut self) -> Player {
            let Event::Present(url) = self.event().await else {
                panic!("nothing presented");
            };
            assert!(matches!(self.event().await, Event::Volume(..)));
            Player::connect(&url).await
        }
    }

    struct Player(TcpStream);

    impl Player {
        async fn connect(url: &str) -> Self {
            let address = url
                .strip_prefix("tcp://")
                .and_then(|rest| rest.split_once('/'));
            let (address, token) = address.expect("url");
            let mut stream = TcpStream::connect(address).await.expect("player");
            let token = format!("{token}\n");
            stream.write_all(token.as_bytes()).await.expect("token");
            Self(stream)
        }

        /// The next packet of a kind, with the microseconds until it is due.
        async fn next(&mut self, kind: u8) -> (i64, Bytes) {
            let read = async {
                loop {
                    let mut header = [0; LINK_HEADER_LEN];
                    self.0.read_exact(&mut header).await.expect("header");
                    let len = u32::from_be_bytes(header[14..].try_into().expect("length"));
                    let mut payload = vec![0; len as usize];
                    self.0.read_exact(&mut payload).await.expect("payload");
                    if header[0] == kind {
                        let due = i64::from_be_bytes(header[2..10].try_into().expect("due"));
                        return (due, payload.into());
                    }
                }
            };
            tokio::time::timeout(EVENT_TIMEOUT, read)
                .await
                .expect("in time")
        }
    }

    fn port(stream: &Dictionary, name: &str) -> SocketAddr {
        let port = stream.get(name).and_then(Value::as_unsigned_integer);
        SocketAddr::from(([127, 0, 0, 1], port.expect("port") as u16))
    }

    /// Answers clock requests like a phone that has been up for a while.
    async fn phone_clock(socket: UdpSocket, started: Instant) {
        let mut packet = [0; 32];
        while let Ok((_, from)) = socket.recv_from(&mut packet).await {
            packet.copy_within(24..32, 8);
            let now = phone_time(started).to_be_bytes();
            packet[1] = 0xd3;
            packet[16..24].copy_from_slice(&now);
            packet[24..].copy_from_slice(&now);
            let _ = socket.send_to(&packet, from).await;
        }
    }

    fn phone_time(started: Instant) -> u64 {
        to_ntp(77_000_000_000_000 + started.elapsed().as_nanos() as i64)
    }

    #[tokio::test]
    async fn a_phone_mirrors_its_screen_with_sound() {
        use aes::cipher::{
            block_padding::NoPadding, BlockEncryptMut as _, KeyIvInit as _, StreamCipher as _,
        };

        let mut phone = Phone::connect().await;
        let receiver_key: [u8; 32] = phone
            .request("POST /pair-setup", &[0; 32])
            .await
            .try_into()
            .expect("key");
        let pairing = Sender::new();
        let reply = phone.request("POST /pair-verify", &pairing.first()).await;
        let (proof, secret) = pairing.second(receiver_key, &reply);
        phone.request("POST /pair-verify", &proof).await;
        let hello = b"FPLY\x03\x01\x01\0\0\0\0\x04\x02\0\x02\xbb";
        assert_eq!(phone.request("POST /fp-setup", hello).await.len(), 142);
        let message = hex::decode(KEY_MESSAGE).expect("hex");
        let reply = phone.request("POST /fp-setup", &message).await;
        assert_eq!(reply[12..], message[144..]);

        let started = Instant::now();
        let timing = UdpSocket::bind("127.0.0.1:0").await.expect("timing");
        let mut setup = Dictionary::new();
        let mut set = |key: &str, value: Value| setup.insert(key.into(), value);
        set("ekey", Value::Data(hex::decode(WRAPPED_KEY).expect("hex")));
        set("eiv", Value::Data(vec![5; 16]));
        set("isScreenMirroringSession", true.into());
        let timing_port = timing.local_addr().expect("address").port();
        set("timingPort", i64::from(timing_port).into());
        tokio::spawn(phone_clock(timing, started));
        phone
            .request("SETUP rtsp://x/1", &plist_bytes(&setup))
            .await;
        let key: [u8; 16] = hex::decode(MEDIA_KEY)
            .expect("hex")
            .try_into()
            .expect("key");
        let key = digest_prefix(&[&key, &secret]);

        // Sound is set up first, but only the screen brings up the player.
        let audio = phone
            .setup_stream(&[("type", 96.into()), ("ct", 8.into()), ("spf", 480.into())])
            .await;
        let video = phone
            .setup_stream(&[("type", 110.into()), ("streamConnectionID", (-3i64).into())])
            .await;
        let mut player = phone.player().await;
        // The clock needs a moment to settle.
        tokio::time::sleep(Duration::from_millis(100)).await;

        let mut screen = TcpStream::connect(port(&video, "dataPort"))
            .await
            .expect("video");
        let config = [1, 100, 0, 31, 0xff, 0xe1, 0, 1, 0x67, 1, 0, 1, 0x68];
        let mut picture = vec![0, 0, 0, 2, 0x65, 1];
        let mut cipher = VideoKeys::derive(&key, -3i64 as u64).cipher();
        cipher.apply_keystream(&mut picture);
        for packet in [
            crate::mirror::packet(1, 0, &config),
            crate::mirror::packet(0, phone_time(started), &picture),
        ] {
            screen.write_all(&packet).await.expect("video");
        }
        let (due, picture) = player.next(KIND_VIDEO).await;
        assert_eq!(
            picture[..],
            [0, 0, 0, 1, 0x67, 0, 0, 0, 1, 0x68, 0, 0, 0, 1, 0x65, 1]
        );
        assert!((50_000..=150_000).contains(&due), "due in {due} us");

        let sound = UdpSocket::bind("127.0.0.1:0").await.expect("audio");
        let mut sync = vec![0x90, 0xd4, 0, 7];
        sync.extend_from_slice(&1000u32.to_be_bytes());
        sync.extend_from_slice(&phone_time(started).to_be_bytes());
        sync.extend_from_slice(&1480u32.to_be_bytes());
        sound
            .send_to(&sync, port(&audio, "controlPort"))
            .await
            .expect("sync");
        let mut frame = [6; 20];
        cbc::Encryptor::<aes::Aes128>::new(&key.into(), &[5; 16].into())
            .encrypt_padded_mut::<NoPadding>(&mut frame[..16], 16)
            .expect("whole block");
        for _ in 0..3 {
            let packet = crate::audio::packet(1, 1000, &frame);
            sound
                .send_to(&packet, port(&audio, "dataPort"))
                .await
                .expect("audio");
        }
        let (due, frame) = player.next(KIND_AUDIO).await;
        assert_eq!(frame[..], [6; 20]);
        assert!((50_000..=150_000).contains(&due), "due in {due} us");

        phone.request("TEARDOWN rtsp://x/1", b"").await;
        assert!(matches!(phone.event().await, Event::Exit));
    }

    #[tokio::test]
    async fn music_shows_its_track_and_ends_with_the_connection() {
        let mut phone = Phone::connect().await;
        phone
            .request("ANNOUNCE rtsp://x/1", b"a=rtpmap:96 L16/44100/2\r\n")
            .await;
        phone
            .request_with(
                "SETUP rtsp://x/1",
                "Transport: RTP/AVP/UDP;control_port=9;timing_port=9",
                b"",
            )
            .await;
        let mut player = phone.player().await;
        phone
            .request_with(
                "SET_PARAMETER rtsp://x/1",
                "Content-Type: text/parameters",
                b"volume: -144\r\n",
            )
            .await;
        let Event::Volume(level, true) = phone.event().await else {
            panic!("not muted");
        };
        assert_eq!(level, 0.0);
        phone
            .request_with(
                "SET_PARAMETER rtsp://x/1",
                "Content-Type: application/x-dmap-tagged",
                b"minm\0\0\0\x04Song",
            )
            .await;
        loop {
            let (_, track) = player.next(KIND_NOW_PLAYING).await;
            if track[..] == br#"{"album":null,"artist":null,"title":"Song"}"#[..] {
                break;
            }
        }
        phone.shutdown.cancel();
        assert!(matches!(phone.event().await, Event::Exit));
    }
}
