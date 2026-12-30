//! What a sender reports with `SET_PARAMETER`: volume and the current track.
//!
//! Derived from castaway's `proto-airplay`.

use crate::rtsp::Request;

const MUTED_DB: f64 = -144.0;
const MIN_DB: f64 = -30.0;

/// The volume the sender's slider is at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volume {
    db: f64,
}

impl Default for Volume {
    fn default() -> Self {
        Self { db: 0.0 }
    }
}

impl Volume {
    /// The position of the slider, from 0 to 1.
    pub fn level(self) -> f64 {
        ((self.db - MIN_DB) / -MIN_DB).clamp(0.0, 1.0)
    }

    pub fn muted(self) -> bool {
        self.db <= MUTED_DB
    }

    pub fn to_parameter(self) -> String {
        format!("volume: {:.6}\r\n", self.db)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Volume(Volume),
    Track {
        title: Option<String>,
        artist: Option<String>,
        album: Option<String>,
    },
    Artwork(bytes::Bytes),
}

pub fn parse(request: &Request) -> Option<Update> {
    let content_type = request.content_type();
    if content_type == "text/parameters" {
        let text = std::str::from_utf8(&request.body).ok()?;
        let db = text
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.trim().eq_ignore_ascii_case("volume"))
            .and_then(|(_, value)| value.trim().parse::<f64>().ok())
            .filter(|db| db.is_finite())?;
        return Some(Update::Volume(Volume { db }));
    }
    if content_type == "application/x-dmap-tagged" {
        return Some(parse_track(&request.body));
    }
    match content_type.strip_prefix("image/")? {
        // Sent when a track has no cover.
        "none" => Some(Update::Artwork(bytes::Bytes::new())),
        _ => Some(Update::Artwork(request.body.clone())),
    }
}

/// DMAP: a four-letter tag, a length and the value, inside one enclosing `mlit`.
fn parse_track(body: &[u8]) -> Update {
    let mut rest = match body.strip_prefix(b"mlit") {
        Some(rest) => rest.get(4..).unwrap_or_default(),
        None => body,
    };
    let (mut title, mut artist, mut album) = (None, None, None);
    while let Some((header, after)) = rest.split_at_checked(8) {
        let len = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
        let Some((value, next)) = after.split_at_checked(len as usize) else {
            break;
        };
        let text = || {
            let text = std::str::from_utf8(value).ok()?.trim();
            (!text.is_empty()).then(|| text.to_string())
        };
        match &header[..4] {
            b"minm" => title = text(),
            b"asar" => artist = text(),
            b"asal" => album = text(),
            _ => {}
        }
        rest = next;
    }
    Update::Track {
        title,
        artist,
        album,
    }
}

#[cfg(test)]
mod tests {
    use bytes::BytesMut;

    use super::*;

    fn set(content_type: &str, body: &[u8]) -> Option<Update> {
        let head = format!(
            "SET_PARAMETER rtsp://x/1 RTSP/1.0\r\nContent-Type: {content_type}\r\n\
             Content-Length: {}\r\n\r\n",
            body.len()
        );
        let mut buffer = BytesMut::from(&[head.as_bytes(), body].concat()[..]);
        let request = crate::rtsp::decode(&mut buffer).expect("valid");
        parse(&request.expect("complete"))
    }

    fn volume(text: &str) -> Volume {
        match set("text/parameters", text.as_bytes()) {
            Some(Update::Volume(volume)) => volume,
            other => panic!("not a volume: {other:?}"),
        }
    }

    #[test]
    fn volume_is_the_slider_position() {
        assert_eq!(volume("volume: 0.000000\r\n").level(), 1.0);
        assert_eq!(volume("volume: -15.0\r\n").level(), 0.5);
        assert!(!volume("volume: -30\r\n").muted());
        let muted = volume("volume: -144.000000\r\n");
        assert!(muted.muted());
        assert_eq!(
            (muted.level(), muted.to_parameter().as_str()),
            (0.0, "volume: -144.000000\r\n")
        );
        assert_eq!(set("text/parameters", b"volume: NaN\r\n"), None);
        assert_eq!(set("text/parameters", b"progress: 1/2/3\r\n"), None);
    }

    #[test]
    fn track_and_cover_are_read() {
        let mut body = b"mlit\0\0\0\x1fminm\0\0\0\x04Songasar\0\0\0\x03Bobabcd\0\0\0\0".to_vec();
        let track = Update::Track {
            title: Some("Song".into()),
            artist: Some("Bob".into()),
            album: None,
        };
        assert_eq!(set("application/x-dmap-tagged", &body), Some(track.clone()));
        body.extend_from_slice(b"asal\xff\xff\xff\xffcut");
        assert_eq!(set("application/x-dmap-tagged", &body), Some(track));
        assert_eq!(
            set("image/jpeg", b"jpg"),
            Some(Update::Artwork(bytes::Bytes::from_static(b"jpg")))
        );
    }
}
