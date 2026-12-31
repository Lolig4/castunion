//! AirPlay receiver: music from iPhones, iPads, Macs and iTunes, and their screens.
//!
//! This is the legacy protocol, which current senders still speak to older Apple TVs.
//! [`session`] answers the requests of a connection without doing any I/O; [`server`]
//! moves the bytes. The media goes to the player over a [`castunion_live`] link, for
//! which the server takes the screen as a [`castunion_core::Guest`].

#![forbid(unsafe_code)]

mod audio;
mod clock;
mod control;
#[cfg(feature = "fairplay")]
mod fairplay;
mod identity;
mod mirror;
mod pairing;
mod rtsp;
mod server;
mod session;

use std::sync::Arc;

use castunion_discovery::Service;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

pub use server::Stage;

/// The port senders expect, though the announced one counts.
const PORT: u16 = 7000;

#[derive(Debug, thiserror::Error)]
enum AirPlayError {
    #[error("malformed request: {0}")]
    Request(&'static str),
    #[error("pairing failed: {0}")]
    Pairing(&'static str),
    #[cfg(feature = "fairplay")]
    #[error("FairPlay failed: {0}")]
    FairPlay(&'static str),
    #[error("{0}")]
    Media(&'static str),
    #[error("not supported: {0}")]
    Unsupported(&'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// An AirPlay receiver ready to take connections.
pub struct AirPlay {
    listener: TcpListener,
    identity: identity::Identity,
    port: u16,
}

impl AirPlay {
    /// Listen on `host`. The same `device_id` always yields the same receiver for
    /// senders.
    ///
    /// # Errors
    /// If no port can be bound.
    pub async fn bind(host: &str, name: &str, device_id: &str) -> std::io::Result<Self> {
        let listener = match TcpListener::bind((host, PORT)).await {
            Ok(listener) => listener,
            Err(error) => {
                tracing::info!(%error, port = PORT, "usual AirPlay port is taken");
                TcpListener::bind((host, 0)).await?
            }
        };
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            identity: identity::Identity::new(name, device_id),
            port,
        })
    }

    /// The services to announce over mDNS.
    #[must_use]
    pub fn services(&self) -> Vec<Service> {
        self.identity.services(self.port)
    }

    /// Serve senders until `shutdown`, playing on `stage`.
    pub async fn run(self, stage: Arc<dyn Stage>, shutdown: CancellationToken) {
        server::run(self.listener, self.identity, stage, shutdown).await;
    }
}
