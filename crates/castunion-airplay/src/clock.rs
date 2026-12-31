//! Relates the sender's clock to ours, NTP style.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

const NS_PER_S: i64 = 1_000_000_000;
/// Apple counts some timestamps from 1970 or from boot and others from 1900.
const SECONDS_1900_TO_1970: i64 = 2_208_988_800;
/// A timestamp further away than this belongs to another clock.
const PLAUSIBLE: i64 = 30 * NS_PER_S;
const SAMPLES: usize = 8;
const REQUEST: u8 = 0xd2;
const REPLY: u8 = 0xd3;

pub struct Clock {
    /// Our clock's zero, chosen so that times shortly before it can be expressed.
    base: Instant,
    /// Sender clock minus ours, and the round trip it was measured with.
    samples: Mutex<VecDeque<(i64, i64)>>,
}

impl Clock {
    pub fn new(base: Instant) -> Self {
        Self {
            base,
            samples: Mutex::new(VecDeque::new()),
        }
    }

    fn ours(&self, now: Instant) -> i64 {
        SECONDS_1900_TO_1970 * NS_PER_S
            + i64::try_from(now.duration_since(self.base).as_nanos()).unwrap_or(0)
    }

    /// A request for the sender's time, to be sent right away.
    pub fn request(&self, now: Instant) -> [u8; 32] {
        let mut packet = [0; 32];
        packet[..4].copy_from_slice(&[0x80, REQUEST, 0, 7]);
        packet[24..].copy_from_slice(&to_ntp(self.ours(now)).to_be_bytes());
        packet
    }

    pub fn on_reply(&self, packet: &[u8], now: Instant) {
        if packet.len() < 32 || packet[1] != REPLY {
            return;
        }
        // Our request left, reached the sender, the reply left there and reached us.
        let [sent, received, replied] =
            [8, 16, 24].map(|at| from_ntp(u64_be(packet, at).unwrap_or(0)));
        let arrived = self.ours(now);
        let round_trip = (arrived - sent) - (replied - received);
        if !(0..NS_PER_S).contains(&round_trip) {
            return;
        }
        let offset = ((received - sent) + (replied - arrived)) / 2;
        let mut samples = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        if samples.len() == SAMPLES {
            samples.pop_front();
        }
        samples.push_back((offset, round_trip));
    }

    /// When it is `timestamp` at the sender; `None` if that cannot be told.
    pub fn to_local(&self, timestamp: u64, now: Instant) -> Option<Instant> {
        let samples = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        // The quickest exchange was the least distorted by the network.
        let (offset, _) = samples.iter().min_by_key(|(_, round_trip)| *round_trip)?;
        let ahead = from_ntp(timestamp) - offset - self.ours(now);
        let epoch = SECONDS_1900_TO_1970 * NS_PER_S;
        let ahead = [ahead, ahead + epoch, ahead - epoch]
            .into_iter()
            .find(|ahead| ahead.abs() < PLAUSIBLE)?;
        shifted(now, ahead)
    }
}

/// `instant` moved by `nanoseconds` in either direction.
pub fn shifted(instant: Instant, nanoseconds: i64) -> Option<Instant> {
    let distance = Duration::from_nanos(nanoseconds.unsigned_abs());
    if nanoseconds < 0 {
        instant.checked_sub(distance)
    } else {
        instant.checked_add(distance)
    }
}

pub fn u64_be(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// NTP time is a fixed-point number: whole seconds, then 32 bits of fraction.
fn from_ntp(ntp: u64) -> i64 {
    let fraction = ((ntp & 0xffff_ffff) * NS_PER_S as u64) >> 32;
    (ntp >> 32) as i64 * NS_PER_S + fraction as i64
}

pub fn to_ntp(nanoseconds: i64) -> u64 {
    let (seconds, rest) = (nanoseconds / NS_PER_S, nanoseconds % NS_PER_S);
    // Rounded up, so that converting back loses nothing.
    (seconds as u64) << 32 | (((rest as u64) << 32).div_ceil(NS_PER_S as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    fn reply(clock: &Clock, sent: Instant, sender: i64, back: Instant) {
        let request = clock.request(sent);
        let mut packet = [0; 32];
        packet[1] = REPLY;
        packet[8..16].copy_from_slice(&request[24..]);
        packet[16..24].copy_from_slice(&to_ntp(sender).to_be_bytes());
        packet[24..].copy_from_slice(&to_ntp(sender).to_be_bytes());
        clock.on_reply(&packet, back);
    }

    #[test]
    fn ntp_conversion_is_lossless() {
        for nanoseconds in [0, 1, 999_999_999, 4_000_000_000 * NS_PER_S + 123_456_789] {
            assert_eq!(from_ntp(to_ntp(nanoseconds)), nanoseconds);
        }
    }

    #[test]
    fn the_quickest_exchange_decides_and_the_epoch_does_not_matter() {
        let base = Instant::now();
        let at = |ms| base + Duration::from_millis(ms);
        let clock = Clock::new(base);
        assert_eq!(clock.to_local(to_ntp(5 * NS_PER_S), at(0)), None);

        // The sender has been up for 5000 s when our clock starts.
        let sender = |ms: i64| 5_000 * NS_PER_S + ms * MS;
        reply(&clock, at(0), sender(100), at(110)); // slow way there
        reply(&clock, at(200), sender(202), at(204));
        let due = clock.to_local(to_ntp(sender(300)), at(250)).expect("known");
        assert_eq!(due, at(300));
        let from_1900 = sender(300) + SECONDS_1900_TO_1970 * NS_PER_S;
        assert_eq!(clock.to_local(to_ntp(from_1900), at(250)), Some(at(300)));
        assert_eq!(clock.to_local(to_ntp(sender(90_000)), at(250)), None);
    }
}
