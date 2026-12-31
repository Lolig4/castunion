//! Google's Default Media Receiver (`CC1AD845`).
//!
//! Senders without a receiver app of their own launch this one and hand over a
//! plain media URL, so there is nothing to resolve: the URL goes to the player
//! as is (DASH and HLS manifests still pass through the coordinator's proxy).

#![forbid(unsafe_code)]

use std::sync::Arc;

use async_trait::async_trait;
use castunion_sdk::{
    normalize_stream_type, AppContext, AppManifest, AppProvider, AppSession, LaunchCredentials,
    LaunchError, LoadRequest, MediaInfo, MediaResolveError, PlaybackMedia, PlaybackStream,
};
use url::Url;

const APP_IDS: &[&str] = &["CC1AD845"];

/// Default Media Receiver app provider.
#[derive(Debug, Default)]
pub struct DefaultMedia;

impl DefaultMedia {
    /// Construct the provider.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl AppProvider for DefaultMedia {
    fn manifest(&self) -> AppManifest {
        AppManifest::without_settings("default", APP_IDS, "Default Media Receiver")
    }

    async fn launch(
        &self,
        _ctx: &AppContext,
        _credentials: LaunchCredentials,
    ) -> Result<Arc<dyn AppSession>, LaunchError> {
        Ok(Arc::new(DefaultSession))
    }
}

struct DefaultSession;

#[async_trait]
impl AppSession for DefaultSession {
    async fn resolve_media(
        &self,
        ctx: &AppContext,
        request: &LoadRequest,
    ) -> Result<PlaybackMedia, MediaResolveError> {
        let media = &request.media;
        let url = media_url(media)
            .ok_or_else(|| MediaResolveError::invalid_request("INVALID_MEDIA_URL"))?;
        // Media URLs can carry access tokens, so only the host is logged.
        tracing::info!(
            session_id = %ctx.session_id,
            host = url.host_str().unwrap_or(""),
            content_type = %media.content_type,
            "loading sender-supplied media url"
        );

        let metadata = media.metadata.as_ref();
        Ok(PlaybackMedia {
            content_id: Some(media.content_id.clone()),
            title: metadata.and_then(|m| m.title.clone()),
            subtitle: metadata.and_then(|m| m.subtitle.clone()),
            images: metadata.map(|m| m.images.clone()).unwrap_or_default(),
            duration: media.duration,
            autoplay: request.autoplay,
            start_time: request.current_time,
            custom_data: media.custom_data.clone(),
            ..PlaybackMedia::new(
                ctx.session_id.clone(),
                vec![PlaybackStream::url(url, media.content_type.trim())],
                normalize_stream_type(media.stream_type),
            )
        })
    }
}

/// The URL to play: `contentUrl` when the sender set one, else `contentId`.
fn media_url(media: &MediaInfo) -> Option<Url> {
    media
        .content_url
        .iter()
        .chain(std::iter::once(&media.content_id))
        .filter_map(|candidate| Url::parse(candidate.trim()).ok())
        .find(|url| matches!(url.scheme(), "http" | "https"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use castunion_sdk::{NoopSenderChannel, ReceiverContext, StreamType};

    use super::*;

    fn context() -> AppContext {
        AppContext::new(
            "sess-1",
            "pid-1",
            "CC1AD845",
            reqwest::Client::new(),
            ReceiverContext::new(
                "Living Room",
                "Chromecast",
                "receiver-device-id",
                PathBuf::from("/tmp/castunion-tests/apps/default"),
            ),
            Arc::new(NoopSenderChannel),
        )
    }

    fn load(content_id: &str, content_url: Option<&str>) -> LoadRequest {
        LoadRequest {
            request_id: 1,
            media: MediaInfo {
                content_id: content_id.into(),
                content_type: "video/mp4".into(),
                stream_type: StreamType::None,
                metadata: None,
                duration: Some(60.0),
                custom_data: None,
                content_url: content_url.map(Into::into),
                media_category: None,
                start_absolute_time: None,
                is_live_media: None,
            },
            autoplay: false,
            current_time: 12.5,
            custom_data: None,
        }
    }

    async fn resolve(request: LoadRequest) -> Result<PlaybackMedia, MediaResolveError> {
        DefaultSession.resolve_media(&context(), &request).await
    }

    #[tokio::test]
    async fn plays_the_content_id_url() {
        let media = resolve(load("https://cdn.example/a.mp4?token=1", None))
            .await
            .unwrap();
        assert_eq!(
            media.streams[0].source.as_url(),
            Some("https://cdn.example/a.mp4?token=1")
        );
        assert_eq!(media.streams[0].content_type, "video/mp4");
        assert_eq!(media.stream_type, StreamType::Buffered);
        assert_eq!(media.duration, Some(60.0));
        assert_eq!(media.start_time, 12.5);
        assert!(!media.autoplay);
    }

    #[tokio::test]
    async fn prefers_content_url_over_content_id() {
        let media = resolve(load("https://example/page", Some("https://cdn/a.m3u8")))
            .await
            .unwrap();
        assert_eq!(media.streams[0].source.as_url(), Some("https://cdn/a.m3u8"));
    }

    #[tokio::test]
    async fn rejects_anything_but_http_urls() {
        for content_id in ["", "episode-42", "file:///data/data/x", "content://media/1"] {
            let error = resolve(load(content_id, None)).await.unwrap_err();
            assert_eq!(error.reason(), "INVALID_REQUEST", "{content_id}");
        }
    }
}
