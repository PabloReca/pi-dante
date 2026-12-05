//! Listening to one or two channels from the web.
//!
//! The web connects to the monitor socket and sends one JSON line, a [`Listen`]. The audio service
//! answers with one JSON line (`{}` or `{"error": ...}`) and then streams frames, each a 32-bit
//! little-endian length followed by the frame. A frame is either audio or an event:
//!
//! - audio: kind 1, channels, flags (bit 0: audio missing before this block; bit 1: read late,
//!   may hold silence instead of audio), 0, sequence (u32),
//!   media clock position (u64), then the samples interleaved, 24 bits little endian each. The
//!   sequence counts every block made, so a jump means blocks were dropped.
//! - event: kind 2, then a JSON object, such as `{"type":"taken","who":...,"at":...}`.
//!
//! Only one listener at a time: a new one takes over, and the old one gets a `taken` event.
//! The web passes frames to the browser as they are.

use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const AUDIO: u8 = 1;
pub const EVENT: u8 = 2;
pub const HEADER: usize = 16;
/// Flag: audio is missing just before this block.
pub const GAP: u8 = 1;
/// Flag: read late, so part of it may be silence instead of audio.
pub const LATE: u8 = 2;
/// One or two channels.
pub const MAX_CHANNELS: usize = 2;
const MAX_FRAME: usize = 64 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// From the network.
    Rx,
    /// To the network.
    Tx,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub dir: Direction,
    /// From 1.
    pub n: usize,
}

/// Start listening; whoever was listening is told who took over.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Listen {
    /// One (mono) or two (left, right).
    pub channels: Vec<Channel>,
    /// Browser and address, shown to the others.
    pub who: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Status {
    pub who: String,
    /// Seconds since 1970.
    pub since: u64,
    pub channels: Vec<Channel>,
    /// Blocks sent to the web, and dropped because it did not keep up.
    pub sent: u64,
    pub dropped: u64,
    /// Blocks read late (see `LATE`).
    #[serde(default)]
    pub late: u64,
}

/// Audio frame: samples are 32-bit, of which the top 24 are sent.
pub fn audio(seq: u32, position: u64, flags: u8, channels: usize, samples: &[i32]) -> Vec<u8> {
    let mut f = Vec::with_capacity(HEADER + samples.len() * 3);
    f.extend_from_slice(&[AUDIO, channels as u8, flags, 0]);
    f.extend_from_slice(&seq.to_le_bytes());
    f.extend_from_slice(&position.to_le_bytes());
    for s in samples {
        f.extend_from_slice(&(s >> 8).to_le_bytes()[..3]);
    }
    f
}

pub fn event(json: &serde_json::Value) -> Vec<u8> {
    let mut f = vec![EVENT];
    f.extend_from_slice(json.to_string().as_bytes());
    f
}

/// An audio frame read back.
#[derive(Debug, PartialEq)]
pub struct Audio {
    pub seq: u32,
    pub position: u64,
    pub flags: u8,
    pub channels: usize,
    /// Interleaved, back to 32 bits (the low 8 are zero).
    pub samples: Vec<i32>,
}

pub fn parse_audio(f: &[u8]) -> Option<Audio> {
    if f.len() < HEADER || f[0] != AUDIO || f[1] == 0 || !(f.len() - HEADER).is_multiple_of(3 * f[1] as usize) {
        return None;
    }
    Some(Audio {
        seq: u32::from_le_bytes(f[4..8].try_into().ok()?),
        position: u64::from_le_bytes(f[8..16].try_into().ok()?),
        flags: f[2],
        channels: f[1] as usize,
        samples: f[HEADER..]
            .as_chunks::<3>()
            .0
            .iter()
            .map(|b| i32::from_le_bytes([0, b[0], b[1], b[2]]))
            .collect(),
    })
}

/// Sequence number of an audio frame, without reading the samples.
pub fn seq(f: &[u8]) -> Option<u32> {
    (f.len() >= HEADER && f[0] == AUDIO).then(|| u32::from_le_bytes([f[4], f[5], f[6], f[7]]))
}

pub async fn write_frame(w: &mut (impl AsyncWrite + Unpin), frame: &[u8]) -> io::Result<()> {
    let mut b = Vec::with_capacity(4 + frame.len());
    b.extend_from_slice(&(frame.len() as u32).to_le_bytes());
    b.extend_from_slice(frame);
    w.write_all(&b).await
}

/// `None` at the end of the stream.
pub async fn read_frame(r: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0; 4];
    match r.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too long"));
    }
    let mut f = vec![0; len];
    r.read_exact(&mut f).await?;
    Ok(Some(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_keeps_24_bits_exactly() {
        let samples = [i32::MAX, i32::MIN, 0, -256, 256, 0x1234_5678, -0x1234_5678];
        let f = audio(7, u64::MAX - 1, GAP | LATE, 1, &samples);
        assert_eq!(f.len(), HEADER + 3 * samples.len());
        assert_eq!(seq(&f), Some(7));
        let a = parse_audio(&f).unwrap();
        assert_eq!((a.seq, a.position, a.flags, a.channels), (7, u64::MAX - 1, GAP | LATE, 1));
        let want: Vec<i32> = samples.iter().map(|s| s & !0xff).collect();
        assert_eq!(a.samples, want);
    }

    #[test]
    fn bad_frames_are_refused() {
        let f = audio(1, 0, 0, 2, &[1, 2, 3, 4]);
        assert!(parse_audio(&f[..f.len() - 3]).is_none());
        assert!(parse_audio(&event(&serde_json::json!({"type": "taken"}))).is_none());
        assert_eq!(seq(&event(&serde_json::json!({}))), None);
    }

    #[test]
    fn listen_is_strict_json() {
        let l: Listen = serde_json::from_str(r#"{"channels":[{"dir":"rx","n":3},{"dir":"tx","n":1}],"who":"x"}"#).unwrap();
        assert_eq!(l.channels[1], Channel { dir: Direction::Tx, n: 1 });
        assert!(serde_json::from_str::<Listen>(r#"{"channels":[],"who":"x","more":1}"#).is_err());
        assert!(serde_json::from_str::<Listen>(r#"{"channels":[{"dir":"up","n":1}],"who":"x"}"#).is_err());
    }

    #[tokio::test]
    async fn frames_round_trip() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        write_frame(&mut a, b"hello").await.unwrap();
        write_frame(&mut a, &audio(1, 2, 0, 1, &[1 << 8])).await.unwrap();
        drop(a);
        assert_eq!(read_frame(&mut b).await.unwrap().unwrap(), b"hello");
        assert_eq!(parse_audio(&read_frame(&mut b).await.unwrap().unwrap()).unwrap().samples, [1 << 8]);
        assert!(read_frame(&mut b).await.unwrap().is_none());
    }
}
