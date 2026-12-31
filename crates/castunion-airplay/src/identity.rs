//! How the receiver presents itself: the mDNS records and `/info`.

use castunion_discovery::Service;
use plist::{Dictionary, Value};

use crate::pairing::{digest_prefix, Identity as PairingIdentity};
use crate::rtsp::Request;

pub const VERSION: &str = "220.68";
/// The third-generation Apple TV, the last one to accept this legacy protocol.
const MODEL: &str = "AppleTV3,2";
/// Mirroring and audio, but no video URLs, with legacy pairing.
const FEATURES: u32 = 0x5A7F_FEE6;
/// Mirroring (bit 7) and FairPlay (bit 14), which need the `fairplay` feature.
const FAIRPLAY_FEATURES: u32 = 1 << 7 | 1 << 14;
const STATUS_FLAGS: i64 = 0x44;

#[derive(Clone)]
pub struct Identity {
    pub name: String,
    /// In the form of a MAC address.
    device_id: String,
    /// A UUID.
    pairing_id: String,
    pub pairing: PairingIdentity,
}

impl Identity {
    /// `device_id` is any string unique to this receiver.
    pub fn new(name: &str, device_id: &str) -> Self {
        let mut mac = digest_prefix(&[b"castunion-airplay-mac", device_id.as_bytes()]);
        // Locally administered, so it cannot collide with real hardware.
        mac[0] = mac[0] & 0xfc | 2;
        let mac: Vec<String> = mac[..6].iter().map(|byte| format!("{byte:02X}")).collect();
        Self {
            name: name.to_string(),
            device_id: mac.join(":"),
            pairing_id: device_id.to_string(),
            pairing: PairingIdentity::from_seed(device_id),
        }
    }

    fn features() -> u32 {
        if cfg!(feature = "fairplay") {
            FEATURES
        } else {
            FEATURES & !FAIRPLAY_FEATURES
        }
    }

    fn public_key(&self) -> String {
        hex::encode(self.pairing.public_key())
    }

    fn airplay_txt(&self) -> Vec<(&'static str, String)> {
        vec![
            ("deviceid", self.device_id.clone()),
            ("features", format!("0x{:X}", Self::features())),
            ("pw", "false".into()),
            ("flags", "0x4".into()),
            ("model", MODEL.into()),
            ("pk", self.public_key()),
            ("pi", self.pairing_id.clone()),
            ("srcvers", VERSION.into()),
            ("vv", "2".into()),
        ]
    }

    fn raop_txt(&self) -> Vec<(&'static str, String)> {
        let encryption = if cfg!(feature = "fairplay") {
            "0,3,5"
        } else {
            "0"
        };
        vec![
            ("txtvers", "1".into()),
            ("ch", "2".into()),
            ("cn", "0,1,2,3".into()),
            ("da", "true".into()),
            ("et", encryption.into()),
            ("ft", format!("0x{:X}", Self::features())),
            ("md", "0,1,2".into()),
            ("am", MODEL.into()),
            ("pk", self.public_key()),
            ("pw", "false".into()),
            ("sf", "0x4".into()),
            ("sr", "44100".into()),
            ("ss", "16".into()),
            ("sv", "false".into()),
            ("tp", "UDP".into()),
            ("vn", "65537".into()),
            ("vs", VERSION.into()),
            ("vv", "2".into()),
        ]
    }

    pub fn services(&self, port: u16) -> Vec<Service> {
        let mac = self.device_id.replace(':', "");
        vec![
            Service {
                service_type: "_airplay._tcp",
                instance: truncated(&self.name, 63),
                port,
                txt: self.airplay_txt(),
            },
            Service {
                service_type: "_raop._tcp",
                instance: truncated(&format!("{mac}@{}", self.name), 63),
                port,
                txt: self.raop_txt(),
            },
        ]
    }

    /// Answer `/info`, either in full or with the TXT records asked for.
    pub fn info(&self, request: &Request) -> Dictionary {
        let query = dictionary(&request.body).unwrap_or_default();
        let mut reply = Dictionary::new();
        if let Some(Value::Array(wanted)) = query.get("qualifier") {
            for name in wanted.iter().filter_map(Value::as_string) {
                let record = match name {
                    "txtAirPlay" => self.airplay_txt(),
                    "txtRAOP" => self.raop_txt(),
                    _ => continue,
                };
                reply.insert(name.into(), Value::Data(txt_record(&record)));
            }
            return reply;
        }
        let mut set = |key: &str, value: Value| reply.insert(key.into(), value);
        set("deviceID", self.device_id.clone().into());
        set("macAddress", self.device_id.clone().into());
        set("name", self.name.clone().into());
        set("model", MODEL.into());
        set("sourceVersion", VERSION.into());
        set("features", i64::from(Self::features()).into());
        set("statusFlags", STATUS_FLAGS.into());
        set("pi", self.pairing_id.clone().into());
        set("pk", Value::Data(self.pairing.public_key().to_vec()));
        set("vv", 2.into());
        set("keepAliveLowPower", 1.into());
        set("keepAliveSendStatsAsBody", true.into());
        set("initialVolume", Value::Real(0.0));
        set("audioFormats", audio_formats());
        set("audioLatencies", audio_latencies());
        set("displays", Value::Array(vec![self.display().into()]));
        reply
    }

    fn display(&self) -> Dictionary {
        let mut display = Dictionary::new();
        let mut set = |key: &str, value: Value| display.insert(key.into(), value);
        set("uuid", self.pairing_id.clone().into());
        for (key, pixels) in [("width", 1920), ("height", 1080)] {
            set(key, pixels.into());
            set(&format!("{key}Pixels"), pixels.into());
            set(&format!("{key}Physical"), 0.into());
        }
        set("refreshRate", Value::Real(1.0 / 60.0));
        set("maxFPS", 60.into());
        set("overscanned", false.into());
        set("rotation", false.into());
        set("features", 14.into());
        display
    }
}

fn audio_formats() -> Value {
    let formats = [100, 101].map(|kind| {
        let mut format = Dictionary::new();
        format.insert("type".into(), kind.into());
        format.insert("audioInputFormats".into(), 0x03ff_fffc.into());
        format.insert("audioOutputFormats".into(), 0x03ff_fffc.into());
        Value::Dictionary(format)
    });
    Value::Array(formats.to_vec())
}

fn audio_latencies() -> Value {
    let latencies = [100, 101].map(|kind| {
        let mut latency = Dictionary::new();
        latency.insert("type".into(), kind.into());
        latency.insert("audioType".into(), "default".into());
        latency.insert("inputLatencyMicros".into(), 0.into());
        latency.insert("outputLatencyMicros".into(), 0.into());
        Value::Dictionary(latency)
    });
    Value::Array(latencies.to_vec())
}

/// Read a property list whose top level is a dictionary.
pub fn dictionary(body: &[u8]) -> Option<Dictionary> {
    Value::from_reader(std::io::Cursor::new(body))
        .ok()?
        .into_dictionary()
}

/// TXT strings as DNS puts them on the wire.
fn txt_record(entries: &[(&str, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (key, value) in entries {
        let entry = format!("{key}={value}");
        if let Ok(len) = u8::try_from(entry.len()) {
            out.push(len);
            out.extend_from_slice(entry.as_bytes());
        }
    }
    out
}

/// At most `max` bytes, without cutting a character apart.
fn truncated(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_carry_a_stable_local_mac() {
        let identity = Identity::new("Küche [CastUnion]", "id-1");
        let services = identity.services(7000);
        let (mac, name) = services[1].instance.split_once('@').expect("mac@name");
        assert_eq!((mac.len(), name), (12, "Küche [CastUnion]"));
        assert_eq!(u8::from_str_radix(&mac[..2], 16).expect("hex") & 3, 2);
        assert_eq!(
            identity.services(7000),
            Identity::new(&identity.name, "id-1").services(7000)
        );
        assert_ne!(
            services[1],
            Identity::new(&identity.name, "id-2").services(7000)[1]
        );
        assert_eq!(truncated("aäb", 2), "a");
    }

    #[test]
    fn info_answers_in_full_or_with_a_txt_record() {
        let identity = Identity::new("TV", "id-1");
        let full = identity.info(&Request::default());
        assert_eq!(full.get("name").and_then(Value::as_string), Some("TV"));
        assert!(full.contains_key("displays"));

        let mut query = Dictionary::new();
        query.insert("qualifier".into(), Value::Array(vec!["txtRAOP".into()]));
        let mut request = Request::default();
        request.body = crate::session::plist_bytes(&query).into();
        let reply = identity.info(&request);
        assert_eq!(reply.len(), 1);
        let record = reply.get("txtRAOP").and_then(Value::as_data).expect("data");
        assert!(record.starts_with(b"\x09txtvers=1\x04ch=2"));
    }
}
