//! Gives a PTPv1 clock when nothing else does. It stops as soon as it hears a better leader:
//! any real device, or another pi-dante with a lower MAC address.
//!
//! The time is CLOCK_MONOTONIC with software timestamps, which is enough for tests and for
//! software devices. It is not a replacement for a hardware clock.

mod wire;

use log::{info, warn};
use std::{
    fs, io, mem,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{fs::PermissionsExt, net::UnixListener},
    },
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use wire::{Mac, Timestamp};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 1, 129);
const EVENT: u16 = 319;
const GENERAL: u16 = 320;
const LISTEN: Duration = Duration::from_secs(6);
const INTERVAL: Duration = Duration::from_millis(250);
/// Expedited forwarding, so switches and the kernel send it first.
const DSCP: i32 = 46 << 2;

pub struct Options {
    pub interface: String,
    pub clock_socket: PathBuf,
    /// Where the web reads the state, if wanted.
    pub status_socket: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Another device gives the clock.
    Replaced,
    Stopped,
}

fn now_ns() -> u64 {
    let mut t: libc::timespec = unsafe { mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

fn set<T>(s: &UdpSocket, level: i32, name: i32, value: T) -> io::Result<()> {
    let r = unsafe { libc::setsockopt(s.as_raw_fd(), level, name, (&value as *const T).cast(), mem::size_of::<T>() as u32) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Bound to `address`, so multicast and unicast arrive on different sockets.
fn socket(address: Ipv4Addr, port: u16, local: Ipv4Addr) -> io::Result<UdpSocket> {
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let s = unsafe { UdpSocket::from_raw_fd(fd) };
    set(&s, libc::SOL_SOCKET, libc::SO_REUSEADDR, 1i32)?;
    let mut a: libc::sockaddr_in = unsafe { mem::zeroed() };
    a.sin_family = libc::AF_INET as _;
    a.sin_port = port.to_be();
    a.sin_addr.s_addr = u32::from(address).to_be();
    let r = unsafe { libc::bind(fd, (&a as *const libc::sockaddr_in).cast(), mem::size_of_val(&a) as u32) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    if address.is_multicast() {
        s.join_multicast_v4(&address, &local)?;
    } else {
        set(
            &s,
            libc::IPPROTO_IP,
            libc::IP_MULTICAST_IF,
            libc::in_addr {
                s_addr: u32::from(local).to_be(),
            },
        )?;
        s.set_multicast_ttl_v4(1)?;
        s.set_multicast_loop_v4(false)?;
        set(&s, libc::IPPROTO_IP, libc::IP_TOS, DSCP)?;
    }
    s.set_read_timeout(Some(Duration::from_millis(500)))?;
    Ok(s)
}

fn interface(name: &str) -> io::Result<(Ipv4Addr, Mac)> {
    let text = fs::read_to_string(format!("/sys/class/net/{name}/address"))?;
    let mac: Vec<u8> = text.trim().split(':').filter_map(|x| u8::from_str_radix(x, 16).ok()).collect();
    let mac = mac.try_into().map_err(|_| io::Error::other("bad MAC address"))?;
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut ip = None;
    let mut p = list;
    while !p.is_null() {
        let a = unsafe { &*p };
        let same = unsafe { std::ffi::CStr::from_ptr(a.ifa_name) }.to_bytes() == name.as_bytes();
        if ip.is_none() && same && !a.ifa_addr.is_null() && unsafe { (*a.ifa_addr).sa_family } as i32 == libc::AF_INET {
            let sin = unsafe { &*(a.ifa_addr as *const libc::sockaddr_in) };
            ip = Some(Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)));
        }
        p = a.ifa_next;
    }
    unsafe { libc::freeifaddrs(list) };
    ip.map(|ip| (ip, mac))
        .ok_or_else(|| io::Error::other(format!("{name} has no IPv4 address")))
}

struct Shared {
    mac: Mac,
    leading: AtomicBool,
    replaced: AtomicBool,
    responses: AtomicU64,
    general: UdpSocket,
}

/// Handle event messages. Unicast requests get unicast answers.
fn receive(s: UdpSocket, multicast: bool, shared: Arc<Shared>) {
    let mut b = [0u8; 512];
    let mut sequence = 0u16;
    while !shared.replaced.load(Ordering::Relaxed) {
        let Ok((n, from)) = s.recv_from(&mut b) else { continue };
        let received = Timestamp::from_ns(now_ns());
        let Some(h) = wire::parse(&b[..n]) else { continue };
        if h.mac == shared.mac {
            continue;
        }
        match h.control {
            wire::SYNC if wire::yield_to(shared.mac, h.mac, wire::sync_from_pi_dante(&b[..n])) => {
                info!("{} gives the clock already", from.ip());
                shared.replaced.store(true, Ordering::Relaxed);
            }
            wire::DELAY_REQ if shared.leading.load(Ordering::Relaxed) => {
                sequence = sequence.wrapping_add(1);
                let m = wire::delay_resp(shared.mac, sequence, &h, received);
                let ip = match from {
                    SocketAddr::V4(a) if !multicast => *a.ip(),
                    _ => GROUP,
                };
                if let Err(e) = shared.general.send_to(&m, SocketAddrV4::new(ip, GENERAL)) {
                    warn!("cannot answer {}: {e}", from.ip());
                }
                shared.responses.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
    }
}

/// Same document as the follower, reduced to what the web shows: "Listening" until it leads.
fn serve_status(path: PathBuf, shared: Arc<Shared>) -> io::Result<()> {
    let _ = fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o666))?;
    let mac = shared.mac;
    let id = [mac[0], mac[1], mac[2], mac[3], mac[4], mac[5], 0, 0];
    let text = move |state: &str| {
        format!(
            r#"{{"instance":{{"port_ds":[{{"port_state":"{state}"}}],"default_ds":{{"clock_identity":{id:?}}},"parent_ds":{{"grandmaster_identity":{id:?}}},"current_ds":{{"offset_from_master":0,"mean_delay":0}}}}}}"#
        )
    };
    thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let state = if shared.leading.load(Ordering::Relaxed) { "Master" } else { "Listening" };
            let _ = io::Write::write_all(&mut c, text(state).as_bytes());
        }
    });
    Ok(())
}

/// Lead until another leader shows up or `stop` is set.
pub fn run(options: Options, stop: Arc<AtomicBool>) -> io::Result<Outcome> {
    let (ip, mac) = interface(&options.interface)?;
    let event = socket(ip, EVENT, ip)?;
    let event_group = socket(GROUP, EVENT, ip)?;
    let general = socket(ip, GENERAL, ip)?;
    let shared = Arc::new(Shared {
        mac,
        leading: AtomicBool::new(false),
        replaced: AtomicBool::new(false),
        responses: AtomicU64::new(0),
        general: general.try_clone()?,
    });
    for (s, multicast) in [(event.try_clone()?, false), (event_group, true)] {
        let shared = shared.clone();
        thread::spawn(move || receive(s, multicast, shared));
    }

    if let Some(path) = options.status_socket {
        serve_status(path, shared.clone())?;
    }

    info!("listening for another leader on {} ({ip})", options.interface);
    let until = Instant::now() + LISTEN;
    while Instant::now() < until {
        if shared.replaced.load(Ordering::Relaxed) {
            return Ok(Outcome::Replaced);
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(Outcome::Stopped);
        }
        thread::sleep(Duration::from_millis(50));
    }

    let mut exporter = usrvclock::Server::new(options.clock_socket)?;
    let overlay = usrvclock::ClockOverlay {
        clock_id: libc::CLOCK_MONOTONIC as i64,
        last_sync: 0,
        shift: 0,
        freq_scale: 0.0,
    };
    shared.leading.store(true, Ordering::Relaxed);
    info!("giving the clock");
    let mut sequence = 0u16;
    let mut next = Instant::now();
    let mut report = Instant::now();
    loop {
        if shared.replaced.load(Ordering::Relaxed) {
            return Ok(Outcome::Replaced);
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(Outcome::Stopped);
        }
        exporter.send(overlay);
        sequence = sequence.wrapping_add(1);
        // The middle of the system call is the best software estimate of the departure.
        let before = now_ns();
        let sent = event.send_to(&wire::sync(mac, sequence, Timestamp::from_ns(before)), (GROUP, EVENT));
        let after = now_ns();
        let exact = Timestamp::from_ns(before + (after - before) / 2);
        match sent.and_then(|_| general.send_to(&wire::follow_up(mac, sequence, sequence, exact), (GROUP, GENERAL))) {
            Ok(_) => {}
            Err(e) => warn!("cannot send: {e}"),
        }
        if report.elapsed() > Duration::from_secs(30) {
            info!("{} delay answers in the last 30 s", shared.responses.swap(0, Ordering::Relaxed));
            report = Instant::now();
        }
        next += INTERVAL;
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
}
