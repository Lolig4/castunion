//! Places both streams' frames on one local timeline.
//!
//! Audio and video count RTP ticks from unrelated starting points, so on their own
//! they cannot be synchronized. The sender's RTCP reports tie each stream's ticks to
//! its wall clock; [`SenderClock`] ties that wall clock to ours.
//!
//! All times are microseconds on the session's local clock.

/// Estimates the offset between the sender's wall clock and the local one.
#[derive(Debug, Default)]
pub struct SenderClock {
    offset_us: Option<i64>,
}

impl SenderClock {
    /// Learn from a report sent at `sender_us` and heard at `local_us`.
    ///
    /// The network can only delay a report, so the smallest difference is the most
    /// accurate one. Later, larger ones move the estimate slowly, to follow drift.
    pub fn observe(&mut self, sender_us: i64, local_us: i64) {
        let sample = local_us.wrapping_sub(sender_us);
        self.offset_us = Some(match self.offset_us {
            Some(offset) if sample > offset => offset + (sample - offset) / 128,
            _ => sample,
        });
    }

    fn to_local(&self, sender_us: i64) -> Option<i64> {
        self.offset_us.map(|offset| sender_us.wrapping_add(offset))
    }
}

/// Maps one stream's RTP timestamps to capture times.
#[derive(Debug)]
pub struct StreamClock {
    timebase: i64,
    /// Latest sender report: RTP ticks and sender time of the same instant.
    report: Option<(u32, i64)>,
    /// Until a report arrives: the first frame, taken as captured on arrival.
    first: Option<(u32, i64)>,
}

impl StreamClock {
    pub fn new(timebase: u32) -> Self {
        Self {
            timebase: i64::from(timebase),
            report: None,
            first: None,
        }
    }

    pub fn observe(&mut self, rtp: u32, sender_us: i64) {
        self.report = Some((rtp, sender_us));
    }

    /// Local time at which the frame stamped `rtp` was captured.
    pub fn capture_time(&mut self, rtp: u32, now_us: i64, sender: &SenderClock) -> i64 {
        let reported = self
            .report
            .and_then(|(ticks, sender_us)| Some((ticks, sender.to_local(sender_us)?)));
        let (ticks, at) = reported.unwrap_or_else(|| *self.first.get_or_insert((rtp, now_us)));
        // The tick counter wraps, so only its signed distance means anything.
        let delta = i64::from(rtp.wrapping_sub(ticks) as i32);
        at + delta * 1_000_000 / self.timebase
    }
}

/// Microseconds in a 32.32 fixed-point NTP timestamp.
pub fn ntp_to_us(ntp: u64) -> i64 {
    let seconds = (ntp >> 32) as i64;
    let fraction = ((ntp & 0xffff_ffff) * 1_000_000) >> 32;
    seconds * 1_000_000 + fraction as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_with_unrelated_ticks_share_one_timeline() {
        let mut sender = SenderClock::default();
        let mut video = StreamClock::new(90_000);
        let mut audio = StreamClock::new(48_000);
        // Sender time 5 s is local time 1 s; video ticks are about to wrap.
        sender.observe(5_000_000, 1_000_000);
        video.observe(u32::MAX - 44_999, 5_000_000);
        audio.observe(7_000, 5_000_000);

        assert_eq!(video.capture_time(45_000, 0, &sender), 2_000_000);
        assert_eq!(audio.capture_time(7_000 + 48_000, 0, &sender), 2_000_000);
        assert_eq!(audio.capture_time(7_000 - 4_800, 0, &sender), 900_000);
    }

    #[test]
    fn first_frame_anchors_a_stream_without_reports() {
        let sender = SenderClock::default();
        let mut clock = StreamClock::new(90_000);
        assert_eq!(clock.capture_time(900, 40_000, &sender), 40_000);
        assert_eq!(clock.capture_time(9_900, 999_000, &sender), 140_000);
    }

    #[test]
    fn a_delayed_report_barely_moves_the_offset() {
        let mut sender = SenderClock::default();
        sender.observe(0, 1_000);
        sender.observe(0, 129_000);
        assert_eq!(sender.to_local(0), Some(2_000));
        sender.observe(0, 500);
        assert_eq!(sender.to_local(0), Some(500));
    }

    #[test]
    fn ntp_fraction_becomes_microseconds() {
        assert_eq!(ntp_to_us((3 << 32) | 0x8000_0000), 3_500_000);
    }
}
