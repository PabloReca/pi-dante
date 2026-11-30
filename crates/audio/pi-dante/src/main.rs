mod clock;
mod config;
mod follow;
#[cfg(target_os = "linux")]
mod pcm;
#[cfg(target_os = "linux")]
mod usb;

use clap::{Parser, Subcommand};
use clock::{Clock, SAMPLE_RATE};
use config::{Config, Mode};
use follow::follow;
use inferno_aoip::device_server::{DeviceServer, ExternalBufferParameters, Sample, Settings};
use log::{debug, info, warn};
use pi_dante_engine::MediaRing;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::PathBuf,
    sync::{Arc, OnceLock, RwLock},
    thread,
    time::Duration,
};
use tokio::sync::oneshot;

const RING_FRAMES: usize = 1 << 16;
/// Audio this old has been sent or played already.
const STALE_FRAMES: usize = RING_FRAMES / 4;
/// Inferno reads transmit audio exactly at the media clock, so it must be written this far ahead.
pub const TX_LEAD: usize = 480;

#[derive(Parser)]
#[command(version, about = "USB and network audio daemon (unofficial, experimental)")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the audio daemon.
    Audio {
        #[arg(long, default_value = "/etc/pi-dante/audio.toml")]
        config: PathBuf,
        /// Also save received audio as raw interleaved S32_LE (loopback excluded).
        #[arg(long)]
        record: Option<PathBuf>,
    },
    /// Run the network clock daemon.
    #[cfg(target_os = "linux")]
    Clock {
        #[arg(long, default_value = "/etc/pi-dante/clock.toml")]
        config: PathBuf,
    },
}

fn buffers(ring: &MediaRing, valid: &Arc<RwLock<bool>>) -> Vec<ExternalBufferParameters<Sample>> {
    (0..ring.channels())
        .map(|c| {
            let ch = ring.channel(c);
            // Safety: rings live until the process ends, and Atomic<i32> has the layout of AtomicI32.
            unsafe { ExternalBufferParameters::new(ch.as_ptr().cast(), ch.len(), 1, valid.clone(), None) }
        })
        .collect()
}

fn spawn(name: &str, realtime: bool, f: impl FnOnce() + Send + 'static) {
    let label = name.to_owned();
    thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            if realtime && inferno_aoip::utils::set_current_thread_realtime(80).is_err() {
                warn!("{label}: no realtime priority");
            }
            f()
        })
        .expect("cannot start thread");
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    match Args::parse().command {
        Command::Audio { config, record } => {
            env_logger::init_from_env(env_logger::Env::default().default_filter_or("info"));
            match Config::load(&config) {
                Ok(c) => run(c, record).await,
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(2);
                }
            }
        }
        #[cfg(target_os = "linux")]
        Command::Clock { config } => {
            let config = statime_linux::initialize_logging_parse_config(&config);
            statime_linux::daemon::run_daemon(config).await;
        }
    }
}

async fn run(config: Config, record: Option<PathBuf>) {
    let settings = Settings::new("pi-dante", "pi-dante", None, &config.inferno_settings());
    let mut server = DeviceServer::start(settings).await;
    let rx: &'static Arc<MediaRing> = Box::leak(Box::new(Arc::new(MediaRing::new(config.channels, RING_FRAMES))));
    let tx: &'static Arc<MediaRing> = Box::leak(Box::new(Arc::new(MediaRing::new(config.channels, RING_FRAMES))));
    let valid = Arc::new(RwLock::new(true));
    let start = Arc::new(OnceLock::new());
    let (rx_start, rx_started) = oneshot::channel();
    let (tx_start, tx_started) = oneshot::channel();
    server.receive_to_external_buffer(buffers(rx, &valid), rx_started, Default::default(), None).await;
    server.transmit_from_external_buffer(buffers(tx, &valid), tx_started, Default::default(), None).await;

    let mut clock = Clock::new(&server, start.clone());
    info!("waiting for the network clock");
    let stop = tokio::signal::ctrl_c();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal");
    tokio::pin!(stop);
    let now = loop {
        if let Some(now) = clock.absolute() {
            break now;
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            _ = &mut stop => return,
            _ = term.recv() => return,
        }
    };
    start.set(now).expect("start is set once");
    let _ = rx_start.send(now);
    let _ = tx_start.send(now);
    info!("network clock ready");

    for ring in [rx, tx] {
        let ring = ring.clone();
        let clock = Clock::new(&server, start.clone());
        spawn("cleaner", false, move || {
            follow(clock, STALE_FRAMES, RING_FRAMES / 2, |from, to| ring.clear(from, to.wrapping_sub(from)))
        });
    }
    {
        let mut clock = Clock::new(&server, start.clone());
        spawn("levels", false, move || loop {
            thread::sleep(Duration::from_secs(5));
            let Some(now) = clock.position() else { continue };
            debug!(
                "peaks at {now}: rx {:?} rx-all {:?} tx {:?} tx-all {:?}",
                rx.peaks(now, 480), rx.peaks(0, RING_FRAMES), tx.peaks(now, 480), tx.peaks(0, RING_FRAMES)
            );
        });
    }
    match config.mode {
        Mode::Tone => {
            let (ring, clock, hz, ch) = (tx.clone(), Clock::new(&server, start.clone()), config.tone_hz, config.channels);
            spawn("tone", true, move || {
                let w = 2.0 * std::f64::consts::PI * hz / SAMPLE_RATE as f64;
                follow(clock, TX_LEAD.wrapping_neg(), RING_FRAMES / 2, |from, to| {
                    let block: Vec<i32> = (0..to.wrapping_sub(from))
                        .flat_map(|i| {
                            let s = ((w * from.wrapping_add(i) as f64).sin() * 0.1 * i32::MAX as f64) as i32;
                            std::iter::repeat(s).take(ch)
                        })
                        .collect();
                    ring.write(from, &block);
                })
            });
        }
        Mode::Loopback => {
            let (input, output, clock) = (rx.clone(), tx.clone(), Clock::new(&server, start.clone()));
            spawn("loopback", true, move || {
                follow(clock, 96, RING_FRAMES / 2, |from, to| {
                    let mut block = vec![0; to.wrapping_sub(from) * input.channels()];
                    input.take(from, &mut block);
                    output.write(from.wrapping_add(TX_LEAD), &block);
                })
            });
        }
        #[cfg(target_os = "linux")]
        Mode::Usb => {
            let (d, c, r) = (config.device.clone(), Clock::new(&server, start.clone()), tx.clone());
            spawn("capture", true, move || usb::capture(d, c, r));
            let (d, c, r) = (config.device.clone(), Clock::new(&server, start.clone()), rx.clone());
            spawn("playback", true, move || usb::playback(d, c, r));
        }
        #[cfg(not(target_os = "linux"))]
        Mode::Usb => warn!("USB mode needs Linux"),
    }
    if let (Some(path), false) = (record, config.mode == Mode::Loopback) {
        let (ring, clock) = (rx.clone(), Clock::new(&server, start.clone()));
        let mut file = BufWriter::new(File::create(&path).expect("cannot create the recording"));
        spawn("record", false, move || {
            follow(clock, 480, RING_FRAMES / 2, |from, to| {
                let mut block = vec![0; to.wrapping_sub(from) * ring.channels()];
                ring.take(from, &mut block);
                for s in block {
                    let _ = file.write_all(&s.to_le_bytes());
                }
                let _ = file.flush();
            })
        });
    }
    for s in &config.subscriptions {
        server.subscribe(s.rx - 1, &s.channel, &s.device).await;
    }

    tokio::select! {
        _ = &mut stop => {}
        _ = term.recv() => {}
    }
    *valid.write().unwrap() = false;
    server.shutdown().await;
}
