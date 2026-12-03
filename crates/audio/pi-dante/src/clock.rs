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
