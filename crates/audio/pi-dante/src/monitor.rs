//! Listening from the web: one listener at a time, fed by a tap that never blocks the audio.
//!
//! The tap thread copies the chosen channels out of the rings (without taking them) and hands
//! each block to the listener's queue with `try_send`: when the queue is full the block is dropped
//! and counted. A Tokio task writes the queue to the socket. See `pi_dante_control::monitor`.

use crate::clock::Clock;
use log::{info, warn};
use pi_dante_control::monitor::{self as proto, Channel, Direction, Listen, Status};
use pi_dante_engine::{MediaRing, Tap};
use serde_json::json;
use std::sync::PoisonError;
use std::{
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
};

/// Blocks waiting for the web: 80 ms. More are dropped.
const QUEUE: usize = 8;
const HELLO_TIMEOUT: Duration = Duration::from_secs(3);

struct Session {
    id: u64,
    who: String,
    since: u64,
    channels: Vec<Channel>,
    blocks: mpsc::Sender<Vec<u8>>,
    /// Told who took over.
    taken: Mutex<Option<oneshot::Sender<serde_json::Value>>>,
    sent: AtomicU64,
    dropped: AtomicU64,
    late: AtomicU64,
}

#[derive(Default)]
pub struct Monitor {
    current: Mutex<Option<Arc<Session>>>,
    ids: AtomicU64,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Monitor {
    fn current(&self) -> Option<Arc<Session>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn status(&self) -> Option<Status> {
        self.current().map(|s| Status {
            who: s.who.clone(),
            since: s.since,
            channels: s.channels.clone(),
            sent: s.sent.load(Ordering::Relaxed),
            dropped: s.dropped.load(Ordering::Relaxed),
            late: s.late.load(Ordering::Relaxed),
        })
    }

    /// The new session replaces the old one, which is told who took over.
    fn replace(&self, new: Arc<Session>) {
        let old = self.current.lock().unwrap_or_else(PoisonError::into_inner).replace(new.clone());
        if let Some(old) = old {
            if let Some(tell) = old.taken.lock().unwrap_or_else(PoisonError::into_inner).take() {
                let _ = tell.send(json!({"type": "taken", "who": new.who, "at": new.since}));
            }
            info!("monitor: {} took over from {}", new.who, old.who);
        } else {
            info!("monitor: {} listening", new.who);
        }
    }

    fn end(&self, id: u64) {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if current.as_ref().is_some_and(|s| s.id == id) {
            info!("monitor: {} stopped listening", current.as_ref().map_or("", |s| &s.who));
            *current = None;
        }
    }
}

/// Copy the chosen channels to the listener while there is one. Not real time.
pub fn tap(monitor: Arc<Monitor>, mut clock: Clock, rx: Arc<MediaRing>, tx: Arc<MediaRing>) {
    let mut state: Option<(u64, Tap)> = None;
    loop {
        let Some(session) = monitor.current() else {
            state = None;
            thread::sleep(Duration::from_millis(20));
            continue;
        };
        thread::sleep(Duration::from_millis(1));
        let Some(now) = clock.position() else { continue };
        if state.as_ref().is_none_or(|(id, _)| *id != session.id) {
            state = Some((session.id, Tap::new(session.channels.len())));
        }
        let tap = &mut state.as_mut().expect("set above").1;
        let sources: Vec<(&MediaRing, usize)> = session
            .channels
            .iter()
            .map(|c| (if c.dir == Direction::Rx { &*rx } else { &*tx }, c.n - 1))
            .collect();
        let n = sources.len();
        tap.advance(
            now,
            |c, pos, out| sources[c].0.peek(sources[c].1, pos, out),
            |b| {
                if b.late {
                    session.late.fetch_add(1, Ordering::Relaxed);
                }
                let flags = if b.gap { proto::GAP } else { 0 } | if b.late { proto::LATE } else { 0 };
                let frame = proto::audio(b.seq, b.position as u64, flags, n, &b.samples);
                match session.blocks.try_send(frame) {
                    Ok(()) => session.sent.fetch_add(1, Ordering::Relaxed),
                    Err(_) => session.dropped.fetch_add(1, Ordering::Relaxed),
                };
            },
        );
    }
}

fn check(listen: &Listen, rx: usize, tx: usize) -> Result<(), String> {
    if listen.channels.is_empty() || listen.channels.len() > proto::MAX_CHANNELS {
        return Err("choose one or two channels".into());
    }
    if listen.who.len() > 200 {
        return Err("name too long".into());
    }
    for c in &listen.channels {
        let (count, what) = match c.dir {
            Direction::Rx => (rx, "input"),
            Direction::Tx => (tx, "output"),
        };
        if c.n == 0 || c.n > count {
            return Err(format!("there is no {what} {}", c.n));
        }
    }
    Ok(())
}

/// Accept listeners forever. The socket is usable by the owner and group.
pub async fn serve(path: &Path, monitor: Arc<Monitor>, rx: usize, tx: usize) -> std::io::Result<()> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    loop {
        let (stream, _) = listener.accept().await?;
        let monitor = monitor.clone();
        tokio::spawn(async move {
            if let Err(e) = session(stream, monitor, rx, tx).await {
                warn!("monitor: {e}");
            }
        });
    }
}

async fn session(stream: UnixStream, monitor: Arc<Monitor>, rx: usize, tx: usize) -> std::io::Result<()> {
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::new(read.take(4096));
    let mut line = String::new();
    tokio::time::timeout(HELLO_TIMEOUT, read.read_line(&mut line))
        .await
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
    let listen = serde_json::from_str::<Listen>(&line)
        .map_err(|e| e.to_string())
        .and_then(|l| check(&l, rx, tx).map(|_| l));
    let listen = match listen {
        Ok(l) => l,
        Err(e) => {
            write.write_all(format!("{}\n", json!({ "error": e })).as_bytes()).await?;
            return Ok(());
        }
    };
    write.write_all(b"{}\n").await?;
    let (blocks, mut queue) = mpsc::channel(QUEUE);
    let (taken, mut taken_by) = oneshot::channel();
    let s = Arc::new(Session {
        id: monitor.ids.fetch_add(1, Ordering::Relaxed),
        who: listen.who,
        since: unix_now(),
        channels: listen.channels,
        blocks,
        taken: Mutex::new(Some(taken)),
        sent: AtomicU64::new(0),
        dropped: AtomicU64::new(0),
        late: AtomicU64::new(0),
    });
    let id = s.id;
    monitor.replace(s);
    let mut rest = [0u8; 64];
    let result = async {
        loop {
            // Being taken over comes first: the queue closes at the same moment.
            tokio::select! {
                biased;
                event = &mut taken_by => {
                    if let Ok(e) = event {
                        proto::write_frame(&mut write, &proto::event(&e)).await?;
                    }
                    return Ok(());
                }
                frame = queue.recv() => match frame {
                    Some(f) => proto::write_frame(&mut write, &f).await?,
                    None => return Ok(()),
                },
                // The web says nothing more; reading only notices when it goes away.
                n = read.read(&mut rest) => if n? == 0 { return Ok(()) },
            }
        }
    }
    .await;
    monitor.end(id);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(channels: &[(Direction, usize)]) -> Listen {
        Listen {
            channels: channels.iter().map(|&(dir, n)| Channel { dir, n }).collect(),
            who: "test".into(),
        }
    }

    #[test]
    fn only_existing_channels() {
        use Direction::*;
        assert!(check(&listen(&[(Rx, 1)]), 2, 0).is_ok());
        assert!(check(&listen(&[(Rx, 2), (Tx, 64)]), 2, 64).is_ok());
        assert_eq!(check(&listen(&[(Tx, 1)]), 2, 0).unwrap_err(), "there is no output 1");
        assert_eq!(check(&listen(&[(Rx, 0)]), 2, 2).unwrap_err(), "there is no input 0");
        assert!(check(&listen(&[]), 2, 2).is_err());
        assert!(check(&listen(&[(Rx, 1), (Rx, 1), (Rx, 1)]), 2, 2).is_err());
    }

    async fn connect(path: &Path, body: &str) -> (UnixStream, String) {
        let mut s = UnixStream::connect(path).await.unwrap();
        s.write_all(format!("{body}\n").as_bytes()).await.unwrap();
        let mut answer = vec![];
        let mut byte = [0];
        while s.read_exact(&mut byte).await.is_ok() && byte[0] != b'\n' {
            answer.push(byte[0]);
        }
        (s, String::from_utf8(answer).unwrap())
    }

    /// Taken over while nobody else holds the session: its queue closes at the same moment, and the
    /// old listener must still be told who took over.
    #[tokio::test]
    async fn the_old_listener_is_always_told() {
        let path = std::env::temp_dir().join(format!("pi-dante-monitor-told-{}.sock", std::process::id()));
        let monitor = Arc::new(Monitor::default());
        let (p, m) = (path.clone(), monitor.clone());
        tokio::spawn(async move { serve(&p, m, 2, 2).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let body = r#"{"channels":[{"dir":"rx","n":1}],"who":"x"}"#;
        let (mut old, _) = connect(&path, body).await;
        for round in 0..30 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let (new, _) = connect(&path, body).await;
            let f = proto::read_frame(&mut old).await.unwrap();
            assert_eq!(f.as_deref().map(|f| f[0]), Some(proto::EVENT), "round {round}");
            old = new;
        }
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn a_new_listener_takes_over() {
        let path = std::env::temp_dir().join(format!("pi-dante-monitor-{}.sock", std::process::id()));
        let monitor = Arc::new(Monitor::default());
        let (p, m) = (path.clone(), monitor.clone());
        tokio::spawn(async move { serve(&p, m, 2, 2).await });
        tokio::time::sleep(Duration::from_millis(100)).await;

        let (_, answer) = connect(&path, r#"{"channels":[{"dir":"rx","n":3}],"who":"x"}"#).await;
        assert!(answer.contains("there is no input 3"), "{answer}");
        assert!(monitor.status().is_none());

        let (mut first, answer) = connect(&path, r#"{"channels":[{"dir":"rx","n":1}],"who":"Chrome · macOS (10.0.0.2)"}"#).await;
        assert_eq!(answer, "{}");
        tokio::time::sleep(Duration::from_millis(50)).await;
        let s = monitor.status().unwrap();
        assert_eq!(s.who, "Chrome · macOS (10.0.0.2)");
        // What the tap would send arrives.
        let session = monitor.current().unwrap();
        session.blocks.try_send(proto::audio(0, 0, 0, 1, &[256; 480])).unwrap();
        let f = proto::read_frame(&mut first).await.unwrap().unwrap();
        assert_eq!(proto::parse_audio(&f).unwrap().samples, vec![256; 480]);

        let (_second, answer) = connect(
            &path,
            r#"{"channels":[{"dir":"tx","n":2},{"dir":"rx","n":1}],"who":"Chrome · Windows (10.0.0.3)"}"#,
        )
        .await;
        assert_eq!(answer, "{}");
        let f = proto::read_frame(&mut first).await.unwrap().unwrap();
        assert_eq!(f[0], proto::EVENT);
        let e: serde_json::Value = serde_json::from_slice(&f[1..]).unwrap();
        assert_eq!(
            (e["type"].as_str(), e["who"].as_str()),
            (Some("taken"), Some("Chrome · Windows (10.0.0.3)"))
        );
        assert!(proto::read_frame(&mut first).await.unwrap().is_none(), "the old one is closed");
        assert_eq!(monitor.status().unwrap().who, "Chrome · Windows (10.0.0.3)");

        drop(_second);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(monitor.status().is_none(), "leaving ends the session");
        std::fs::remove_file(path).unwrap();
    }
}
