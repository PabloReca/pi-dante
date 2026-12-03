use crate::{MediaRing, RateController, Resampler};

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub sample_rate: u32,
    /// Distance kept between the bridge and the media clock, in frames.
    pub target: usize,
    /// Position error that forces a jump instead of a slow correction, in frames.
    pub resync_threshold: usize,
}

fn signed_diff(a: usize, b: usize) -> f64 {
    a.wrapping_sub(b) as isize as f64
}

struct Core {
    config: Config,
    resampler: Resampler,
    controller: RateController,
    position: Option<usize>,
    step: f64,
    resyncs: u64,
    scratch: Vec<i32>,
}

impl Core {
    fn new(channels: usize, config: Config) -> Self {
        Self {
            config,
            resampler: Resampler::new(channels),
            controller: RateController::new(config.sample_rate),
            position: None,
            step: 1.0,
            resyncs: 0,
            scratch: Vec::new(),
        }
    }

    fn stop(&mut self) {
        self.position = None;
        self.resampler.reset();
    }
}

/// Local device to network: writes into the ring ahead of the network transmitter.
pub struct DeviceToNet(Core);

impl DeviceToNet {
    pub fn new(channels: usize, config: Config) -> Self {
        Self(Core::new(channels, config))
    }

    /// `queued` is the number of frames captured by the device but not read yet.
    pub fn process(&mut self, input: &[i32], now: usize, queued: usize, ring: &MediaRing) {
        let c = &mut self.0;
        let frames = input.len() / ring.channels();
        c.resampler.push(input);
        c.scratch.clear();
        let produced = c.resampler.pull(c.step, usize::MAX, &mut c.scratch);
        let target = c.config.target;

        // Where the last captured frame would land if everything were written now.
        let behind = queued as f64 + c.resampler.pending();
        let mut pos = c
            .position
            .unwrap_or_else(|| now.wrapping_add(target).wrapping_sub(produced + behind as usize));
        let mut error = signed_diff(pos.wrapping_add(produced), now) + behind - target as f64;
        if error.abs() > c.config.resync_threshold as f64 {
            pos = now.wrapping_add(target).wrapping_sub(produced + behind as usize);
            error = 0.0;
            c.controller.resync();
            c.resyncs += 1;
        }
        ring.write(pos, &c.scratch);
        c.position = Some(pos.wrapping_add(produced));
        // Too far ahead: consume more input per output frame.
        c.step = 1.0 + c.controller.update(error, frames);
    }

    /// The device went away.
    pub fn stop(&mut self) {
        self.0.stop();
        self.0.controller.resync();
    }

    pub fn drift_ppm(&self) -> f64 {
        self.0.controller.drift_ppm()
    }

    pub fn resyncs(&self) -> u64 {
        self.0.resyncs
    }
}

/// Network to local device: reads from the ring behind the network receiver.
pub struct NetToDevice(Core);

impl NetToDevice {
    pub fn new(channels: usize, config: Config) -> Self {
        Self(Core::new(channels, config))
    }

    /// `queued` is the number of frames the device has not played yet. Fills `output`.
    pub fn process(&mut self, output: &mut Vec<i32>, frames: usize, now: usize, queued: usize, ring: &MediaRing) {
        let c = &mut self.0;
        let target = c.config.target as f64;
        let needed = c.resampler.input_needed(frames, c.step);
        // Total delay after this block: buffered in the resampler and device, plus ring distance.
        let buffered = queued as f64 + c.resampler.pending();
        let start = |buffered: f64| now.wrapping_sub((target - buffered).round() as isize as usize);
        let mut pos = c.position.unwrap_or_else(|| start(buffered));
        let mut error = signed_diff(now, pos) + buffered - target;
        if error.abs() > c.config.resync_threshold as f64 {
            pos = start(buffered);
            error = 0.0;
            c.controller.resync();
            c.resyncs += 1;
        }
        // Too much delay: consume faster.
        c.step = 1.0 + c.controller.update(error, frames);
        let needed = needed.max(c.resampler.input_needed(frames, c.step));
        c.scratch.resize(needed * ring.channels(), 0);
        ring.take(pos, &mut c.scratch);
        c.position = Some(pos.wrapping_add(needed));
        c.resampler.push(&c.scratch);
        output.clear();
        c.resampler.pull(c.step, frames, output);
    }

    pub fn stop(&mut self) {
        self.0.stop();
        self.0.controller.resync();
    }

    pub fn drift_ppm(&self) -> f64 {
        self.0.controller.drift_ppm()
    }

    pub fn resyncs(&self) -> u64 {
        self.0.resyncs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;
    use std::sync::atomic::Ordering;

    const FS: f64 = 48000.0;
    const PERIOD: usize = 96;
    const EPOCH: usize = usize::MAX - 1_000_000; // media positions wrap during the test

    struct Rng(u64);
    impl Rng {
        /// Uniform in 0..1.
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// Wake-up delay: mostly small, sometimes 2 ms.
    fn jitter(rng: &mut Rng) -> f64 {
        if rng.next() < 0.01 {
            rng.next() * 0.002
        } else {
            rng.next() * 0.0002
        }
    }

    fn config() -> Config {
        Config {
            sample_rate: 48000,
            target: 480,
            resync_threshold: 960,
        }
    }

    fn now_at(t: f64) -> usize {
        EPOCH.wrapping_add((t * FS) as usize)
    }

    /// Phase error of a tone in radians against a best-fit line, checked for jumps.
    fn max_step_glitch(x: &[f64], hz: f64) -> f64 {
        // For a sine, x[n+1] + x[n-1] = 2 cos(w) x[n]. A dropped or repeated frame breaks it.
        let k = 2.0 * (2.0 * PI * hz / FS).cos();
        x.windows(3).map(|w| (w[2] + w[0] - k * w[1]).abs()).fold(0.0, f64::max)
    }

    fn device_to_net(ppm: f64, seconds: f64) -> (f64, u64, f64) {
        let dev = FS * (1.0 + ppm * 1e-6);
        let ring = MediaRing::new(1, 65536);
        let mut b = DeviceToNet::new(1, config());
        let mut rng = Rng(88172645463325252);
        let hz = 997.0;
        let mut glitch: f64 = 0.0;
        let mut checked = EPOCH.wrapping_add((20.0 * FS) as usize);
        let blocks = (seconds * dev) as usize / PERIOD;
        for k in 0..blocks {
            let ready = ((k + 1) * PERIOD) as f64 / dev;
            let t = ready + jitter(&mut rng);
            let queued = ((t - ready) * dev) as usize;
            let input: Vec<i32> = (0..PERIOD)
                .map(|i| ((2.0 * PI * hz / FS * (k * PERIOD + i) as f64).sin() * 1e9) as i32)
                .collect();
            b.process(&input, now_at(t), queued, &ring);
            // Like the transmitter, read one 32-frame packet past the media clock. Anything
            // not written by then is lost.
            let read_to = now_at(t).wrapping_add(32);
            while signed_diff(read_to, checked) >= 34.0 {
                let x: Vec<f64> = (0..34)
                    .map(|i| ring.channel(0)[checked.wrapping_add(i) & 65535].load(Ordering::Relaxed) as f64 / 1e9)
                    .collect();
                glitch = glitch.max(max_step_glitch(&x, hz * (1.0 + ppm * 1e-6)));
                checked = checked.wrapping_add(32);
            }
        }
        (b.drift_ppm(), b.resyncs(), glitch)
    }

    fn net_to_device(ppm: f64, seconds: f64) -> (f64, u64, f64) {
        let dev = FS * (1.0 + ppm * 1e-6);
        let ring = MediaRing::new(1, 65536);
        let mut b = NetToDevice::new(
            1,
            Config {
                target: 240 + 3 * PERIOD,
                ..config()
            },
        );
        let mut rng = Rng(362436069);
        let hz = 997.0;
        let mut written = EPOCH.wrapping_sub(2000);
        let mut out = Vec::new();
        let mut tail: Vec<f64> = Vec::new();
        let mut glitch: f64 = 0.0;
        let blocks = (seconds * dev) as usize / PERIOD;
        for k in 0..blocks {
            let due = (k * PERIOD) as f64 / dev;
            let t = due + jitter(&mut rng);
            let now = now_at(t);
            while signed_diff(now, written) > 0.0 {
                let n = signed_diff(written, EPOCH);
                ring.write(written, &[((2.0 * PI * hz / FS * n).sin() * 1e9) as i32]);
                written = written.wrapping_add(1);
            }
            let queued = 2 * PERIOD - ((t - due) * dev) as usize;
            b.process(&mut out, PERIOD, now, queued, &ring);
            assert_eq!(out.len(), PERIOD);
            if due > 20.0 {
                tail.extend(out.iter().map(|s| *s as f64 / 1e9));
                glitch = glitch.max(max_step_glitch(&tail, hz / (1.0 + ppm * 1e-6)));
                tail.drain(..tail.len() - 2);
            }
        }
        (b.drift_ppm(), b.resyncs(), glitch)
    }

    #[test]
    fn device_to_net_follows_drift_without_glitches() {
        for ppm in [-200.0, -20.0, 0.0, 50.0, 200.0] {
            let (drift, resyncs, glitch) = device_to_net(ppm, 120.0);
            assert_eq!(resyncs, 0, "{ppm} ppm");
            assert!((drift - ppm).abs() < 5.0, "{ppm} ppm: learned {drift:.2}");
            assert!(glitch < 1e-4, "{ppm} ppm: glitch {glitch:e}");
        }
    }

    #[test]
    fn net_to_device_follows_drift_without_glitches() {
        for ppm in [-200.0, -20.0, 0.0, 50.0, 200.0] {
            let (drift, resyncs, glitch) = net_to_device(ppm, 120.0);
            assert_eq!(resyncs, 0, "{ppm} ppm");
            assert!((drift + ppm).abs() < 5.0, "{ppm} ppm: learned {drift:.2}");
            assert!(glitch < 1e-4, "{ppm} ppm: glitch {glitch:e}");
        }
    }

    #[test]
    fn clock_jump_resyncs_once() {
        let ring = MediaRing::new(2, 65536);
        let mut b = DeviceToNet::new(2, config());
        let input = vec![0; PERIOD * 2];
        for k in 0..2000usize {
            let jump = if k >= 1000 { 10_000_000 } else { 0 };
            b.process(&input, EPOCH.wrapping_add(k * PERIOD + jump), 0, &ring);
        }
        assert_eq!(b.resyncs(), 1);
    }

    #[test]
    fn unplug_and_replug_keeps_running() {
        let ring = MediaRing::new(1, 65536);
        let mut b = DeviceToNet::new(1, config());
        let input = vec![1; PERIOD];
        for k in 0..500usize {
            b.process(&input, k * PERIOD, 0, &ring);
        }
        b.stop();
        for k in 100_000..100_500usize {
            b.process(&input, k * PERIOD, 0, &ring);
        }
        assert_eq!(b.resyncs(), 0);
    }

    #[test]
    fn taken_audio_never_repeats() {
        let ring = MediaRing::new(1, 1024);
        ring.write(10, &[7; 50]);
        let mut x = [0; 50];
        ring.take(10, &mut x);
        assert_eq!(x, [7; 50]);
        ring.take(10 + 1024, &mut x);
        assert_eq!(x, [0; 50]);
    }
}
