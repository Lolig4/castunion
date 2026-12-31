//! What an AirPlay connection has agreed on so far. It answers requests and says what
//! to do, but does no I/O itself.

use base64::prelude::{Engine as _, BASE64_STANDARD_NO_PAD};
use plist::{Dictionary, Value};
use std::time::Duration;

use crate::audio::{AudioConfig, AudioKey, Codec};
use crate::control::{Update, Volume};
use crate::identity::{dictionary, Identity};
use crate::mirror::VideoKeys;
use crate::pairing::{digest_prefix, Verification};
use crate::rtsp::{Request, Response};
use crate::AirPlayError;

const PLIST: &str = "application/x-apple-binary-plist";
const BINARY: &str = "application/octet-stream";
const STREAM_AUDIO: i64 = 96;
const STREAM_VIDEO: i64 = 110;
/// How far a mirrored screen lags behind, to have pictures ready when they are due.
pub const MIRROR_DELAY: Duration = Duration::from_millis(150);
/// AAC-ELD at 44.1 kHz in stereo, 480 samples per frame.
const AAC_ELD_CONFIG: [u8; 4] = [0xf8, 0xe8, 0x50, 0x00];
const AAC_LC_CONFIG: [u8; 2] = [0x12, 0x10];
const DEFAULT_ALAC: &str = "352 0 16 40 10 14 2 255 0 0 44100";

/// The ports the receiver listens on for one connection.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ports {
    pub video: u16,
    pub audio: u16,
    pub control: u16,
    pub timing: u16,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    /// The sender answers clock requests on this port.
    TimingPort(u16),
    /// The sender takes requests for lost packets on this port.
    ControlPort(u16),
    StartVideo(VideoKeys),
    StartAudio {
        config: AudioConfig,
        /// It accompanies a mirrored screen, which starts separately.
        mirroring: bool,
    },
    StopVideo,
    StopAudio,
    /// Discard audio before this packet, or all of it.
    Flush(Option<u16>),
    Update(Update),
    Close,
}

pub struct Session {
    identity: Identity,
    verification: Option<Verification>,
    paired_secret: Option<[u8; 32]>,
    #[cfg(feature = "fairplay")]
    fairplay: crate::fairplay::FairPlay,
    media_key: Option<AudioKey>,
    mirroring: bool,
    announced: Option<AudioConfig>,
    volume: Volume,
}

impl Session {
    pub fn new(identity: Identity) -> Self {
        Self {
            identity,
            verification: None,
            paired_secret: None,
            #[cfg(feature = "fairplay")]
            fairplay: crate::fairplay::FairPlay::default(),
            media_key: None,
            mirroring: false,
            announced: None,
            volume: Volume::default(),
        }
    }

    pub fn handle(&mut self, request: &Request, ports: Ports) -> (Response, Vec<Action>) {
        let mut actions = Vec::new();
        let response = self
            .respond(request, ports, &mut actions)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, method = %request.method, path = %request.path, "AirPlay request refused");
                actions.clear();
                Response::status(match error {
                    AirPlayError::Unsupported(_) => 451,
                    _ => 400,
                })
            });
        (response, actions)
    }

    fn respond(
        &mut self,
        request: &Request,
        ports: Ports,
        actions: &mut Vec<Action>,
    ) -> Result<Response, AirPlayError> {
        let homekit = request.header("X-Apple-HKP").is_some();
        Ok(match (request.method.as_str(), request.path.as_str()) {
            ("OPTIONS", _) => Response::ok().header(
                "Public",
                "ANNOUNCE, SETUP, RECORD, PAUSE, FLUSH, TEARDOWN, OPTIONS, \
                 GET_PARAMETER, SET_PARAMETER, POST, GET",
            ),
            ("GET", "/info") => plist(&self.identity.info(request)),
            ("POST", "/pair-setup" | "/pair-verify") if homekit => Response::status(501),
            ("POST", "/pair-setup") => {
                Response::body(BINARY, self.identity.pairing.public_key().to_vec())
            }
            ("POST", "/pair-verify") => self.pair_verify(&request.body)?,
            #[cfg(feature = "fairplay")]
            ("POST", "/fp-setup") => Response::body(BINARY, self.fairplay.answer(&request.body)?),
            ("POST", "/feedback" | "/command" | "/audioMode") => Response::ok(),
            ("GET" | "POST" | "PUT", path) => {
                tracing::debug!(path, "unknown AirPlay request");
                Response::status(404)
            }
            ("ANNOUNCE", _) => {
                self.announced = Some(self.parse_sdp(&request.body)?);
                Response::ok()
            }
            ("SETUP", _) => match request.header("Transport") {
                Some(transport) => self.setup_announced(transport, ports, actions)?,
                None => self.setup_streams(&request.body, ports, actions)?,
            },
            ("RECORD", _) => Response::ok()
                .header("Audio-Latency", "11025")
                .header("Audio-Jack-Status", "connected; type=analog"),
            ("FLUSH", _) => {
                actions.push(Action::Flush(flush_point(request)));
                Response::ok()
            }
            ("GET_PARAMETER", _) => {
                if request.body.trim_ascii() == b"volume" {
                    Response::body("text/parameters", self.volume.to_parameter().into_bytes())
                } else {
                    Response::ok()
                }
            }
            ("SET_PARAMETER", _) => {
                if let Some(update) = crate::control::parse(request) {
                    if let Update::Volume(volume) = update {
                        self.volume = volume;
                    }
                    actions.push(Action::Update(update));
                }
                Response::ok()
            }
            ("TEARDOWN", _) => teardown(request, actions),
            (method, _) => {
                tracing::debug!(method, "unknown AirPlay request");
                Response::ok()
            }
        })
    }

    fn pair_verify(&mut self, body: &[u8]) -> Result<Response, AirPlayError> {
        if body.first() == Some(&1) {
            let (state, reply) = Verification::begin(&self.identity.pairing, body)?;
            self.verification = Some(state);
            return Ok(Response::body(BINARY, reply));
        }
        let state = self
            .verification
            .take()
            .ok_or(AirPlayError::Pairing("second message without a first"))?;
        self.paired_secret = Some(state.finish(body)?);
        Ok(Response::ok())
    }

    /// Unwrap the key the sender encrypts its media with.
    fn unwrap_key(&self, wrapped: &[u8], iv: &[u8]) -> Result<AudioKey, AirPlayError> {
        #[cfg(feature = "fairplay")]
        {
            let mut key = self.fairplay.unwrap_key(wrapped)?;
            if let Some(secret) = &self.paired_secret {
                key = digest_prefix(&[&key, secret]);
            }
            let iv = iv
                .try_into()
                .map_err(|_| AirPlayError::Media("initialisation vector has the wrong size"))?;
            Ok(AudioKey { key, iv })
        }
        #[cfg(not(feature = "fairplay"))]
        {
            let _ = (wrapped, iv, digest_prefix, &self.paired_secret);
            Err(AirPlayError::Unsupported("FairPlay is not built in"))
        }
    }

    /// The older way to start audio: described by SDP, then set up by a header.
    fn parse_sdp(&self, body: &[u8]) -> Result<AudioConfig, AirPlayError> {
        let text = std::str::from_utf8(body).map_err(|_| AirPlayError::Media("SDP is not text"))?;
        let attribute = |name: &str| {
            text.lines()
                .filter_map(|line| line.trim().strip_prefix("a="))
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
                .map(str::trim)
        };
        let decode = |value: &str| {
            BASE64_STANDARD_NO_PAD
                .decode(value.trim_end_matches('='))
                .map_err(|_| AirPlayError::Media("invalid base64 in SDP"))
        };
        if attribute("rsaaeskey").is_some() {
            return Err(AirPlayError::Unsupported("RSA encryption"));
        }
        let key = match (attribute("fpaeskey"), attribute("aesiv")) {
            (Some(key), Some(iv)) => Some(self.unwrap_key(&decode(key)?, &decode(iv)?)?),
            _ => None,
        };
        let encoding = attribute("rtpmap")
            .and_then(|map| map.split_whitespace().nth(1))
            .ok_or(AirPlayError::Media("SDP names no codec"))?;
        // Behind the payload type.
        let parameters = attribute("fmtp").and_then(|value| value.split_once(' '));
        let parameters = parameters.map(|(_, parameters)| parameters);
        let mut parts = encoding.split('/');
        match parts.next().unwrap_or_default() {
            "AppleLossless" => alac_config(parameters.unwrap_or(DEFAULT_ALAC), key),
            "L16" => {
                let mut number = |default| match parts.next() {
                    Some(text) => text.parse().ok(),
                    None => Some(default),
                };
                let (rate, channels) = (number(44_100), number(2));
                let (Some(sample_rate @ 8_000..=192_000), Some(channels @ 1..=2)) =
                    (rate, channels)
                else {
                    return Err(AirPlayError::Unsupported("audio format"));
                };
                Ok(AudioConfig {
                    codec: Codec::Pcm,
                    sample_rate,
                    channels: channels as u8,
                    frame_len: 352,
                    key,
                    delay: Duration::ZERO,
                })
            }
            _ => Err(AirPlayError::Unsupported("audio codec")),
        }
    }

    fn setup_announced(
        &mut self,
        transport: &str,
        ports: Ports,
        actions: &mut Vec<Action>,
    ) -> Result<Response, AirPlayError> {
        let config = self
            .announced
            .take()
            .ok_or(AirPlayError::Media("SETUP without ANNOUNCE"))?;
        if transport.to_ascii_uppercase().contains("TCP") {
            return Ok(Response::status(461));
        }
        let port = |name: &str| {
            transport
                .split(';')
                .filter_map(|part| part.trim().split_once('='))
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .and_then(|(_, value)| value.parse().ok())
        };
        actions.extend(port("timing_port").map(Action::TimingPort));
        actions.extend(port("control_port").map(Action::ControlPort));
        actions.push(Action::StartAudio {
            config,
            mirroring: false,
        });
        let transport = format!(
            "RTP/AVP/UDP;unicast;mode=record;server_port={};control_port={};timing_port={}",
            ports.audio, ports.control, ports.timing
        );
        Ok(Response::ok()
            .header("Transport", transport)
            .header("Session", "1"))
    }

    /// The newer way: first the key, then one or more streams, all as property lists.
    fn setup_streams(
        &mut self,
        body: &[u8],
        ports: Ports,
        actions: &mut Vec<Action>,
    ) -> Result<Response, AirPlayError> {
        let setup = dictionary(body).ok_or(AirPlayError::Media("SETUP without a description"))?;
        let mut reply = Dictionary::new();
        if let Some(wrapped) = setup.get("ekey").and_then(Value::as_data) {
            let iv = setup.get("eiv").and_then(Value::as_data);
            self.media_key = Some(self.unwrap_key(wrapped, iv.unwrap_or_default())?);
            let mirroring = setup.get("isScreenMirroringSession");
            self.mirroring = mirroring.and_then(Value::as_boolean).unwrap_or(false);
            let text = |name: &str| setup.get(name).and_then(Value::as_string);
            tracing::info!(
                name = text("name"),
                model = text("model"),
                mirroring = self.mirroring,
                timing = text("timingProtocol"),
                "AirPlay sender connected"
            );
            actions.extend(port(&setup, "timingPort").map(Action::TimingPort));
            reply.insert("eventPort".into(), 0.into());
            reply.insert("timingPort".into(), i64::from(ports.timing).into());
        }
        if let Some(streams) = setup.get("streams").and_then(Value::as_array) {
            let mut replies = Vec::new();
            for stream in streams.iter().filter_map(Value::as_dictionary) {
                replies.push(self.setup_stream(stream, ports, actions)?.into());
            }
            reply.insert("streams".into(), Value::Array(replies));
        }
        Ok(plist(&reply))
    }

    fn setup_stream(
        &mut self,
        stream: &Dictionary,
        ports: Ports,
        actions: &mut Vec<Action>,
    ) -> Result<Dictionary, AirPlayError> {
        let key = self
            .media_key
            .clone()
            .ok_or(AirPlayError::Media("stream without a key"))?;
        let kind = stream.get("type").and_then(Value::as_signed_integer);
        let mut reply = Dictionary::new();
        match kind {
            Some(STREAM_VIDEO) => {
                let id = stream.get("streamConnectionID").and_then(|id| {
                    // Written as signed, but meant as unsigned.
                    id.as_unsigned_integer()
                        .or_else(|| id.as_signed_integer().map(|id| id as u64))
                });
                let id = id.ok_or(AirPlayError::Media("video stream without an id"))?;
                self.mirroring = true;
                actions.push(Action::StartVideo(VideoKeys::derive(&key.key, id)));
                reply.insert("dataPort".into(), i64::from(ports.video).into());
            }
            Some(STREAM_AUDIO) => {
                let mut config = stream_config(stream, key)?;
                if self.mirroring {
                    config.delay = MIRROR_DELAY;
                }
                actions.extend(port(stream, "controlPort").map(Action::ControlPort));
                actions.push(Action::StartAudio {
                    config,
                    mirroring: self.mirroring,
                });
                reply.insert("dataPort".into(), i64::from(ports.audio).into());
                reply.insert("controlPort".into(), i64::from(ports.control).into());
            }
            _ => return Err(AirPlayError::Unsupported("stream type")),
        }
        reply.insert("type".into(), kind.unwrap_or_default().into());
        Ok(reply)
    }
}

/// The audio a `SETUP` stream describes.
fn stream_config(stream: &Dictionary, key: AudioKey) -> Result<AudioConfig, AirPlayError> {
    let number = |name: &str| {
        let value = stream.get(name).and_then(Value::as_unsigned_integer);
        value.and_then(|value| u32::try_from(value).ok())
    };
    // The AAC configurations below are for this rate, and nothing else is announced.
    if number("sr").is_some_and(|rate| rate != 44_100) {
        return Err(AirPlayError::Unsupported("sample rate"));
    }
    let (codec, frame_len) = match number("ct") {
        Some(1) => (Codec::Pcm, 352),
        Some(2) => {
            let parameters = match number("spf") {
                Some(frame_len) => DEFAULT_ALAC.replacen("352", &frame_len.to_string(), 1),
                None => DEFAULT_ALAC.to_string(),
            };
            return alac_config(&parameters, Some(key));
        }
        Some(4) => (Codec::Aac(AAC_LC_CONFIG.to_vec()), 1024),
        Some(8) => (Codec::Aac(AAC_ELD_CONFIG.to_vec()), 480),
        _ => return Err(AirPlayError::Unsupported("audio codec")),
    };
    Ok(AudioConfig {
        codec,
        sample_rate: 44_100,
        channels: 2,
        frame_len: number("spf").unwrap_or(frame_len),
        key: Some(key),
        delay: Duration::ZERO,
    })
}

fn alac_config(parameters: &str, key: Option<AudioKey>) -> Result<AudioConfig, AirPlayError> {
    let info = alac::StreamInfo::from_sdp_format_parameters(parameters)
        .map_err(|_| AirPlayError::Media("invalid ALAC parameters"))?;
    // The decoder trusts these.
    let supported = info.bit_depth() == 16
        && (1..=2).contains(&info.channels())
        && (1..=8192).contains(&info.max_frames_per_packet())
        && (8_000..=192_000).contains(&info.sample_rate());
    if !supported {
        return Err(AirPlayError::Unsupported("ALAC format"));
    }
    Ok(AudioConfig {
        sample_rate: info.sample_rate(),
        channels: info.channels(),
        frame_len: info.max_frames_per_packet(),
        codec: Codec::Alac(info),
        key,
        delay: Duration::ZERO,
    })
}

/// End the streams named in the request, or without any the whole session.
fn teardown(request: &Request, actions: &mut Vec<Action>) -> Response {
    let body = dictionary(&request.body).unwrap_or_default();
    let Some(streams) = body.get("streams").and_then(Value::as_array) else {
        actions.push(Action::Close);
        return Response::ok().header("Connection", "close");
    };
    for stream in streams.iter().filter_map(Value::as_dictionary) {
        match stream.get("type").and_then(Value::as_signed_integer) {
            Some(STREAM_AUDIO) => actions.push(Action::StopAudio),
            Some(STREAM_VIDEO) => actions.push(Action::StopVideo),
            _ => {}
        }
    }
    Response::ok()
}

fn flush_point(request: &Request) -> Option<u16> {
    let info = request.header("RTP-Info")?;
    let sequence = info
        .split(';')
        .find_map(|part| part.trim().strip_prefix("seq="));
    sequence?.parse().ok()
}

fn port(dictionary: &Dictionary, name: &str) -> Option<u16> {
    let port = dictionary.get(name)?.as_unsigned_integer()?;
    u16::try_from(port).ok().filter(|port| *port != 0)
}

fn plist(reply: &Dictionary) -> Response {
    Response::body(PLIST, plist_bytes(reply))
}

pub fn plist_bytes(dictionary: &Dictionary) -> Vec<u8> {
    let mut out = Vec::new();
    if let Err(error) = plist::to_writer_binary(&mut out, dictionary) {
        tracing::error!(%error, "cannot write a property list");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORTS: Ports = Ports {
        video: 1,
        audio: 2,
        control: 3,
        timing: 4,
    };

    fn request(head: &str, body: &[u8]) -> Request {
        let head = format!("{head}\r\nContent-Length: {}\r\n\r\n", body.len());
        let mut buffer = bytes::BytesMut::from(&[head.as_bytes(), body].concat()[..]);
        let request = crate::rtsp::decode(&mut buffer).expect("valid");
        request.expect("complete")
    }

    fn session() -> Session {
        Session::new(Identity::new("TV", "id"))
    }

    #[test]
    fn unencrypted_audio_starts_with_sdp_and_a_transport_header() {
        let mut session = session();
        let sdp = "v=0\r\nm=audio 0 RTP/AVP 96\r\na=rtpmap:96 AppleLossless\r\n\
                   a=fmtp:96 352 0 16 40 10 14 2 255 0 0 44100\r\n";
        let announce = request("ANNOUNCE rtsp://x/1 RTSP/1.0", sdp.as_bytes());
        assert_eq!(session.handle(&announce, PORTS).0.status, 200);
        let setup = request(
            "SETUP rtsp://x/1 RTSP/1.0\r\n\
             Transport: RTP/AVP/UDP;unicast;mode=record;control_port=6001;timing_port=6002",
            b"",
        );
        let (response, actions) = session.handle(&setup, PORTS);
        let text = String::from_utf8(response.encode(&setup)).expect("text");
        assert!(text.contains("server_port=2;control_port=3;timing_port=4"));
        let [Action::TimingPort(6002), Action::ControlPort(6001), Action::StartAudio {
            config,
            mirroring: false,
        }] = &actions[..]
        else {
            panic!("unexpected {actions:?}");
        };
        assert_eq!((config.frame_len, config.sample_rate), (352, 44_100));
        // Nothing is announced any more.
        assert_eq!(session.handle(&setup, PORTS).0.status, 400);
    }

    #[test]
    fn unusable_audio_is_refused() {
        for (sdp, status) in [
            (
                "a=rtpmap:96 AppleLossless\r\na=rsaaeskey:AAAA\r\na=aesiv:AAAA",
                451,
            ),
            (
                "a=rtpmap:96 AppleLossless\r\na=fmtp:96 4294967295 0 16 40 10 14 2 255 0 0 44100",
                451,
            ),
            (
                "a=rtpmap:96 AppleLossless\r\na=fmtp:96 352 0 24 40 10 14 2 255 0 0 44100",
                451,
            ),
            ("a=rtpmap:96 L16/0/2", 451),
            ("a=rtpmap:96 mpeg4-generic/44100/2", 451),
            ("v=0", 400),
        ] {
            let announce = request("ANNOUNCE rtsp://x/1 RTSP/1.0", sdp.as_bytes());
            let (response, actions) = session().handle(&announce, PORTS);
            assert_eq!((response.status, actions.len()), (status, 0), "{sdp}");
        }
    }

    #[test]
    fn parameters_flush_and_teardown_become_actions() {
        let mut session = session();
        let set = "SET_PARAMETER rtsp://x/1 RTSP/1.0\r\nContent-Type: text/parameters";
        let (_, actions) = session.handle(&request(set, b"volume: -15.000000\r\n"), PORTS);
        assert!(
            matches!(actions[..], [Action::Update(Update::Volume(volume))] if volume.level() == 0.5)
        );
        let get = request("GET_PARAMETER rtsp://x/1 RTSP/1.0", b"volume\r\n");
        assert_eq!(
            session.handle(&get, PORTS).0.body,
            b"volume: -15.000000\r\n"
        );

        let flush = request(
            "FLUSH rtsp://x/1 RTSP/1.0\r\nRTP-Info: seq=65535;rtptime=1",
            b"",
        );
        assert_eq!(
            session.handle(&flush, PORTS).1,
            [Action::Flush(Some(65535))]
        );

        let mut stream = Dictionary::new();
        stream.insert("type".into(), STREAM_VIDEO.into());
        let mut body = Dictionary::new();
        body.insert("streams".into(), Value::Array(vec![stream.into()]));
        let teardown = request("TEARDOWN rtsp://x/1 RTSP/1.0", &plist_bytes(&body));
        assert_eq!(session.handle(&teardown, PORTS).1, [Action::StopVideo]);
        let teardown = request("TEARDOWN rtsp://x/1 RTSP/1.0", b"");
        assert_eq!(session.handle(&teardown, PORTS).1, [Action::Close]);
    }

    #[test]
    fn homekit_pairing_and_video_urls_are_declined() {
        let homekit = request("POST /pair-setup RTSP/1.0\r\nX-Apple-HKP: 3", b"");
        assert_eq!(session().handle(&homekit, PORTS).0.status, 501);
        let play = request("POST /play HTTP/1.1", b"");
        assert_eq!(session().handle(&play, PORTS).0.status, 404);
    }
}
