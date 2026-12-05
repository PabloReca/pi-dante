//! One JSON request and one JSON response per connection, over a Unix socket.
//! Listening (see `monitor`) has its own socket, which streams audio.

pub mod monitor;

use serde::{Deserialize, Serialize};
use std::{future::Future, io, os::unix::fs::PermissionsExt, path::Path, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

pub const AUDIO_SOCKET: &str = "/run/pi-dante/audio.sock";
pub const CLOCK_SOCKET: &str = "/run/pi-dante/clock.sock";
pub const MONITOR_SOCKET: &str = "/run/pi-dante/monitor.sock";
const MAX_MESSAGE: u64 = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status {},
    /// `rx` starts at 1.
    Subscribe {
        rx: usize,
        channel: String,
        device: String,
    },
    Unsubscribe {
        rx: usize,
    },
    /// Test tone instead of the local device's audio, on the given transmit channels (from 1;
    /// all when absent), at the given level (-60 to 0 dBFS). Both choices are kept for the next
    /// time. Immediate.
    SetTone {
        on: bool,
        #[serde(default)]
        channels: Option<Vec<usize>>,
        #[serde(default)]
        dbfs: Option<f64>,
    },
    /// Receive and transmit channels, 0 to 64 each. Takes effect by restarting.
    SetChannels {
        rx: usize,
        tx: usize,
    },
    Restart {},
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Response {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<AudioStatus>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AudioStatus {
    pub name: String,
    /// Most channels each way.
    #[serde(default)]
    pub max_channels: usize,
    /// Most channels each way over USB.
    #[serde(default)]
    pub max_usb_channels: usize,
    pub version: String,
    pub tone: Tone,
    pub sample_rate: u32,
    pub latency_ms: f64,
    pub clock_ready: bool,
    pub uptime_s: u64,
    pub rx: Vec<Channel>,
    pub tx: Vec<Channel>,
    pub usb: Option<Usb>,
    pub devices: Vec<Device>,
    /// Who is listening, if anyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<monitor::Status>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Tone {
    pub on: bool,
    pub hz: f64,
    pub dbfs: f64,
    /// Transmit channels it goes to, from 1.
    pub channels: Vec<usize>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Channel {
    pub name: String,
    /// Recent peak in dBFS. `None` is digital silence.
    pub peak_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Source {
    pub channel: String,
    pub device: String,
    pub state: SourceState,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceState {
    Searching,
    Connecting,
    Receiving,
    Failed,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Usb {
    pub capture: Stream,
    pub playback: Stream,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Stream {
    pub open: bool,
    pub active: bool,
    pub drift_ppm: f64,
    pub resyncs: u64,
    /// Times the device buffer ran empty or full.
    #[serde(default)]
    pub xruns: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Device {
    pub name: String,
    pub channels: Vec<String>,
}

fn invalid(e: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

async fn timed<T>(f: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    tokio::time::timeout(TIMEOUT, f)
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

pub async fn call(path: &Path, request: &Request) -> io::Result<Response> {
    timed(async {
        let mut s = UnixStream::connect(path).await?;
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        s.write_all(&line).await?;
        let mut out = Vec::new();
        s.take(MAX_MESSAGE).read_to_end(&mut out).await?;
        serde_json::from_slice(&out).map_err(invalid)
    })
    .await
}

/// Read the JSON document the clock service writes to anyone who connects.
pub async fn read_clock(path: &Path) -> io::Result<serde_json::Value> {
    timed(async {
        let s = UnixStream::connect(path).await?;
        let mut out = Vec::new();
        s.take(MAX_MESSAGE).read_to_end(&mut out).await?;
        serde_json::from_slice(&out).map_err(invalid)
    })
    .await
}

/// Serve requests forever. The socket is usable by the owner and group.
pub async fn serve<F, R>(path: &Path, handler: F) -> io::Result<()>
where
    F: Fn(Request) -> R + Send + Sync + 'static,
    R: Future<Output = Response> + Send + 'static,
{
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    let handler = Arc::new(handler);
    loop {
        let (stream, _) = listener.accept().await?;
        let handler = handler.clone();
        tokio::spawn(async move {
            let _ = timed(async {
                let (read, mut write) = stream.into_split();
                let mut line = String::new();
                BufReader::new(read.take(MAX_MESSAGE)).read_line(&mut line).await?;
                let response = match serde_json::from_str(&line) {
                    Ok(request) => handler(request).await,
                    Err(e) => Response {
                        error: Some(e.to_string()),
                        ..Default::default()
                    },
                };
                write.write_all(&serde_json::to_vec(&response)?).await
            })
            .await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn socket(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("pi-dante-{name}-{}.sock", std::process::id()))
    }

    #[tokio::test]
    async fn round_trip() {
        let path = socket("rt");
        let p = path.clone();
        tokio::spawn(async move {
            serve(&p, |r| async move {
                Response {
                    error: Some(format!("{r:?}")),
                    ..Default::default()
                }
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let req = Request::Subscribe {
            rx: 1,
            channel: "01".into(),
            device: "x".into(),
        };
        assert_eq!(call(&path, &req).await.unwrap().error.unwrap(), format!("{req:?}"));
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o660);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn bad_requests_get_an_error() {
        let path = socket("bad");
        let p = path.clone();
        tokio::spawn(async move { serve(&p, |_| async { Response::default() }).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        for bad in ["nonsense\n", "{\"cmd\":\"reboot\"}\n", "{\"cmd\":\"restart\",\"x\":1}\n"] {
            let mut s = UnixStream::connect(&path).await.unwrap();
            s.write_all(bad.as_bytes()).await.unwrap();
            let mut out = Vec::new();
            s.read_to_end(&mut out).await.unwrap();
            let r: Response = serde_json::from_slice(&out).unwrap();
            assert!(r.error.is_some(), "{bad}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn missing_service_is_an_error() {
        assert!(call(&socket("none"), &Request::Status {}).await.is_err());
    }
}
