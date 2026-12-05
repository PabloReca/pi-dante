use std::sync::PoisonError;
mod clock;
mod config;
mod discovery;
mod follow;
mod gadget;
mod logging;
mod monitor;
#[cfg(target_os = "linux")]
mod pcm;
#[cfg(target_os = "linux")]
mod usb;

use clap::{Parser, Subcommand, ValueEnum};
use clock::{Clock, SAMPLE_RATE};
use config::{Channels, Config, MAX_CHANNELS, MAX_USB_CHANNELS};
use follow::follow;
use inferno_aoip::device_server::{DeviceServer, ExternalBufferParameters, Sample, Settings, SubscriptionStatus};
use log::{error, info, warn};
use pi_dante_control::{AudioStatus, Channel, Request, Response, Source, SourceState, Stream, Tone, Usb};
use pi_dante_engine::MediaRing;
use std::{
    fs::{self, File},
    io::{BufRead, BufWriter, IsTerminal, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock, RwLock,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

const RING_FRAMES: usize = 1 << 16;
/// Audio this old has been sent or played already.
const STALE_FRAMES: usize = RING_FRAMES / 4;
/// Inferno reads transmit audio exactly at the media clock, so it must be written this far ahead.
pub const TX_LEAD: usize = 480;
const PASSWORD_FILE: &str = "/etc/pi-dante/web-password";
const BOOT_CONFIG: &str = "/boot/firmware/config.txt";
const LEVEL_INTERVAL: Duration = Duration::from_millis(10);
/// Peak meters fall about 20 dB per second.
const LEVEL_DECAY: f64 = 0.977;

#[derive(Parser)]
#[command(version, about = "USB and network audio for the Raspberry Pi (unofficial, experimental)")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the audio service.
    Audio {
        #[arg(long, default_value = "/etc/pi-dante/audio.toml")]
        config: PathBuf,
        /// Also save received audio as raw interleaved S32_LE (loopback excluded).
        #[arg(long)]
        record: Option<PathBuf>,
    },
    /// Run the network clock service.
    #[cfg(target_os = "linux")]
    Clock {
        #[arg(long, default_value = "/etc/pi-dante/clock.toml")]
        config: PathBuf,
        /// Give the clock while no other device does, and hand it over when one appears.
        #[arg(long)]
        auto_lead: bool,
        #[arg(long, default_value = "eth0")]
        interface: String,
    },
    /// Use this computer's own clock instead of the network clock. For tests without other devices.
    LabClock {
        #[arg(long, default_value = "/tmp/ptp-usrvclock")]
        socket: PathBuf,
    },
    /// Give the network a PTPv1 clock while no other device does. For tests.
    #[cfg(target_os = "linux")]
    Lead {
        #[arg(long, default_value = "eth0")]
        interface: String,
        #[arg(long, default_value = "/tmp/ptp-usrvclock")]
        socket: PathBuf,
        #[arg(long, default_value = pi_dante_control::CLOCK_SOCKET)]
        status_socket: PathBuf,
    },
    /// Run the web service.
    Web {
        #[arg(long, default_value = "0.0.0.0:80")]
        listen: String,
        #[arg(long, default_value = pi_dante_control::AUDIO_SOCKET)]
        audio_socket: PathBuf,
        #[arg(long, default_value = pi_dante_control::CLOCK_SOCKET)]
        clock_socket: PathBuf,
        #[arg(long, default_value = pi_dante_control::MONITOR_SOCKET)]
        monitor_socket: PathBuf,
        #[arg(long, default_value = PASSWORD_FILE)]
        password_file: PathBuf,
    },
    /// Set the web password.
    SetPassword {
        #[arg(long, default_value = PASSWORD_FILE)]
        file: PathBuf,
    },
    /// Manage the USB port.
    Usb {
        action: UsbAction,
        #[arg(long, default_value = "/etc/pi-dante/audio.toml")]
        config: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum UsbAction {
    /// Switch the USB-C port to peripheral mode at the next boot.
    Enable,
    /// Undo "enable".
    Disable,
    /// Create the USB sound card.
    Start,
    /// Remove the USB sound card.
    Stop,
    Status,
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
    let command = Args::parse().command;
    #[cfg(target_os = "linux")]
    if let Command::Clock {
        config, auto_lead: false, ..
    } = &command
    {
        let config = statime_linux::initialize_logging_parse_config(config);
        return statime_linux::daemon::run_daemon(config).await;
    }
    logging::init();
    let result = match command {
        Command::Audio { config, record } => match Config::load(&config) {
            Ok(c) => {
                run(c, record).await;
                Ok(())
            }
            Err(e) => Err(e),
        },
        Command::Web {
            listen,
            audio_socket,
            clock_socket,
            monitor_socket,
            password_file,
        } => {
            let options = pi_dante_web::Options {
                audio_socket,
                clock_socket,
                monitor_socket,
                password_file,
                root: "/".into(),
                journalctl: "journalctl".into(),
            };
            pi_dante_web::serve(&listen, options).await.map_err(|e| format!("{listen}: {e}"))
        }
        #[cfg(target_os = "linux")]
        Command::Lead {
            interface,
            socket,
            status_socket,
        } => lead(interface, socket, status_socket).await.map(|_| ()),
        Command::LabClock { socket } => lab_clock(socket),
        Command::SetPassword { file } => set_password(&file),
        Command::Usb { action, config } => usb_command(action, &config),
        #[cfg(target_os = "linux")]
        Command::Clock { config, interface, .. } => clock_auto(config, interface).await,
    };
    if let Err(e) = result {
        error!("{e}");
        std::process::exit(2);
    }
}

fn set_password(file: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| format!("{}: {e}", file.display());
    let password = if std::io::stdin().is_terminal() {
        let p = rpassword::prompt_password("New web password: ").map_err(io)?;
        if rpassword::prompt_password("Again: ").map_err(io)? != p {
            return Err("the passwords differ".into());
        }
        p
    } else {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).map_err(io)?;
        line.trim_end_matches(['\r', '\n']).to_owned()
    };
    let hash = pi_dante_web::auth::hash(&password)?;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o640)
        .open(file)
        .map_err(io)?;
    f.set_permissions(fs::Permissions::from_mode(0o640)).map_err(io)?;
    writeln!(f, "{hash}").map_err(io)?;
    // Readable by the web service, which runs in the group of the directory.
    let group = unsafe { libc::getgrnam(c"pi-dante".as_ptr()) };
    if !group.is_null() {
        std::os::unix::fs::chown(file, None, Some(unsafe { (*group).gr_gid })).map_err(io)?;
    }
    println!("password saved");
    Ok(())
}

#[cfg(target_os = "linux")]
/// Returns whether another leader took over, rather than being told to stop.
async fn lead(interface: String, clock_socket: PathBuf, status_socket: PathBuf) -> Result<bool, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let options = pi_dante_leader::Options {
        interface,
        clock_socket,
        status_socket: Some(status_socket),
    };
    let worker = stop.clone();
    let (done, finished) = oneshot::channel();
    spawn("leader", true, move || {
        let _ = done.send(pi_dante_leader::run(options, worker));
    });
    let mut finished = finished;
    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt()).expect("signal");
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal");
    let outcome = tokio::select! {
        r = &mut finished => r,
        _ = interrupt.recv() => { stop.store(true, Ordering::Relaxed); finished.await }
        _ = terminate.recv() => { stop.store(true, Ordering::Relaxed); finished.await }
    };
    match outcome {
        Ok(Ok(o)) => {
            info!("leader: {o:?}");
            Ok(o == pi_dante_leader::Outcome::Replaced)
        }
        Ok(Err(e)) => Err(format!("leader: {e}")),
        Err(_) => Err("leader: stopped unexpectedly".into()),
    }
}

/// How long the follower may go without a leader before the Pi gives the clock itself.
#[cfg(target_os = "linux")]
const NO_LEADER: Duration = Duration::from_secs(15);

/// Follow the network clock; lead while nobody else does; follow again when a better leader appears.
#[cfg(target_os = "linux")]
async fn clock_auto(config: PathBuf, interface: String) -> Result<(), String> {
    use tokio::signal::unix::{signal, SignalKind};
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut terminate = signal(SignalKind::terminate()).expect("signal");
    let mut interrupt = signal(SignalKind::interrupt()).expect("signal");
    loop {
        let mut follower = tokio::process::Command::new(&me)
            .arg("clock")
            .arg("--config")
            .arg(&config)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("cannot start the clock follower: {e}"))?;
        info!("following the network clock");
        let mut heard = Instant::now();
        loop {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = terminate.recv() => { let _ = follower.kill().await; return Ok(()) }
                _ = interrupt.recv() => { let _ = follower.kill().await; return Ok(()) }
                r = follower.wait() => {
                    warn!("clock follower stopped: {r:?}");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    break;
                }
            }
            let state = pi_dante_control::read_clock(Path::new(pi_dante_control::CLOCK_SOCKET)).await.ok();
            let state = state
                .as_ref()
                .and_then(|c| c["instance"]["port_ds"][0]["port_state"].as_str().map(str::to_owned));
            if matches!(state.as_deref(), Some("Slave" | "Uncalibrated")) {
                heard = Instant::now();
            } else if heard.elapsed() > NO_LEADER {
                info!("no clock leader for {} s: giving the clock", NO_LEADER.as_secs());
                let _ = follower.kill().await;
                let _ = follower.wait().await;
                match lead(interface.clone(), "/tmp/ptp-usrvclock".into(), pi_dante_control::CLOCK_SOCKET.into()).await {
                    Ok(true) => break,
                    Ok(false) => return Ok(()),
                    Err(e) => {
                        warn!("{e}");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        break;
                    }
                }
            }
        }
    }
}

fn lab_clock(socket: PathBuf) -> Result<(), String> {
    let mut server = usrvclock::Server::new(socket.clone()).map_err(|e| format!("{}: {e}", socket.display()))?;
    let overlay = usrvclock::ClockOverlay {
        clock_id: libc::CLOCK_MONOTONIC as i64,
        last_sync: 0,
        shift: 0,
        freq_scale: 0.0,
    };
    println!("lab clock running; other devices are not synchronised with it");
    loop {
        server.send(overlay);
        thread::sleep(Duration::from_millis(100));
    }
}

fn systemctl(args: &[&str]) {
    let ok = std::process::Command::new("systemctl").args(args).status().is_ok_and(|s| s.success());
    if !ok {
        eprintln!("systemctl {} failed", args.join(" "));
    }
}

fn usb_command(action: UsbAction, config: &Path) -> Result<(), String> {
    let gadget = |n: Channels| gadget::Gadget::new("/sys", n.rx, n.tx);
    let any = Channels { rx: 2, tx: 2 };
    match action {
        UsbAction::Enable | UsbAction::Disable => {
            let on = matches!(action, UsbAction::Enable);
            let changed = gadget::edit_boot(Path::new(BOOT_CONFIG), on)?;
            systemctl(&[if on { "enable" } else { "disable" }, "pi-dante-usb.service", "pi-dante-usb.path"]);
            println!("{}", if changed { "done; reboot to apply" } else { "already set" });
            if on {
                println!("Warning: do not connect a computer while the Pi is powered by PoE unless the cable or HAT keeps both 5 V supplies apart.");
            }
            Ok(())
        }
        UsbAction::Start => {
            let channels = Config::load(config)?.counts();
            let _ = std::process::Command::new("modprobe").arg("libcomposite").status();
            let serial = fs::read_to_string("/proc/device-tree/serial-number").unwrap_or_default();
            gadget(channels).start(serial.trim_end_matches('\0'))
        }
        UsbAction::Stop => gadget(any).stop().map_err(|e| e.to_string()),
        UsbAction::Status => {
            let g = gadget(any);
            println!(
                "controller: {}",
                g.controller().as_deref().unwrap_or("none (port not in peripheral mode)")
            );
            println!("sound card: {}", if g.running() { "running" } else { "stopped" });
            println!("computer: {}", g.state().as_deref().unwrap_or("unknown"));
            Ok(())
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Bit mask of the first `n` channels.
fn all_channels(n: usize) -> u64 {
    if n >= 64 {
        u64::MAX
    } else {
        (1 << n) - 1
    }
}

#[derive(Default)]
struct Levels {
    rx: Vec<f64>,
    tx: Vec<f64>,
}

fn decibels(peak: f64) -> Option<f64> {
    (peak >= 1.0).then(|| 20.0 * (peak / i32::MAX as f64).log10())
}

/// What the control socket can see and do.
struct Daemon {
    config: Config,
    server: DeviceServer,
    start: Arc<OnceLock<usize>>,
    levels: Arc<Mutex<Levels>>,
    capture: Arc<Mutex<Stream>>,
    playback: Arc<Mutex<Stream>>,
    /// Transmit ring: its reserved channels are the oscillator's.
    tx: Arc<MediaRing>,
    /// Channels chosen for the oscillator, kept while it is off (bit 0 is channel 1).
    tone_choice: Mutex<u64>,
    /// Oscillator level in dBFS, as `f64` bits; read by the tone thread.
    tone_dbfs: Arc<AtomicU64>,
    table: Arc<Mutex<discovery::Table>>,
    monitor: Arc<monitor::Monitor>,
    began: Instant,
}

impl Daemon {
    fn status(&self) -> AudioStatus {
        let levels = self.levels.lock().unwrap_or_else(PoisonError::into_inner);
        let info = &self.server.self_info;
        let channel = |names: &[inferno_aoip::device_info::Channel], i: usize, peaks: &[f64]| Channel {
            name: names[i].friendly_name.read().unwrap_or_else(PoisonError::into_inner).clone(),
            peak_db: peaks.get(i).and_then(|p| decibels(*p)),
            source: None,
        };
        let rx = (0..info.rx_channels.len())
            .map(|i| {
                let mut c = channel(&info.rx_channels, i, &levels.rx);
                c.source = self.server.subscription(i).map(|s| Source {
                    state: match s.status {
                        s if s.is_receiving() => SourceState::Receiving,
                        SubscriptionStatus::InProgress => SourceState::Connecting,
                        SubscriptionStatus::Unresolved => SourceState::Searching,
                        _ => SourceState::Failed,
                    },
                    channel: s.tx_channel_name,
                    device: s.tx_hostname,
                });
                c
            })
            .collect();
        AudioStatus {
            name: self.config.name.clone(),
            max_channels: MAX_CHANNELS,
            max_usb_channels: MAX_USB_CHANNELS,
            version: env!("CARGO_PKG_VERSION").into(),
            tone: {
                let reserved = self.tx.reserved();
                let shown = if reserved != 0 { reserved } else { *lock(&self.tone_choice) };
                Tone {
                    on: reserved != 0,
                    hz: self.config.tone_hz,
                    dbfs: f64::from_bits(self.tone_dbfs.load(Ordering::Relaxed)),
                    channels: (0..self.config.tx_channels).filter(|c| shown >> c & 1 == 1).map(|c| c + 1).collect(),
                }
            },
            sample_rate: SAMPLE_RATE,
            latency_ms: self.config.latency_ms,
            clock_ready: self.start.get().is_some(),
            uptime_s: self.began.elapsed().as_secs(),
            rx,
            tx: (0..info.tx_channels.len()).map(|i| channel(&info.tx_channels, i, &levels.tx)).collect(),
            usb: self.config.usb().then(|| Usb {
                capture: self.capture.lock().unwrap_or_else(PoisonError::into_inner).clone(),
                playback: self.playback.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            }),
            devices: self.table.lock().unwrap_or_else(PoisonError::into_inner).devices(&self.config.name),
            monitor: self.monitor.status(),
        }
    }

    /// Returns the answer, and whether to restart.
    async fn handle(&self, request: Request) -> (Response, bool) {
        let fail = |e: String| {
            (
                Response {
                    error: Some(e),
                    ..Default::default()
                },
                false,
            )
        };
        let ok = |restart| (Response::default(), restart);
        let check = |rx: usize| match rx {
            1.. if rx <= self.config.rx_channels => Ok(rx - 1),
            _ => Err(format!("there is no receive channel {rx}")),
        };
        match request {
            Request::Status {} => (
                Response {
                    status: Some(self.status()),
                    error: None,
                },
                false,
            ),
            Request::Subscribe { rx, channel, device } => {
                // Names become one DNS label of at most 63 bytes.
                if channel.is_empty() || device.is_empty() || channel.len() + device.len() > 62 || channel.contains('@') {
                    return fail("bad channel or device name".into());
                }
                match check(rx) {
                    Ok(i) => {
                        self.server.subscribe(i, &channel, &device).await;
                        ok(false)
                    }
                    Err(e) => fail(e),
                }
            }
            Request::Unsubscribe { rx } => match check(rx) {
                Ok(i) => {
                    self.server.unsubscribe(i).await;
                    ok(false)
                }
                Err(e) => fail(e),
            },
            Request::SetTone { on, channels, dbfs } => {
                let n = self.config.tx_channels;
                if dbfs.is_some_and(|d| !(-60.0..=0.0).contains(&d)) {
                    return fail("the level must be between -60 and 0 dBFS".into());
                }
                let mut choice = lock(&self.tone_choice);
                if let Some(list) = channels {
                    match list.iter().find(|&&c| c == 0 || c > n) {
                        Some(c) => return fail(format!("there is no transmit channel {c}")),
                        None if list.is_empty() => return fail("choose at least one channel".into()),
                        None => *choice = list.iter().fold(0, |m, c| m | 1 << (c - 1)),
                    }
                }
                if let Some(d) = dbfs {
                    self.tone_dbfs.store(d.to_bits(), Ordering::Relaxed);
                }
                let mask = if on { *choice } else { 0 };
                if self.tx.reserved() != mask {
                    let which = (0..n).filter(|c| mask >> c & 1 == 1).map(|c| (c + 1).to_string()).collect::<Vec<_>>();
                    info!("oscillator {}", if on { format!("on: {}", which.join(" ")) } else { "off".into() });
                }
                self.tx.reserve(mask);
                ok(false)
            }
            Request::SetChannels { rx, tx } => match self.config.save_channels(Channels { rx, tx }) {
                Ok(()) => ok(true),
                Err(e) => fail(e),
            },
            Request::Restart {} => ok(true),
        }
    }
}

type Call = (Request, oneshot::Sender<Response>);

async fn run(config: Config, record: Option<PathBuf>) {
    let settings = Settings::new("pi-dante", "pi-dante", None, &config.inferno_settings());
    let mut server = DeviceServer::start(settings).await;
    let rx: &'static Arc<MediaRing> = Box::leak(Box::new(Arc::new(MediaRing::new(config.rx_channels, RING_FRAMES))));
    let tx: &'static Arc<MediaRing> = Box::leak(Box::new(Arc::new(MediaRing::new(config.tx_channels, RING_FRAMES))));
    let valid = Arc::new(RwLock::new(true));
    let start = Arc::new(OnceLock::new());
    let (rx_start, rx_started) = oneshot::channel();
    let (tx_start, tx_started) = oneshot::channel();
    // A direction with no channels is left out.
    if rx.channels() > 0 {
        server
            .receive_to_external_buffer(buffers(rx, &valid), rx_started, Default::default(), None)
            .await;
    }
    if tx.channels() > 0 {
        server
            .transmit_from_external_buffer(buffers(tx, &valid), tx_started, Default::default(), None)
            .await;
    }
    for s in &config.subscriptions {
        server.subscribe(s.rx - 1, &s.channel, &s.device).await;
    }

    let clock_role = server.clock_role();
    tokio::spawn(async move {
        loop {
            let doc = pi_dante_control::read_clock(Path::new(pi_dante_control::CLOCK_SOCKET)).await.ok();
            *clock_role.write().unwrap_or_else(PoisonError::into_inner) = doc.as_ref().and_then(clock::role);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });

    let table = Arc::new(Mutex::new(discovery::Table::default()));
    let discovery = discovery::start(server.self_info.ip_address, table.clone());
    if let Err(e) = &discovery {
        warn!("cannot look for other devices: {e}");
    }
    let capture = Arc::new(Mutex::new(Stream::default()));
    let playback = Arc::new(Mutex::new(Stream::default()));
    let levels = Arc::new(Mutex::new(Levels::default()));
    let monitor = Arc::new(monitor::Monitor::default());
    {
        let (socket, monitor, rx, tx) = (config.monitor_socket.clone(), monitor.clone(), config.rx_channels, config.tx_channels);
        tokio::spawn(async move {
            if let Err(e) = monitor::serve(&socket, monitor, rx, tx).await {
                warn!("no monitor socket at {}: {e}", socket.display());
            }
        });
    }
    let all = all_channels(config.tx_channels);
    tx.reserve(if config.tone { all } else { 0 });
    let daemon = Daemon {
        server,
        start: start.clone(),
        levels: levels.clone(),
        capture: capture.clone(),
        playback: playback.clone(),
        tx: tx.clone(),
        tone_choice: Mutex::new(all),
        tone_dbfs: Arc::new(AtomicU64::new(config.tone_dbfs.to_bits())),
        table,
        monitor: monitor.clone(),
        began: Instant::now(),
        config: config.clone(),
    };

    let (calls, mut inbox) = mpsc::channel::<Call>(16);
    let socket = config.control_socket.clone();
    tokio::spawn(async move {
        let served = pi_dante_control::serve(&socket, move |request| {
            let calls = calls.clone();
            async move {
                let (answer, answered) = oneshot::channel();
                let _ = calls.send((request, answer)).await;
                answered.await.unwrap_or_else(|_| Response {
                    error: Some("stopping".into()),
                    ..Default::default()
                })
            }
        });
        if let Err(e) = served.await {
            warn!("no control socket at {}: {e}", socket.display());
        }
    });

    let mut clock = Clock::new(&daemon.server, start.clone());
    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt()).expect("signal");
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal");
    let mut pending = Some((rx_start, tx_start));
    let mut inbox_open = true;
    info!("waiting for the network clock");
    loop {
        if let (Some(now), true) = (clock.absolute(), pending.is_some()) {
            let (rx_start, tx_start) = pending.take().unwrap();
            start.set(now).expect("start is set once");
            let _ = rx_start.send(now);
            let _ = tx_start.send(now);
            info!("network clock ready");
            start_audio(
                &daemon.server,
                &config,
                rx,
                tx,
                &start,
                &levels,
                &capture,
                &playback,
                daemon.tone_dbfs.clone(),
                monitor.clone(),
                record.clone(),
            );
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(100)), if pending.is_some() => {}
            call = inbox.recv(), if inbox_open => match call {
                Some((request, answer)) => {
                    let (response, restart) = daemon.handle(request).await;
                    let _ = answer.send(response);
                    if restart {
                        info!("restart requested");
                        // Let the answer reach the caller.
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        break;
                    }
                }
                None => inbox_open = false,
            },
            _ = interrupt.recv() => break,
            _ = terminate.recv() => break,
        }
    }
    if pending.is_some() {
        // Nothing is running yet, and the receiver cannot stop before it starts.
        std::process::exit(0);
    }
    *valid.write().unwrap_or_else(PoisonError::into_inner) = false;
    daemon.server.shutdown().await;
    drop(discovery);
}

#[allow(clippy::too_many_arguments)]
fn start_audio(
    server: &DeviceServer,
    config: &Config,
    rx: &'static Arc<MediaRing>,
    tx: &'static Arc<MediaRing>,
    start: &Arc<OnceLock<usize>>,
    levels: &Arc<Mutex<Levels>>,
    capture: &Arc<Mutex<Stream>>,
    playback: &Arc<Mutex<Stream>>,
    tone_dbfs: Arc<AtomicU64>,
    monitor: Arc<monitor::Monitor>,
    record: Option<PathBuf>,
) {
    {
        let (clock, rx, tx) = (Clock::new(server, start.clone()), rx.clone(), tx.clone());
        spawn("monitor", false, move || monitor::tap(monitor, clock, rx, tx));
    }
    for ring in [rx, tx] {
        let ring = ring.clone();
        let clock = Clock::new(server, start.clone());
        spawn("cleaner", false, move || {
            follow(clock, STALE_FRAMES, RING_FRAMES / 2, |from, to| ring.clear(from, to.wrapping_sub(from)))
        });
    }
    {
        let mut clock = Clock::new(server, start.clone());
        let levels = levels.clone();
        spawn("levels", false, move || loop {
            thread::sleep(LEVEL_INTERVAL);
            let Some(now) = clock.position() else { continue };
            let mut l = levels.lock().unwrap_or_else(PoisonError::into_inner);
            let fall = |old: &[f64], new: Vec<u32>| -> Vec<f64> {
                new.iter()
                    .enumerate()
                    .map(|(i, p)| (*p as f64).max(old.get(i).unwrap_or(&0.0) * LEVEL_DECAY))
                    .collect()
            };
            l.rx = fall(&l.rx, rx.peaks(now, TX_LEAD));
            l.tx = fall(&l.tx, tx.peaks(now, TX_LEAD));
        });
    }
    // Always running, so switching it on or off is immediate. It writes only the reserved channels;
    // the USB capture writes the others.
    if tx.channels() > 0 {
        let (ring, clock, ch) = (tx.clone(), Clock::new(server, start.clone()), config.tx_channels);
        let w = 2.0 * std::f64::consts::PI * config.tone_hz / SAMPLE_RATE as f64;
        let level = tone_dbfs.clone();
        let amplitude = move || 10f64.powf(f64::from_bits(level.load(Ordering::Relaxed)) / 20.0);
        let mut gain = amplitude();
        spawn("tone", true, move || {
            follow(clock, TX_LEAD.wrapping_neg(), RING_FRAMES / 2, |from, to| {
                if ring.reserved() == 0 {
                    return;
                }
                // A new level is reached across one block, without a click.
                let (frames, old) = (to.wrapping_sub(from), gain);
                gain = amplitude();
                let block: Vec<i32> = (0..frames)
                    .flat_map(|i| {
                        let gain = old + (gain - old) * (i + 1) as f64 / frames as f64;
                        let s = ((w * from.wrapping_add(i) as f64).sin() * gain * i32::MAX as f64) as i32;
                        std::iter::repeat_n(s, ch)
                    })
                    .collect();
                ring.write_reserved(from, &block);
            })
        });
    }
    #[cfg(target_os = "linux")]
    if config.usb() {
        let latency = (config.latency_ms * SAMPLE_RATE as f64 / 1000.0) as usize;
        let (d, c, r, s) = (config.device.clone(), Clock::new(server, start.clone()), tx.clone(), capture.clone());
        if r.channels() > 0 {
            spawn("capture", true, move || usb::capture(d, latency, c, r, s));
        }
        let (d, c, r, s) = (config.device.clone(), Clock::new(server, start.clone()), rx.clone(), playback.clone());
        if r.channels() > 0 {
            spawn("playback", true, move || usb::playback(d, latency, c, r, s));
        }
    }
    #[cfg(not(target_os = "linux"))]
    if config.usb() {
        warn!("the USB sound card needs Linux");
    }
    if let Some(path) = record {
        let (ring, clock) = (rx.clone(), Clock::new(server, start.clone()));
        let mut file = match File::create(&path) {
            Ok(f) => BufWriter::new(f),
            Err(e) => {
                error!("cannot create the recording {}: {e}", path.display());
                return;
            }
        };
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
}
