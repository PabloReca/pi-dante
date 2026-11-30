//! Threads that move audio between the local device and the rings.
//!
//! The device may come and go; the network side keeps running.

use crate::{clock::{Clock, SAMPLE_RATE}, pcm::Pcm};
use log::{info, warn};
use pi_dante_engine::{Config, DeviceToNet, MediaRing, NetToDevice};
use std::{sync::Arc, thread::sleep, time::{Duration, Instant}};

const PERIOD: usize = 96;
const BUFFER: usize = PERIOD * 8;
/// Frames kept queued in the playback device.
const PLAYBACK_FILL: usize = PERIOD * 3;
const RETRY: Duration = Duration::from_secs(1);
const REPORT: Duration = Duration::from_secs(30);

fn bridge_config(target: usize) -> Config {
    Config { sample_rate: SAMPLE_RATE, target, resync_threshold: 960 }
}

/// Run `session` forever, reopening the device after errors.
fn forever(what: &str, mut session: impl FnMut() -> Result<(), String>) {
    let mut last = String::new();
    loop {
        if let Err(e) = session() {
            if e != last {
                warn!("{what}: {e}; retrying");
                last = e;
            }
        }
        sleep(RETRY);
    }
}

pub fn capture(device: String, mut clock: Clock, ring: Arc<MediaRing>) {
    let channels = ring.channels();
    let mut bridge = DeviceToNet::new(channels, bridge_config(crate::TX_LEAD));
    let mut buf = vec![0i32; PERIOD * channels];
    forever("capture", || {
        bridge.stop();
        let pcm = Pcm::open(&device, true, channels, SAMPLE_RATE, PERIOD, BUFFER)?;
        pcm.start()?;
        info!("capture: {device} open");
        let mut active = false;
        let mut report = Instant::now();
        loop {
            if !pcm.wait(200)? {
                if active {
                    info!("capture: host stopped sending");
                    active = false;
                    bridge.stop();
                }
                continue;
            }
            let n = pcm.read(&mut buf)?;
            let queued = pcm.available()?;
            let Some(now) = clock.position() else {
                bridge.stop();
                continue;
            };
            if !active {
                info!("capture: receiving from host");
                active = true;
            }
            bridge.process(&buf[..n * channels], now, queued, &ring);
            if report.elapsed() > REPORT {
                info!("capture: drift {:+.1} ppm, {} resyncs", bridge.drift_ppm(), bridge.resyncs());
                report = Instant::now();
            }
        }
    });
}

pub fn playback(device: String, mut clock: Clock, ring: Arc<MediaRing>) {
    let channels = ring.channels();
    let mut bridge = NetToDevice::new(channels, bridge_config(PLAYBACK_FILL + 240));
    let mut out = Vec::new();
    forever("playback", || {
        bridge.stop();
        let pcm = Pcm::open(&device, false, channels, SAMPLE_RATE, PERIOD, BUFFER)?;
        info!("playback: {device} open");
        // Start with the normal fill level, so the delay is right from the first block.
        pcm.write(&vec![0; PLAYBACK_FILL * channels])?;
        pcm.start()?;
        let mut report = Instant::now();
        let mut stalled = Instant::now();
        loop {
            let queued = BUFFER.saturating_sub(pcm.available()?);
            if queued > PLAYBACK_FILL - PERIOD {
                if stalled.elapsed() > Duration::from_millis(500) {
                    bridge.stop(); // the host is not reading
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
            pcm.write(&out)?;
            if report.elapsed() > REPORT {
                info!("playback: drift {:+.1} ppm, {} resyncs", bridge.drift_ppm(), bridge.resyncs());
                report = Instant::now();
            }
        }
    });
}
