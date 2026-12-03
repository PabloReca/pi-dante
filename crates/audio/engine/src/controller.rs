/// PI controller that turns a buffer position error into a rate correction.
///
/// The error is low-pass filtered first, so wake-up jitter does not become pitch jitter.
pub struct RateController {
    rate: f64,
    filtered: Option<f64>,
    integral: f64,
    elapsed: f64,
}

/// Largest correction, as a ratio. USB clocks are within 500 ppm.
const MAX_CORRECTION: f64 = 1e-3;
const FAST_TIME_CONSTANT: f64 = 2.0;
const SLOW_TIME_CONSTANT: f64 = 15.0;
const ACQUIRE_SECONDS: f64 = 15.0;

impl RateController {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            rate: sample_rate as f64,
            filtered: None,
            integral: 0.0,
            elapsed: 0.0,
        }
    }

    /// Forget the position error but keep the learned drift.
    pub fn resync(&mut self) {
        self.filtered = None;
        self.elapsed = 0.0;
    }

    /// `error` in frames, `frames` processed since the last update. Returns the correction ratio.
    pub fn update(&mut self, error: f64, frames: usize) -> f64 {
        let dt = frames as f64 / self.rate;
        self.elapsed += dt;
        let blend = ((self.elapsed - ACQUIRE_SECONDS) / ACQUIRE_SECONDS).clamp(0.0, 1.0);
        let tc = FAST_TIME_CONSTANT + (SLOW_TIME_CONSTANT - FAST_TIME_CONSTANT) * blend;
        let alpha = (dt / (tc / 8.0)).min(1.0);
        let previous = self.filtered.unwrap_or(error);
        let filtered = previous + alpha * (error - previous);
        self.filtered = Some(filtered);

        let kp = 1.0 / (self.rate * tc);
        let ki = kp / (4.0 * tc);
        self.integral = (self.integral + ki * filtered * dt).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        (kp * filtered + self.integral).clamp(-MAX_CORRECTION, MAX_CORRECTION)
    }

    /// Learned clock difference, in parts per million.
    pub fn drift_ppm(&self) -> f64 {
        self.integral * 1e6
    }
}
