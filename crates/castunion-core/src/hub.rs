//! The device hub: a single-task actor owning the transport registry,
//! subscriptions, receiver-0 platform state, and all app sessions.
//!
//! The hub task is a fast state machine: it owns all routing state and mutates
//! it without locks. Anything that can block — `resolve_media` and every app
//! callback (`on_message`, `on_sender_connected`, `on_playback_update`,
//! `on_stop`) — runs off the mailbox. `resolve_media` is spawned and its result
//! fed back internally; the other callbacks run on a per-session ordered task,
//! so a slow app never stalls Cast routing.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc;
use uuid::Uuid;

use castunion_cast::{namespace as ns, ConnectionHandle, ServerEvent};
use castunion_messages::{
    extract_request_id, ApplicationStatus, CastNamespace, ConnectionMessage, DeviceInfoResponse,
    GetDeviceInfoRequest, IdleReason, InvalidRequestResponse, LaunchErrorResponse, LaunchRequest,
    LoadFailedResponse, LoadRequest, MediaInvalidRequestResponse, MediaRequest,
    MultizoneGetStatusRequest, MultizoneStatusResponse, PlayerState, QueueItemIdsResponse,
    ReceiverRequest, ReceiverStatus, ReceiverStatusResponse, SetupRequest, SetupResponse, Volume,
};
use castunion_player_api::{Player, PlayerCommand, PlayerReport};
use castunion_proto::CastMessage;
use castunion_sdk::{
    AppContext, AppSession, LaunchCredentials, MediaResolveError, MessageDisposition,
    NoopSenderChannel, PlaybackController, PlaybackMedia, PlaybackState, PlayerCapabilities,
    ReceiverContext, SenderChannel,
};
use castunion_settings::PlayerSettings;

use crate::coordinator::{loading_media_info, media_info, Coordinator};
use crate::identity::DeviceIdentity;
use crate::proxy::{collect_routes, rewrite_streams, to_payload, SessionProxy};
use crate::registry::AppRegistry;
use castunion_player_api::ProxyRegistrar;

const RECEIVER_0: &str = "receiver-0";

/// A per-callback [`SenderChannel`] that writes custom-namespace app messages
/// directly to the relevant connection(s), never through the hub mailbox (which
/// is what awaits the app callback).
struct HubSender {
    transport_id: String,
    bound: Option<(ConnectionHandle, String)>,
    subscribers: Vec<ConnectionHandle>,
}

#[async_trait]
impl SenderChannel for HubSender {
    async fn send_custom(&self, namespace: &str, data: Value) {
        match &self.bound {
            Some((handle, sender_id)) => {
                let _ = handle
                    .send_json(&self.transport_id, sender_id, namespace, &data)
                    .await;
            }
            None => self.broadcast_custom(namespace, data).await,
        }
    }

    async fn broadcast_custom(&self, namespace: &str, data: Value) {
        for handle in &self.subscribers {
            let _ = handle
                .send_json(&self.transport_id, "*", namespace, &data)
                .await;
        }
    }
}

/// Routes app-driven playback back through the hub's canonical media state
/// machine instead of letting an app talk directly to a concrete player.
struct HubPlaybackController {
    tx: mpsc::Sender<HubEvent>,
    session_id: String,
}

#[async_trait]
impl PlaybackController for HubPlaybackController {
    async fn load(&self, media: PlaybackMedia) {
        let _ = self
            .tx
            .send(HubEvent::AppPlayback(AppPlaybackEvent {
                session_id: self.session_id.clone(),
                command: AppPlaybackCommand::Load(media),
            }))
            .await;
    }

    async fn play(&self) {
        self.send(AppPlaybackCommand::Play).await;
    }

    async fn pause(&self) {
        self.send(AppPlaybackCommand::Pause).await;
    }

    async fn seek(&self, position: f64) {
        self.send(AppPlaybackCommand::Seek(position)).await;
    }

    async fn stop(&self) {
        self.send(AppPlaybackCommand::Stop).await;
    }

    async fn set_volume(&self, level: f64, muted: bool) {
        self.send(AppPlaybackCommand::Volume { level, muted }).await;
    }

    async fn exit(&self) {
        self.send(AppPlaybackCommand::Exit).await;
    }
}

impl HubPlaybackController {
    async fn send(&self, command: AppPlaybackCommand) {
        let _ = self
            .tx
            .send(HubEvent::AppPlayback(AppPlaybackEvent {
                session_id: self.session_id.clone(),
                command,
            }))
            .await;
    }
}

/// An event driving the hub actor. Internal to the crate: external callers use
/// [`DeviceHubHandle`], so the internal `MediaResolved` feedback variant is
/// never part of the public API.
enum HubEvent {
    /// A transport event from the Cast TLS server.
    Server(ServerEvent),
    /// A player report from the player bridge.
    Report(PlayerReport),
    /// The result of an app's `resolve_media` (internal feedback).
    MediaResolved(MediaResolved),
    /// Playback initiated by an app-specific control channel.
    AppPlayback(AppPlaybackEvent),
    /// Open an app on the receiver's own initiative and create a pairing code.
    PairingCode {
        app_id: String,
        reply: tokio::sync::oneshot::Sender<Option<String>>,
    },
    /// Open an app on the receiver's own initiative, unless one is running.
    OpenIfIdle { app_id: String },
    /// Show media that arrived outside of Cast, replacing the running app.
    Present {
        guest: Guest,
        reply: tokio::sync::oneshot::Sender<Arc<dyn PlaybackController>>,
    },
    /// Stop all app sessions cleanly, then acknowledge (graceful shutdown).
    Shutdown(tokio::sync::oneshot::Sender<()>),
}

/// Media from a protocol other than Cast, such as AirPlay.
pub struct Guest {
    /// Short key of the protocol, for logs and data.
    pub key: &'static str,
    /// Hears about playback, and about being replaced or stopped.
    pub app: Arc<dyn AppSession>,
    /// What to play. The hub sets the session id.
    pub media: PlaybackMedia,
}

struct AppPlaybackEvent {
    session_id: String,
    command: AppPlaybackCommand,
}

enum AppPlaybackCommand {
    Load(PlaybackMedia),
    Play,
    Pause,
    Seek(f64),
    Stop,
    Volume { level: f64, muted: bool },
    Exit,
}

/// The (spawned) result of resolving media for one LOAD request.
struct MediaResolved {
    session_id: String,
    request_id: i64,
    connection_id: u64,
    sender_id: String,
    result: Result<PlaybackMedia, MediaResolveError>,
}

/// The device hub has shut down and no longer accepts events.
#[derive(Debug, thiserror::Error)]
#[error("device hub is closed")]
pub struct HubClosed;

/// A cheap, cloneable handle for feeding the [`DeviceHub`] typed events.
///
/// This is the only way external code drives the hub, so internal scheduling
/// details (media-resolution feedback, per-session jobs) stay private.
#[derive(Clone)]
pub struct DeviceHubHandle {
    tx: mpsc::Sender<HubEvent>,
}

impl DeviceHubHandle {
    /// Deliver a Cast transport event (connect, message, disconnect).
    ///
    /// # Errors
    /// Returns [`HubClosed`] if the hub has stopped.
    pub async fn send_server_event(&self, event: ServerEvent) -> Result<(), HubClosed> {
        self.tx
            .send(HubEvent::Server(event))
            .await
            .map_err(|_| HubClosed)
    }

    /// Deliver a player player report.
    ///
    /// # Errors
    /// Returns [`HubClosed`] if the hub has stopped.
    pub async fn send_player_report(&self, report: PlayerReport) -> Result<(), HubClosed> {
        self.tx
            .send(HubEvent::Report(report))
            .await
            .map_err(|_| HubClosed)
    }

    /// Launch `app_id` without a sender, so already linked remotes can reach it.
    /// Does nothing if any app is running.
    ///
    /// # Errors
    /// Returns [`HubClosed`] if the hub has stopped.
    pub async fn open_if_idle(&self, app_id: &str) -> Result<(), HubClosed> {
        self.tx
            .send(HubEvent::OpenIfIdle {
                app_id: app_id.to_string(),
            })
            .await
            .map_err(|_| HubClosed)
    }

    /// Play media from another protocol in place of the running app. Cast senders do
    /// not see it, but one that launches an app takes the screen back.
    ///
    /// Returns the controls for the new session.
    ///
    /// # Errors
    /// Returns [`HubClosed`] if the hub has stopped.
    pub async fn present(&self, guest: Guest) -> Result<Arc<dyn PlaybackController>, HubClosed> {
        let (reply, controls) = tokio::sync::oneshot::channel();
        self.tx
            .send(HubEvent::Present { guest, reply })
            .await
            .map_err(|_| HubClosed)?;
        controls.await.map_err(|_| HubClosed)
    }

    /// Create a pairing code for `app_id`, launching the app if it is not
    /// running (which replaces another running app, as a sender's LAUNCH does).
    ///
    /// `None` if the app cannot be launched or offers no code.
    pub async fn pairing_code(&self, app_id: &str) -> Option<String> {
        let (reply, code) = tokio::sync::oneshot::channel();
        self.tx
            .send(HubEvent::PairingCode {
                app_id: app_id.to_string(),
                reply,
            })
            .await
            .ok()?;
        code.await.ok().flatten()
    }

    /// Stop all app sessions cleanly and wait for the hub to acknowledge.
    ///
    /// Returns once teardown completes or the hub has already stopped.
    pub async fn shutdown(&self) {
        let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
        if self.tx.send(HubEvent::Shutdown(ack_tx)).await.is_ok() {
            let _ = ack_rx.await;
        }
    }
}

/// A unit of app-callback work run on a session's dedicated, ordered task so a
/// slow app (HTTP auth, token exchange, ...) never blocks the hub mailbox. Jobs
/// for one session run in the order the hub enqueues them.
enum AppJob {
    /// A sender connected to the app transport.
    SenderConnected { ctx: AppContext, sender_id: String },
    /// A sender left the app transport.
    SenderDisconnected { ctx: AppContext },
    /// A custom-namespace message arrived.
    Message {
        ctx: AppContext,
        namespace: String,
        data: Value,
    },
    /// Canonical playback state changed.
    PlaybackUpdate {
        ctx: AppContext,
        state: PlaybackState,
    },
    /// The session is being torn down (final job).
    Stop { ctx: AppContext },
}

/// Drive one app session's callbacks in order, off the hub mailbox.
async fn run_app_session(app: Arc<dyn AppSession>, mut jobs: mpsc::Receiver<AppJob>) {
    while let Some(job) = jobs.recv().await {
        match job {
            AppJob::SenderConnected { ctx, sender_id } => {
                app.on_sender_connected(&ctx, &sender_id).await;
            }
            AppJob::SenderDisconnected { ctx } => app.on_sender_disconnected(&ctx).await,
            AppJob::Message {
                ctx,
                namespace,
                data,
            } => {
                if app.on_message(&ctx, &namespace, &data).await == MessageDisposition::Unhandled {
                    tracing::debug!(namespace = %namespace, "app left message unhandled");
                }
            }
            AppJob::PlaybackUpdate { ctx, state } => app.on_playback_update(&ctx, state).await,
            AppJob::Stop { ctx } => {
                app.on_stop(&ctx).await;
                break;
            }
        }
    }
}

/// A running app session registered as a Cast transport (id == transport id).
struct Session {
    app_id: String,
    app_key: String,
    display_name: String,
    icon_url: Option<String>,
    status_text: String,
    namespaces: Vec<String>,
    app: Arc<dyn AppSession>,
    ctx: AppContext,
    coordinator: Coordinator,
    /// Ordered mailbox for this session's app callbacks (run off the hub task).
    jobs: mpsc::Sender<AppJob>,
    /// Whether a Cast sender uses this session, rather than the hub alone.
    requested: bool,
    /// Whether senders were last told about this session.
    listed: bool,
    /// Not a Cast app at all, so never listed.
    guest: bool,
}

impl Session {
    /// Senders show a listed app in place of the receiver's name, so one that was
    /// opened in the background or left behind idle is kept from them.
    fn in_use(&self) -> bool {
        !self.guest && (self.requested || self.coordinator.player_state != PlayerState::Idle)
    }
}

/// Construction parameters for the hub.
pub struct HubConfig {
    /// Device identity.
    pub identity: DeviceIdentity,
    /// App registry.
    pub registry: AppRegistry,
    /// Player commands sink (the player bridge).
    pub player: Arc<dyn Player>,
    /// Session proxy registration (the player bridge).
    pub proxy: Arc<dyn ProxyRegistrar>,
    /// Shared HTTP client for apps and the license/manifest proxy.
    pub http: reqwest::Client,
    /// Base data directory.
    pub data_dir: PathBuf,
    /// Initial receiver volume.
    pub volume: Volume,
    /// User-Agent placed in each app session's `ReceiverContext`.
    pub user_agent: String,
    /// `CAST-DEVICE-CAPABILITIES` header value for app sessions.
    pub cast_device_capabilities: String,
    /// Capabilities of the player bound to this receiver.
    pub capabilities: PlayerCapabilities,
    /// Live settings scoped to the player bound to this receiver.
    pub player_settings: PlayerSettings,
}

/// The device hub actor.
pub struct DeviceHub {
    identity: DeviceIdentity,
    registry: AppRegistry,
    player: Arc<dyn Player>,
    proxy: Arc<dyn ProxyRegistrar>,
    http: reqwest::Client,
    data_dir: PathBuf,
    volume: Volume,
    user_agent: String,
    cast_device_capabilities: String,
    capabilities: PlayerCapabilities,
    player_settings: PlayerSettings,
    connections: HashMap<u64, ConnectionHandle>,
    /// Open virtual connections as `(connection, sender, transport id)`. One
    /// sender id may hold several, e.g. to `receiver-0` and the running app.
    subscriptions: HashSet<(u64, String, String)>,
    /// session id (== transport id) -> session.
    sessions: HashMap<String, Session>,
    /// App id reopened in the background whenever nothing else runs.
    background_app: Option<String>,
    self_tx: mpsc::Sender<HubEvent>,
    events: Option<mpsc::Receiver<HubEvent>>,
}

impl DeviceHub {
    /// Build a hub. Feed it with [`handle`](Self::handle) and drive it with
    /// [`run`](Self::run).
    #[must_use]
    pub fn new(config: HubConfig) -> Self {
        let (tx, rx) = mpsc::channel(128);
        Self {
            identity: config.identity,
            registry: config.registry,
            player: config.player,
            proxy: config.proxy,
            http: config.http,
            data_dir: config.data_dir,
            volume: config.volume,
            user_agent: config.user_agent,
            cast_device_capabilities: config.cast_device_capabilities,
            capabilities: config.capabilities,
            player_settings: config.player_settings,
            connections: HashMap::new(),
            subscriptions: HashSet::new(),
            sessions: HashMap::new(),
            background_app: None,
            self_tx: tx,
            events: Some(rx),
        }
    }

    /// A handle for feeding the hub Cast transport events and player reports.
    #[must_use]
    pub fn handle(&self) -> DeviceHubHandle {
        DeviceHubHandle {
            tx: self.self_tx.clone(),
        }
    }

    /// Run the hub until it is shut down or the event channel closes.
    ///
    /// A [`DeviceHubHandle::shutdown`] tears down every session and then stops
    /// the loop, so the task completes and can be awaited during shutdown.
    pub async fn run(mut self) {
        let mut events = self.events.take().expect("run called once");
        while let Some(event) = events.recv().await {
            let stop = matches!(event, HubEvent::Shutdown(_));
            self.dispatch(event).await;
            if stop {
                break;
            }
        }
    }

    async fn dispatch(&mut self, event: HubEvent) {
        match event {
            HubEvent::Server(ServerEvent::Connected(handle)) => {
                self.connections.insert(handle.id(), handle);
            }
            HubEvent::Server(ServerEvent::Disconnected { id, .. }) => {
                self.connections.remove(&id);
                let (gone, kept) = std::mem::take(&mut self.subscriptions)
                    .into_iter()
                    .partition(|(conn, _, _)| *conn == id);
                self.subscriptions = kept;
                let gone: HashSet<(u64, String, String)> = gone;
                for (_, _, transport) in gone {
                    self.on_sender_left(&transport).await;
                }
            }
            HubEvent::Server(ServerEvent::Message { handle, message }) => {
                self.on_message(&handle, message).await;
            }
            HubEvent::Report(report) => self.on_report(report).await,
            HubEvent::MediaResolved(resolved) => self.on_media_resolved(resolved).await,
            HubEvent::AppPlayback(event) => self.on_app_playback(event).await,
            HubEvent::PairingCode { app_id, reply } => self.on_pairing_code(&app_id, reply).await,
            HubEvent::OpenIfIdle { app_id } => self.on_open_if_idle(&app_id).await,
            HubEvent::Present { guest, reply } => {
                let _ = reply.send(self.on_present(guest).await);
            }
            HubEvent::Shutdown(ack) => {
                for session_id in self.sessions.keys().cloned().collect::<Vec<_>>() {
                    self.stop_session(&session_id).await;
                }
                let _ = ack.send(());
            }
        }
    }

    async fn on_message(&mut self, handle: &ConnectionHandle, message: CastMessage) {
        let destination = message.destination_id.clone();
        if destination == RECEIVER_0 {
            self.handle_platform(handle, message).await;
        } else if self.sessions.contains_key(&destination) {
            self.handle_session_message(handle, message).await;
        } else {
            tracing::debug!(dest = %destination, "message for unknown transport");
        }
    }

    // -- receiver-0 platform ------------------------------------------------

    async fn handle_platform(&mut self, handle: &ConnectionHandle, message: CastMessage) {
        let Some(payload) = parse_payload(&message) else {
            return;
        };
        let conn_id = handle.id();
        let source = message.source_id.clone();
        match message.namespace.as_str() {
            ns::CONNECTION => match serde_json::from_value::<ConnectionMessage>(payload) {
                Ok(ConnectionMessage::Connect(_)) => {
                    self.subscriptions
                        .insert((conn_id, source, RECEIVER_0.to_string()));
                }
                _ => {
                    self.subscriptions
                        .remove(&(conn_id, source, RECEIVER_0.to_string()));
                }
            },
            ns::RECEIVER => self.handle_receiver(conn_id, &source, payload).await,
            ns::DISCOVERY => {
                if let Ok(request) = serde_json::from_value::<GetDeviceInfoRequest>(payload) {
                    let response = DeviceInfoResponse::new(
                        request.request_id,
                        self.identity.device_id.clone(),
                        self.identity.device_model.clone(),
                        self.identity.friendly_name.clone(),
                    );
                    self.send_to(conn_id, RECEIVER_0, &source, ns::DISCOVERY, &response)
                        .await;
                }
            }
            ns::MULTIZONE => {
                if let Ok(request) = serde_json::from_value::<MultizoneGetStatusRequest>(payload) {
                    let response = MultizoneStatusResponse::empty(request.request_id);
                    self.send_to(conn_id, RECEIVER_0, &source, ns::MULTIZONE, &response)
                        .await;
                }
            }
            ns::SETUP => {
                if let Ok(request) = serde_json::from_value::<SetupRequest>(payload) {
                    let response = SetupResponse::ok(
                        request.request_id,
                        self.identity.friendly_name.clone(),
                        self.identity.ssdp_udn.clone(),
                    );
                    self.send_to(conn_id, RECEIVER_0, &source, ns::SETUP, &response)
                        .await;
                }
            }
            other => tracing::warn!(namespace = %other, "unhandled platform namespace"),
        }
    }

    async fn handle_receiver(&mut self, conn_id: u64, source: &str, payload: serde_json::Value) {
        let request = match serde_json::from_value::<ReceiverRequest>(payload.clone()) {
            Ok(request) => request,
            Err(_) => {
                let response = InvalidRequestResponse::new(
                    extract_request_id(&payload),
                    "Invalid receiver request",
                );
                self.send_to(conn_id, RECEIVER_0, source, ns::RECEIVER, &response)
                    .await;
                return;
            }
        };

        match request {
            ReceiverRequest::GetStatus(r) => {
                let response = self.receiver_status(r.request_id);
                self.send_to(conn_id, RECEIVER_0, source, ns::RECEIVER, &response)
                    .await;
            }
            ReceiverRequest::GetAppAvailability(r) => {
                let response =
                    castunion_messages::AppAvailabilityResponse::available(r.request_id, &r.app_id);
                self.send_to(conn_id, RECEIVER_0, source, ns::RECEIVER, &response)
                    .await;
            }
            ReceiverRequest::Launch(r) => self.handle_launch(conn_id, source, r).await,
            ReceiverRequest::Stop(r) => {
                self.stop_session(&r.session_id).await;
                let response = self.receiver_status(r.request_id);
                self.broadcast(RECEIVER_0, ns::RECEIVER, &response).await;
                self.reopen_background_app().await;
            }
            ReceiverRequest::SetVolume(r) => {
                self.volume.apply_update(&r.volume);
                let response = self.receiver_status(r.request_id);
                self.broadcast(RECEIVER_0, ns::RECEIVER, &response).await;
                for session_id in self.sessions.keys() {
                    self.send_player_volume(session_id).await;
                }
            }
        }
    }

    async fn on_open_if_idle(&mut self, app_id: &str) {
        self.background_app = Some(app_id.to_string());
        self.reopen_background_app().await;
    }

    async fn reopen_background_app(&mut self) {
        if !self.sessions.is_empty() {
            return;
        }
        let Some(app_id) = self.background_app.clone() else {
            return;
        };
        if let Err(reason) = self
            .launch_app(&app_id, LaunchCredentials::default(), None)
            .await
        {
            tracing::warn!(%app_id, reason, "cannot open app");
        }
    }

    /// Tell senders when a background app came into use or fell idle again.
    async fn update_listing(&mut self, session_id: &str) {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return;
        };
        let in_use = session.in_use();
        if session.listed == in_use {
            return;
        }
        session.listed = in_use;
        let status = self.receiver_status(0);
        self.broadcast(RECEIVER_0, ns::RECEIVER, &status).await;
    }

    /// A sender closed its connection to `transport`.
    async fn on_sender_left(&mut self, transport: &str) {
        if let Some(session) = self.sessions.get(transport) {
            let ctx = self.callback_context(session, None);
            let _ = session.jobs.send(AppJob::SenderDisconnected { ctx }).await;
        }
        if self.subscriptions.iter().any(|(_, _, t)| t == transport) {
            return;
        }
        let Some(session) = self.sessions.get_mut(transport) else {
            return;
        };
        session.requested = false;
        self.update_listing(transport).await;
    }

    async fn on_pairing_code(
        &mut self,
        app_id: &str,
        reply: tokio::sync::oneshot::Sender<Option<String>>,
    ) {
        if let Err(reason) = self
            .launch_app(app_id, LaunchCredentials::default(), None)
            .await
        {
            tracing::warn!(%app_id, reason, "cannot open app for pairing");
            let _ = reply.send(None);
            return;
        }
        // A phone linked by the code expects to find the app open.
        self.background_app = Some(app_id.to_string());
        let Some(session) = self.sessions.values().find(|s| s.app_id == app_id) else {
            let _ = reply.send(None);
            return;
        };
        // Off the mailbox: creating a code needs the app's backend.
        let app = session.app.clone();
        let ctx = session.ctx.clone();
        tokio::spawn(async move {
            let _ = reply.send(app.pairing_code(&ctx).await);
        });
    }

    async fn handle_launch(&mut self, conn_id: u64, source: &str, request: LaunchRequest) {
        tracing::info!(
            app_id = %request.app_id,
            request_id = request.request_id,
            "LAUNCH request"
        );
        let (credentials, credentials_type) = request.resolved_credentials();
        let credentials = LaunchCredentials {
            credentials,
            credentials_type,
        };
        if let Err(reason) = self
            .launch_app(&request.app_id, credentials, Some(request.request_id))
            .await
        {
            let response = LaunchErrorResponse::new(request.request_id, reason);
            self.send_to(conn_id, RECEIVER_0, source, ns::RECEIVER, &response)
                .await;
        }
    }

    /// Launch `app_id`, or join it if it is already running, and broadcast the
    /// resulting status. The error is the reason reported to a sender.
    ///
    /// Without a sender's `request_id` the app opens in the background.
    async fn launch_app(
        &mut self,
        app_id: &str,
        credentials: LaunchCredentials,
        request_id: Option<i64>,
    ) -> Result<(), &'static str> {
        let Some(registered) = self.registry.get(app_id) else {
            tracing::warn!(%app_id, "LAUNCH_ERROR: app not registered");
            return Err("Application not available");
        };
        let manifest = &registered.manifest;
        let settings = match self.player_settings.reader(manifest.app_key).await {
            Ok(settings) => settings,
            Err(error) => {
                tracing::warn!(
                    %error,
                    %app_id,
                    app_key = %manifest.app_key,
                    "LAUNCH_ERROR: app settings unavailable"
                );
                return Err("Application launch failed");
            }
        };

        // Like a Chromecast, re-launching the running app joins it instead of
        // restarting it, so a reconnecting sender resumes the same session.
        if let Some(session) = self.sessions.values_mut().find(|s| s.app_id == app_id) {
            let Some(request_id) = request_id else {
                return Ok(());
            };
            tracing::info!(%app_id, "app already running; joining session");
            session.requested = true;
            session.listed = true;
            let response = self.receiver_status(request_id);
            self.broadcast(RECEIVER_0, ns::RECEIVER, &response).await;
            return Ok(());
        }

        // LAUNCH replaces the current app: stop existing sessions first.
        self.stop_all_sessions().await;

        let session_id = Uuid::new_v4().to_string();
        let app_key = manifest.app_key;
        let data_dir = self.data_dir.join("apps").join(app_key);
        let _ = std::fs::create_dir_all(&data_dir);
        let ctx = self
            .session_context(&session_id, app_id, data_dir)
            .with_settings(settings);

        let app: Arc<dyn AppSession> = match registered.provider.launch(&ctx, credentials).await {
            Ok(session) => {
                tracing::info!(
                    %app_id,
                    app_key = %app_key,
                    session_id = %session_id,
                    "app launched"
                );
                session
            }
            Err(error) => {
                tracing::warn!(%error, %app_id, "app launch failed");
                return Err("Application launch failed");
            }
        };

        let mut namespaces: Vec<String> = manifest
            .namespaces
            .iter()
            .filter(|name| **name != ns::MEDIA)
            .map(|name| (*name).to_string())
            .collect();
        namespaces.sort();
        namespaces.push(ns::MEDIA.to_string());

        // Per-session callback task: app callbacks run here, in order, so a slow
        // app never blocks the hub mailbox.
        let (jobs_tx, jobs_rx) = mpsc::channel(32);
        tokio::spawn(run_app_session(app.clone(), jobs_rx));

        let session = Session {
            app_id: app_id.to_string(),
            app_key: app_key.to_string(),
            display_name: manifest.display_name.to_string(),
            icon_url: manifest.icon_url.map(str::to_string),
            status_text: manifest.display_name.to_string(),
            namespaces,
            app,
            ctx,
            // Stream volume is relative to the device volume, so it starts at full.
            coordinator: Coordinator::new(Volume {
                level: 1.0,
                muted: false,
                ..self.volume.clone()
            }),
            jobs: jobs_tx,
            requested: request_id.is_some(),
            listed: request_id.is_some(),
            guest: false,
        };
        self.sessions.insert(session_id, session);

        if let Some(request_id) = request_id {
            let response = self.receiver_status(request_id);
            self.broadcast(RECEIVER_0, ns::RECEIVER, &response).await;
        }
        Ok(())
    }

    /// Start a session for media from another protocol.
    async fn on_present(&mut self, guest: Guest) -> Arc<dyn PlaybackController> {
        self.stop_all_sessions().await;
        let session_id = Uuid::new_v4().to_string();
        let data_dir = self.data_dir.join("apps").join(guest.key);
        let ctx = self.session_context(&session_id, guest.key, data_dir);
        let controller = ctx.playback_controller();
        let (jobs_tx, jobs_rx) = mpsc::channel(32);
        tokio::spawn(run_app_session(guest.app.clone(), jobs_rx));
        let session = Session {
            app_id: guest.key.to_string(),
            app_key: guest.key.to_string(),
            display_name: guest.key.to_string(),
            icon_url: None,
            status_text: String::new(),
            namespaces: Vec::new(),
            app: guest.app,
            ctx,
            coordinator: Coordinator::new(Volume {
                level: 1.0,
                muted: false,
                ..self.volume.clone()
            }),
            jobs: jobs_tx,
            requested: false,
            listed: false,
            guest: true,
        };
        self.sessions.insert(session_id.clone(), session);
        self.start_resolved_media(&session_id, 0, guest.media).await;
        controller
    }

    /// The stored session context carries only data and a no-op sender; the hub
    /// builds a fresh, sender-bound context per callback that can send.
    fn session_context(&self, session_id: &str, app_id: &str, data_dir: PathBuf) -> AppContext {
        AppContext::new(
            session_id,
            session_id,
            app_id,
            self.http.clone(),
            ReceiverContext {
                friendly_name: self.identity.friendly_name.clone(),
                device_model: self.identity.device_model.clone(),
                device_id: self.identity.device_id.clone(),
                data_dir,
                user_agent: self.user_agent.clone(),
                cast_device_capabilities: self.cast_device_capabilities.clone(),
                capabilities: self.capabilities.clone(),
            },
            Arc::new(NoopSenderChannel),
        )
        .with_playback_controller(Arc::new(HubPlaybackController {
            tx: self.self_tx.clone(),
            session_id: session_id.to_string(),
        }))
    }

    async fn stop_all_sessions(&mut self) {
        let listed = self.sessions.values().any(|session| session.listed);
        for session_id in self.sessions.keys().cloned().collect::<Vec<_>>() {
            self.stop_session(&session_id).await;
        }
        // Senders must see the old app gone before the new one appears: Chrome
        // otherwise drops the session it has just launched.
        if listed {
            let status = self.receiver_status(0);
            self.broadcast(RECEIVER_0, ns::RECEIVER, &status).await;
        }
    }

    async fn stop_session(&mut self, session_id: &str) {
        let Some(session) = self.sessions.remove(session_id) else {
            return;
        };
        tracing::info!(session_id = %session_id, app_key = %session.app_key, "stopping session");
        if session.coordinator.playback_media.is_some() {
            self.player
                .send(PlayerCommand::Stop {
                    session_id: session_id.to_string(),
                })
                .await;
        }
        self.unregister_proxies(session_id);
        // Build the teardown context while this session's subscribers are still
        // registered, so on_stop can broadcast a final message. Enqueue it as the
        // session's final job; dropping `session` then closes its task once the
        // job has drained.
        let ctx = self.callback_context(&session, None);
        let _ = session.jobs.send(AppJob::Stop { ctx }).await;
        self.subscriptions
            .retain(|(_, _, transport)| transport != session_id);
    }

    fn receiver_status(&self, request_id: i64) -> ReceiverStatusResponse {
        let applications: Vec<ApplicationStatus> = self
            .sessions
            .iter()
            .filter(|(_, session)| session.listed)
            .map(|(session_id, session)| {
                let sender_connected = self
                    .subscriptions
                    .iter()
                    .any(|(_, _, transport)| transport == session_id);
                ApplicationStatus {
                    app_id: session.app_id.clone(),
                    display_name: session.display_name.clone(),
                    session_id: session_id.clone(),
                    transport_id: session_id.clone(),
                    status_text: session.status_text.clone(),
                    namespaces: session
                        .namespaces
                        .iter()
                        .map(|name| CastNamespace { name: name.clone() })
                        .collect(),
                    is_idle_screen: false,
                    app_type: Some("WEB".to_string()),
                    icon_url: session.icon_url.clone(),
                    launched_from_cloud: Some(false),
                    sender_connected: Some(sender_connected),
                    universal_app_id: Some(session.app_id.clone()),
                }
            })
            .collect();
        ReceiverStatusResponse::new(
            request_id,
            ReceiverStatus {
                applications,
                volume: self.volume.clone(),
                is_active_input: Some(true),
                is_stand_by: Some(false),
            },
        )
    }

    // -- app session transports --------------------------------------------

    async fn handle_session_message(&mut self, handle: &ConnectionHandle, message: CastMessage) {
        let Some(payload) = parse_payload(&message) else {
            return;
        };
        let conn_id = handle.id();
        let transport = message.destination_id.clone();
        let source = message.source_id.clone();

        match message.namespace.as_str() {
            ns::CONNECTION => match serde_json::from_value::<ConnectionMessage>(payload) {
                Ok(ConnectionMessage::Connect(_)) => {
                    self.subscriptions
                        .insert((conn_id, source.clone(), transport.clone()));
                    if let Some(session) = self.sessions.get_mut(&transport) {
                        session.requested = true;
                    }
                    self.update_listing(&transport).await;
                    let (ctx, response, jobs) = match self.sessions.get(&transport) {
                        Some(session) => (
                            self.callback_context(session, Some((conn_id, source.clone()))),
                            session.coordinator.status_response(0),
                            session.jobs.clone(),
                        ),
                        None => return,
                    };
                    self.send_to(conn_id, &transport, &source, ns::MEDIA, &response)
                        .await;
                    let _ = jobs
                        .send(AppJob::SenderConnected {
                            ctx,
                            sender_id: source,
                        })
                        .await;
                }
                _ => {
                    let subscription = (conn_id, source, transport);
                    self.subscriptions.remove(&subscription);
                    self.on_sender_left(&subscription.2).await;
                }
            },
            ns::MEDIA => {
                self.handle_media(conn_id, &transport, &source, payload)
                    .await
            }
            other => {
                let (ctx, jobs) = match self.sessions.get(&transport) {
                    Some(session) => (
                        self.callback_context(session, Some((conn_id, source.clone()))),
                        session.jobs.clone(),
                    ),
                    None => return,
                };
                let _ = jobs
                    .send(AppJob::Message {
                        ctx,
                        namespace: other.to_string(),
                        data: payload,
                    })
                    .await;
            }
        }
    }

    async fn handle_media(
        &mut self,
        conn_id: u64,
        transport: &str,
        source: &str,
        payload: serde_json::Value,
    ) {
        let request = match serde_json::from_value::<MediaRequest>(payload.clone()) {
            Ok(request) => request,
            Err(_) => {
                let response = MediaInvalidRequestResponse::new(
                    extract_request_id(&payload),
                    "Invalid media request",
                );
                self.send_to(conn_id, transport, source, ns::MEDIA, &response)
                    .await;
                return;
            }
        };

        match request {
            MediaRequest::Load(load) => self.media_load(conn_id, transport, source, load).await,
            MediaRequest::Play(r) => {
                tracing::debug!(session_id = %transport, request_id = r.request_id, "PLAY");
                self.play(transport, r.request_id).await;
            }
            MediaRequest::Pause(r) => {
                tracing::debug!(session_id = %transport, request_id = r.request_id, "PAUSE");
                self.pause(transport, r.request_id).await;
            }
            MediaRequest::Seek(r) => {
                let position = r.current_time;
                tracing::debug!(session_id = %transport, request_id = r.request_id, position, "SEEK");
                self.seek(transport, r.request_id, position).await;
            }
            MediaRequest::Stop(r) => {
                tracing::debug!(session_id = %transport, request_id = r.request_id, "STOP");
                self.stop_playback(transport, r.request_id).await;
            }
            MediaRequest::SetVolume(r) => {
                self.transition(transport, r.request_id, |coordinator| {
                    coordinator.volume.apply_update(&r.volume);
                })
                .await;
                self.send_player_volume(transport).await;
                self.notify_app(transport).await;
            }
            MediaRequest::GetStatus(r) => {
                if let Some(session) = self.sessions.get(transport) {
                    let response = session.coordinator.status_response(r.request_id);
                    self.send_to(conn_id, transport, source, ns::MEDIA, &response)
                        .await;
                }
            }
            MediaRequest::QueueGetItemIds(r) => {
                let item_ids = match self.sessions.get(transport) {
                    Some(session)
                        if session.coordinator.current_media.is_some()
                            && session.coordinator.player_state != PlayerState::Idle =>
                    {
                        vec![session.coordinator.media_session_id]
                    }
                    _ => Vec::new(),
                };
                let response = QueueItemIdsResponse::new(r.request_id, item_ids);
                self.send_to(conn_id, transport, source, ns::MEDIA, &response)
                    .await;
            }
            MediaRequest::QueueLoad(r) => {
                let response =
                    castunion_messages::MediaStatusResponse::new(r.request_id, Vec::new());
                self.send_to(conn_id, transport, source, ns::MEDIA, &response)
                    .await;
            }
        }
    }

    /// Send the player its effective volume: device volume times stream volume.
    async fn send_player_volume(&self, session_id: &str) {
        let Some(session) = self.sessions.get(session_id) else {
            return;
        };
        let stream = &session.coordinator.volume;
        self.player
            .send(PlayerCommand::Volume {
                session_id: session_id.to_string(),
                level: self.volume.level * stream.level,
                muted: self.volume.muted || stream.muted,
            })
            .await;
    }

    /// Apply a coordinator mutation and broadcast the resulting status. The
    /// caller then drives the player and notifies the app.
    async fn transition(
        &mut self,
        transport: &str,
        request_id: i64,
        mutate: impl FnOnce(&mut Coordinator),
    ) {
        let response = match self.sessions.get_mut(transport) {
            Some(session) => {
                mutate(&mut session.coordinator);
                session.coordinator.status_response(request_id)
            }
            None => return,
        };
        self.broadcast(transport, ns::MEDIA, &response).await;
    }

    async fn play(&mut self, session_id: &str, request_id: i64) {
        self.transition(session_id, request_id, |coordinator| {
            coordinator.player_state = PlayerState::Playing;
            coordinator.idle_reason = None;
        })
        .await;
        self.player
            .send(PlayerCommand::Play {
                session_id: session_id.to_string(),
            })
            .await;
        self.notify_app(session_id).await;
    }

    async fn pause(&mut self, session_id: &str, request_id: i64) {
        self.transition(session_id, request_id, |coordinator| {
            coordinator.player_state = PlayerState::Paused;
            coordinator.idle_reason = None;
        })
        .await;
        self.player
            .send(PlayerCommand::Pause {
                session_id: session_id.to_string(),
            })
            .await;
        self.notify_app(session_id).await;
    }

    async fn seek(&mut self, session_id: &str, request_id: i64, position: f64) {
        self.transition(session_id, request_id, |coordinator| {
            coordinator.current_time = position;
            coordinator.idle_reason = None;
        })
        .await;
        self.player
            .send(PlayerCommand::Seek {
                session_id: session_id.to_string(),
                position,
            })
            .await;
        self.notify_app(session_id).await;
    }

    async fn stop_playback(&mut self, session_id: &str, request_id: i64) {
        self.transition(session_id, request_id, |coordinator| {
            coordinator.set_idle(Some(IdleReason::Cancelled));
        })
        .await;
        self.player
            .send(PlayerCommand::Stop {
                session_id: session_id.to_string(),
            })
            .await;
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.coordinator.clear_media();
        }
        self.unregister_proxies(session_id);
        self.notify_app(session_id).await;
        self.update_listing(session_id).await;
    }

    async fn media_load(
        &mut self,
        conn_id: u64,
        transport: &str,
        source: &str,
        load: Box<LoadRequest>,
    ) {
        tracing::info!(
            session_id = %transport,
            request_id = load.request_id,
            content_id = %load.media.content_id,
            stream_type = ?load.media.stream_type,
            "LOAD"
        );
        // Phase 1: broadcast IDLE + LOADING with the request's media info.
        let response = match self.sessions.get_mut(transport) {
            Some(session) => {
                let coordinator = &mut session.coordinator;
                coordinator.media_session_id += 1;
                let loading = loading_media_info(&load);
                coordinator.current_media = Some(loading.clone());
                coordinator.player_state = PlayerState::Idle;
                coordinator.idle_reason = None;
                coordinator.current_time = 0.0;
                coordinator.loading_response(load.request_id, &loading)
            }
            None => return,
        };
        self.broadcast(transport, ns::MEDIA, &response).await;

        // Phase 2: resolve media off the mailbox and feed the result back. The
        // context is broadcast-capable so apps can push custom messages while
        // resolving (e.g. TV4's legacy snapshot).
        let (app, ctx) = match self.sessions.get(transport) {
            Some(session) => (session.app.clone(), self.callback_context(session, None)),
            None => return,
        };
        let self_tx = self.self_tx.clone();
        let session_id = transport.to_string();
        let sender_id = source.to_string();
        let request_id = load.request_id;
        tokio::spawn(async move {
            let result = app.resolve_media(&ctx, &load).await;
            let _ = self_tx
                .send(HubEvent::MediaResolved(MediaResolved {
                    session_id,
                    request_id,
                    connection_id: conn_id,
                    sender_id,
                    result,
                }))
                .await;
        });
    }

    async fn on_media_resolved(&mut self, resolved: MediaResolved) {
        let MediaResolved {
            session_id,
            request_id,
            connection_id,
            sender_id,
            result,
        } = resolved;
        if !self.sessions.contains_key(&session_id) {
            tracing::debug!(session_id = %session_id, "media resolved for stopped session; dropping");
            return; // session stopped while resolving
        }

        let media = match result {
            Ok(media) => media,
            Err(failure) => {
                self.fail_load(&session_id, connection_id, &sender_id, request_id, &failure)
                    .await;
                return;
            }
        };
        if media.streams.is_empty() {
            let failure = MediaResolveError::internal("INVALID_APP_MEDIA");
            self.fail_load(&session_id, connection_id, &sender_id, request_id, &failure)
                .await;
            return;
        }

        self.start_resolved_media(&session_id, request_id, media)
            .await;
    }

    async fn on_app_playback(&mut self, event: AppPlaybackEvent) {
        let AppPlaybackEvent {
            session_id,
            command,
        } = event;
        if !self.sessions.contains_key(&session_id) {
            tracing::debug!(%session_id, "app playback command for stopped session; dropping");
            return;
        }

        match command {
            AppPlaybackCommand::Load(media) if media.streams.is_empty() => {
                tracing::warn!(%session_id, "app tried to load media without streams");
            }
            AppPlaybackCommand::Load(media) => {
                if let Some(session) = self.sessions.get_mut(&session_id) {
                    session.coordinator.media_session_id += 1;
                }
                self.start_resolved_media(&session_id, 0, media).await;
            }
            AppPlaybackCommand::Play => self.play(&session_id, 0).await,
            AppPlaybackCommand::Pause => self.pause(&session_id, 0).await,
            AppPlaybackCommand::Seek(position) => self.seek(&session_id, 0, position).await,
            AppPlaybackCommand::Stop => self.stop_playback(&session_id, 0).await,
            AppPlaybackCommand::Volume { level, muted } => {
                self.transition(&session_id, 0, |coordinator| {
                    coordinator.volume.level = level.clamp(0.0, 1.0);
                    coordinator.volume.muted = muted;
                })
                .await;
                self.send_player_volume(&session_id).await;
            }
            AppPlaybackCommand::Exit => {
                self.stop_session(&session_id).await;
                let status = self.receiver_status(0);
                self.broadcast(RECEIVER_0, ns::RECEIVER, &status).await;
                self.reopen_background_app().await;
            }
        }
    }

    async fn start_resolved_media(
        &mut self,
        session_id: &str,
        request_id: i64,
        mut media: PlaybackMedia,
    ) {
        media.session_id = session_id.to_string();
        let media_session_id = self
            .sessions
            .get(session_id)
            .map(|session| session.coordinator.media_session_id)
            .unwrap_or(0);
        let media = self.attach_proxies(session_id, media_session_id, media);

        tracing::info!(
            session_id = %session_id,
            request_id,
            streams = media.streams.len(),
            stream_type = ?media.stream_type,
            "media resolved"
        );

        // Phase 3 + 4: broadcast resolved LOADING, then BUFFERING, then load.
        let (loading, buffering) = match self.sessions.get_mut(session_id) {
            Some(session) => {
                let coordinator = &mut session.coordinator;
                let info = media_info(&media);
                coordinator.playback_media = Some(media.clone());
                coordinator.current_media = Some(info.clone());
                coordinator.current_time = media.start_time;
                let loading = coordinator.loading_response(request_id, &info);
                coordinator.player_state = PlayerState::Buffering;
                coordinator.idle_reason = None;
                let buffering = coordinator.status_response(request_id);
                (loading, buffering)
            }
            None => return,
        };
        self.update_listing(session_id).await;
        self.broadcast(session_id, ns::MEDIA, &loading).await;
        self.broadcast(session_id, ns::MEDIA, &buffering).await;

        self.player
            .send(PlayerCommand::Load {
                session_id: session_id.to_string(),
                media: to_payload(&media),
            })
            .await;
        self.send_player_volume(session_id).await;
        self.notify_app(session_id).await;
    }

    fn attach_proxies(
        &self,
        session_id: &str,
        media_session_id: i64,
        mut media: PlaybackMedia,
    ) -> PlaybackMedia {
        let (manifest_routes, license_routes) = collect_routes(&media);
        let has_manifest = !manifest_routes.is_empty();
        let has_license = !license_routes.is_empty();
        if !has_manifest && !has_license {
            return media;
        }
        let Some(session) = self.sessions.get(session_id) else {
            return media;
        };
        let proxy = Arc::new(SessionProxy::new(
            session.app.clone(),
            self.callback_context(session, None),
            manifest_routes,
            license_routes,
        ));
        let manifest_base =
            has_manifest.then(|| self.proxy.register_manifest(session_id, proxy.clone()));
        let license_base =
            has_license.then(|| self.proxy.register_license(session_id, proxy.clone()));
        rewrite_streams(
            &mut media,
            manifest_base.as_deref(),
            license_base.as_deref(),
            media_session_id,
        );
        media
    }

    async fn fail_load(
        &mut self,
        session_id: &str,
        conn_id: u64,
        sender_id: &str,
        request_id: i64,
        failure: &MediaResolveError,
    ) {
        tracing::warn!(
            session = %session_id,
            reason = %failure.reason(),
            detail = ?failure.detail_code,
            retryable = failure.retryable,
            "load failed"
        );
        let (was_playing, failed, status) = match self.sessions.get_mut(session_id) {
            Some(session) => {
                let coordinator = &mut session.coordinator;
                let was_playing = coordinator.playback_media.is_some();
                coordinator.set_idle(Some(IdleReason::Error));
                coordinator.clear_media();
                (
                    was_playing,
                    LoadFailedResponse::new(request_id, failure.reason()),
                    coordinator.status_response(request_id),
                )
            }
            None => return,
        };
        // The LOAD replaced whatever was playing, even though it failed.
        if was_playing {
            self.player
                .send(PlayerCommand::Stop {
                    session_id: session_id.to_string(),
                })
                .await;
        }
        self.unregister_proxies(session_id);
        self.send_to(conn_id, session_id, sender_id, ns::MEDIA, &failed)
            .await;
        self.broadcast(session_id, ns::MEDIA, &status).await;
        self.notify_app(session_id).await;
        self.update_listing(session_id).await;
    }

    // -- player reports ---------------------------------------------------

    async fn on_report(&mut self, report: PlayerReport) {
        let session_id = report.session_id().to_string();
        if !self.sessions.contains_key(&session_id) {
            return;
        }
        match report {
            PlayerReport::State {
                player_state,
                current_time,
                duration,
                idle_reason,
                ..
            } => {
                tracing::debug!(
                    session_id = %session_id,
                    state = ?player_state,
                    current_time,
                    ?duration,
                    ?idle_reason,
                    "player report"
                );
                self.apply_state(
                    &session_id,
                    player_state,
                    current_time,
                    duration,
                    idle_reason,
                )
                .await;
            }
            PlayerReport::Error { code, message, .. } => {
                tracing::warn!(session = %session_id, %code, %message, "player error");
                let (current_time, duration) = match self.sessions.get(&session_id) {
                    Some(session) => (
                        session.coordinator.current_time,
                        session
                            .coordinator
                            .current_media
                            .as_ref()
                            .and_then(|m| m.duration),
                    ),
                    None => return,
                };
                self.apply_state(
                    &session_id,
                    PlayerState::Idle,
                    current_time,
                    duration,
                    Some(IdleReason::Error),
                )
                .await;
            }
        }
    }

    async fn apply_state(
        &mut self,
        session_id: &str,
        player_state: PlayerState,
        current_time: f64,
        duration: Option<f64>,
        idle_reason: Option<IdleReason>,
    ) {
        let response = match self.sessions.get_mut(session_id) {
            Some(session) => {
                let coordinator = &mut session.coordinator;
                if coordinator.current_media.is_none() {
                    return; // late report for media that was already torn down
                }
                coordinator.player_state = player_state;
                coordinator.current_time = current_time;
                coordinator.idle_reason = idle_reason;
                if let Some(duration) = duration {
                    if let Some(media) = &mut coordinator.current_media {
                        media.duration = Some(duration);
                    }
                    if let Some(media) = &mut coordinator.playback_media {
                        media.duration = Some(duration);
                    }
                }
                coordinator.status_response(0)
            }
            None => return,
        };
        if player_state == PlayerState::Idle {
            self.unregister_proxies(session_id);
        }
        self.broadcast(session_id, ns::MEDIA, &response).await;
        self.notify_app(session_id).await;
        self.update_listing(session_id).await;
    }

    // -- helpers ------------------------------------------------------------

    /// Current connection handles subscribed to a transport (for broadcasts).
    fn subscriber_handles(&self, transport: &str) -> Vec<ConnectionHandle> {
        let connection_ids: HashSet<u64> = self
            .subscriptions
            .iter()
            .filter(|(_, _, target)| target == transport)
            .map(|(conn, _, _)| *conn)
            .collect();
        connection_ids
            .iter()
            .filter_map(|id| self.connections.get(id).cloned())
            .collect()
    }

    /// Build a per-callback app context whose custom-message sender writes to
    /// the bound sender (if any) or broadcasts to the transport's subscribers.
    fn callback_context(&self, session: &Session, bound: Option<(u64, String)>) -> AppContext {
        let transport_id = session.ctx.transport_id.clone();
        let subscribers = self.subscriber_handles(&transport_id);
        let bound = bound.and_then(|(conn_id, sender_id)| {
            self.connections
                .get(&conn_id)
                .map(|handle| (handle.clone(), sender_id))
        });
        let sender = Arc::new(HubSender {
            transport_id: transport_id.clone(),
            bound,
            subscribers,
        });
        AppContext::new(
            session.ctx.session_id.clone(),
            transport_id,
            session.ctx.app_id.clone(),
            session.ctx.http.clone(),
            session.ctx.receiver.clone(),
            sender,
        )
        .with_settings(session.ctx.settings.clone())
        .with_playback_controller(session.ctx.playback_controller())
    }

    async fn notify_app(&self, session_id: &str) {
        let (jobs, ctx, state) = match self.sessions.get(session_id) {
            Some(session) => {
                let coordinator = &session.coordinator;
                let state = PlaybackState {
                    player_state: coordinator.player_state,
                    current_time: coordinator.current_time,
                    duration: coordinator.current_media.as_ref().and_then(|m| m.duration),
                    idle_reason: coordinator.idle_reason,
                };
                (
                    session.jobs.clone(),
                    self.callback_context(session, None),
                    state,
                )
            }
            None => return,
        };
        let _ = jobs.send(AppJob::PlaybackUpdate { ctx, state }).await;
    }

    fn unregister_proxies(&self, session_id: &str) {
        self.proxy.unregister_manifest(session_id);
        self.proxy.unregister_license(session_id);
    }

    async fn send_to<T: Serialize>(
        &self,
        conn_id: u64,
        source: &str,
        dest: &str,
        namespace: &str,
        message: &T,
    ) {
        let Some(handle) = self.connections.get(&conn_id) else {
            return;
        };
        let Ok(value) = serde_json::to_value(message) else {
            return;
        };
        let _ = handle.send_json(source, dest, namespace, &value).await;
    }

    async fn broadcast<T: Serialize>(&self, transport: &str, namespace: &str, message: &T) {
        let Ok(value) = serde_json::to_value(message) else {
            return;
        };
        let connection_ids: HashSet<u64> = self
            .subscriptions
            .iter()
            .filter(|(_, _, target)| target == transport)
            .map(|(conn, _, _)| *conn)
            .collect();
        for conn_id in connection_ids {
            if let Some(handle) = self.connections.get(&conn_id) {
                let _ = handle.send_json(transport, "*", namespace, &value).await;
            }
        }
    }
}

fn parse_payload(message: &CastMessage) -> Option<serde_json::Value> {
    let text = message.payload_utf8.as_deref()?;
    serde_json::from_str(text).ok()
}
