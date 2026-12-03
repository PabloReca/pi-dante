//! Threads that move audio between the local device and the rings.
//!
//! The device may come and go; the network side keeps running.

use crate::{
    clock::{Clock, SAMPLE_RATE},
    pcm::Pcm,
};
use log::{info, warn};
use pi_dante_control::Stream;
use pi_dante_engine::{Config, DeviceToNet, MediaRing, NetToDevice};
use std::sync::PoisonError;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::sleep,
    time::{Duration, Instant},
};

const PERIOD: usize = 96;
const RETRY: Duration = Duration::from_secs(1);
const REPORT: Duration = Duration::from_secs(30);

pub type Stats = Arc<Mutex<Stream>>;

fn bridge_config(target: usize) -> Config {
    Config {
        sample_rate: SAMPLE_RATE,
        target,
        resync_threshold: 960,
    }
}

/// Run `session` forever, reopening the device after errors.
fn forever(what: &str, stats: &Stats, mut session: impl FnMut() -> Result<(), String>) {
    let mut last = String::new();
    loop {
        if let Err(e) = session() {
            *stats.lock().unwrap_or_else(PoisonError::into_inner) = Stream::default();
            if e != last {
                warn!("{what}: {e}; retrying");
                last = e;
            }
        }
        sleep(RETRY);
    }
}

fn report(what: &str, last: &mut Instant, s: &Stream) {
    if last.elapsed() > REPORT {
        info!("{what}: drift {:+.1} ppm, {} resyncs, {} dropouts", s.drift_ppm, s.resyncs, s.xruns);
        *last = Instant::now();
    }
}

/// `latency` is the safety margin in frames.
/// While `tone` is on, the oscillator owns the ring and the computer's audio is dropped.
pub fn capture(device: String, latency: usize, mut clock: Clock, ring: Arc<MediaRing>, stats: Stats, tone: Arc<AtomicBool>) {
    let channels = ring.channels();
    let mut bridge = DeviceToNet::new(channels, bridge_config(crate::TX_LEAD));
    let mut buf = vec![0i32; PERIOD * channels];
    forever("capture", &stats, || {
        bridge.stop();
        let pcm = Pcm::open(&device, true, channels, SAMPLE_RATE, PERIOD, latency * 4)?;
        pcm.start()?;
        info!("capture: {device} open");
        let mut s = Stream {
            open: true,
            ..Default::default()
        };
        let mut last = Instant::now();
        loop {
            *stats.lock().unwrap_or_else(PoisonError::into_inner) = s.clone();
            let step = pcm
                .wait(200)
                .and_then(|ready| if ready { pcm.read(&mut buf).map(Some) } else { Ok(None) });
            let n = match step {
                Ok(Some(n)) => n,
                Ok(None) => {
                    if s.active {
                        info!("capture: host stopped sending");
                        s.active = false;
                        bridge.stop();
                    }
                    continue;
                }
                Err(e) if e.is_xrun() => {
                    s.xruns += 1;
                    bridge.stop();
                    pcm.reset()?;
                    pcm.start()?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            // An overrun here shows up in the next read.
            let queued = pcm.available().unwrap_or(0);
            let Some(now) = clock.position() else {
                bridge.stop();
                continue;
            };
            if !s.active {
                info!("capture: receiving from host");
                s.active = true;
            }
            if tone.load(Ordering::Relaxed) {
                // Starts again from the current position when the oscillator stops.
                bridge.stop();
                continue;
            }
            bridge.process(&buf[..n * channels], now, queued, &ring);
            s.drift_ppm = bridge.drift_ppm();
            s.resyncs = bridge.resyncs();
            report("capture", &mut last, &s);
        }
    });
}

/// `latency` is the number of frames kept queued in the device.
pub fn playback(device: String, latency: usize, mut clock: Clock, ring: Arc<MediaRing>, stats: Stats) {
    let channels = ring.channels();
    let fill = latency.max(PERIOD * 3);
    let buffer = fill * 4;
    let mut bridge = NetToDevice::new(channels, bridge_config(fill + 240));
    let mut out = Vec::new();
    forever("playback", &stats, || {
        bridge.stop();
        let pcm = Pcm::open(&device, false, channels, SAMPLE_RATE, PERIOD, buffer)?;
        info!("playback: {device} open");
        // Start with the normal fill level, so the delay is right from the first block.
        let begin = || -> Result<(), String> {
            pcm.write(&vec![0; fill * channels])?;
            pcm.start()?;
            Ok(())
        };
        begin()?;
        let mut s = Stream {
            open: true,
            ..Default::default()
        };
        let mut last = Instant::now();
        let mut stalled = Instant::now();
        loop {
            *stats.lock().unwrap_or_else(PoisonError::into_inner) = s.clone();
            let available = match pcm.available() {
                Ok(n) => n,
                Err(e) if e.is_xrun() => {
                    s.xruns += 1;
                    bridge.stop();
                    pcm.reset()?;
                    begin()?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let queued = pcm.buffer().saturating_sub(available);
            if queued > fill - PERIOD {
                if stalled.elapsed() > Duration::from_millis(500) {
                    bridge.stop(); // the host is not reading
                    s.active = false;
                }
                sleep(Duration::from_micros(500));
                continue;
            }
            stalled = Instant::now();
            match clock.position() {
                Some(now) => bridge.process(&mut out, PERIOD, now, queued, &ring),
                None => {
                    bridge.stop();
                    out.clear();
                    out.resize(PERIOD * channels, 0);
                }
            }
            match pcm.write(&out) {
                Ok(_) => {}
                Err(e) if e.is_xrun() => continue, // handled above
                Err(e) => return Err(e.into()),
            }
            s.active = true;
            s.drift_ppm = bridge.drift_ppm();
            s.resyncs = bridge.resyncs();
            report("playback", &mut last, &s);
        }
    });
}
