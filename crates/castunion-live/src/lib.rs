//! Live playback: a mirrored screen or streamed audio, frame by frame.
//!
//! A receiver that gets frames instead of a media URL opens a link with [`listen`] and
//! announces its URL to the player as media of type [`CONTENT_TYPE`]. Every frame is
//! sent with the moment it is due, so audio and video stay together and close to live.

#![forbid(unsafe_code)]

mod link;

pub use link::{listen, AudioFormat, AudioSender, NowPlaying, Packet, PlayerLink, Video};
pub use link::{
    HEADER_LEN, KIND_ARTWORK, KIND_AUDIO, KIND_AUDIO_FORMAT, KIND_CONFIG, KIND_NOW_PLAYING,
    KIND_VIDEO,
};

/// Content type of the frame stream handed to the player.
pub const CONTENT_TYPE: &str = "application/x-castunion-mirror";
