use inferno_aoip::device_server::clock_status::ClockRole;
use inferno_aoip::device_server::{DeviceServer, MediaClock, RealTimeClockReceiver};
use std::sync::{Arc, OnceLock};

pub const SAMPLE_RATE: u32 = 48000;

/// Media clock for one audio thread. Positions are relative to a shared start time.
pub struct Clock {
    receiver: RealTimeClockReceiver,
    media: MediaClock,
    start: Arc<OnceLock<usize>>,
}

impl Clock {
    /// Must be called inside the Tokio runtime.
    pub fn new(server: &DeviceServer, start: Arc<OnceLock<usize>>) -> Self {
        let mut c = Self {
            receiver: server.get_realtime_clock_receiver(),
            media: MediaClock::new(false),
            start,
        };
        c.refresh();
        c
    }

    fn refresh(&mut self) {
        self.receiver.update();
        if let Some(overlay) = self.receiver.get() {
            self.media.update_overlay(*overlay);
        }
    }

    pub fn absolute(&mut self) -> Option<usize> {
        self.refresh();
        self.media.wrapping_now_in_timebase(SAMPLE_RATE as u64)
    }

    /// Ring position now, or `None` until the network clock is known.
    pub fn position(&mut self) -> Option<usize> {
        let now = self.absolute()?;
        self.start.get().map(|s| now.wrapping_sub(*s))
    }
}

/// This device's part in the network clock, from the document the clock service serves.
pub fn role(clock: &serde_json::Value) -> Option<ClockRole> {
    let i = &clock["instance"];
    let leader = || -> Option<[u8; 8]> {
        let id = i["parent_ds"]["grandmaster_identity"].as_array()?;
        let bytes: Vec<u8> = id.iter().map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect::<Option<_>>()?;
        bytes.try_into().ok()
    };
    match i["port_ds"][0]["port_state"].as_str()? {
        "Slave" => Some(ClockRole::Follower { leader: leader()? }),
        "Uncalibrated" => Some(ClockRole::Uncalibrated { leader: leader()? }),
        "Master" => Some(ClockRole::Leader),
        "Listening" => Some(ClockRole::Listening),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc(state: &str) -> serde_json::Value {
        json!({"instance": {
            "port_ds": [{"port_state": state}],
            "default_ds": {"clock_identity": [136, 162, 158, 162, 149, 107, 0, 0]},
            "parent_ds": {"grandmaster_identity": [0, 29, 193, 0, 98, 76, 0, 0]},
        }})
    }

    #[test]
    fn role_from_the_clock_service() {
        let wing = [0, 29, 193, 0, 98, 76, 0, 0];
        assert_eq!(role(&doc("Slave")), Some(ClockRole::Follower { leader: wing }));
        assert_eq!(role(&doc("Uncalibrated")), Some(ClockRole::Uncalibrated { leader: wing }));
        assert_eq!(role(&doc("Master")), Some(ClockRole::Leader));
        assert_eq!(role(&doc("Listening")), Some(ClockRole::Listening));
        assert_eq!(role(&doc("Faulty")), None);
        assert_eq!(role(&json!({})), None);
    }

    #[test]
    fn a_follower_needs_a_whole_leader_identity() {
        let mut d = doc("Slave");
        d["instance"]["parent_ds"]["grandmaster_identity"] = json!([0, 29, 193]);
        assert_eq!(role(&d), None);
    }
}
