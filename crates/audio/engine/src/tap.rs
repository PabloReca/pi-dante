//! Copies a few channels out of the rings for listening, without taking audio from anyone.
//!
//! The tap reads up to the media clock with `MediaRing::peek`. The USB playback takes received
//! audio a few milliseconds behind the clock, so the tap must keep up; if it falls far behind, it
//! jumps to the present and marks the gap instead of catching up. Reading more than [`LATE`]
//! frames after the clock is marked too: on inputs, those frames may have been taken already.

/// Frames per block: 10 ms.
pub const BLOCK: usize = 480;
/// Read later than this after the clock, the block is marked `late`: 4 ms, the margin before
/// the USB playback takes received audio.
pub const LATE: usize = 192;
/// Further behind than this, the tap jumps to the present.
const MAX_BEHIND: usize = 4800;
/// Small backwards steps of the clock are ignored up to this many frames.
const BACKSTEP: usize = 4800;

/// Consecutive frames of the chosen channels, interleaved.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// Media clock position of the first frame.
    pub position: usize,
    /// One more for every block made, delivered or not.
    pub seq: u32,
    /// Audio is missing just before this block, because the tap fell behind.
    pub gap: bool,
    /// Part of this block was read late, so it may have silence instead of audio.
    pub late: bool,
    pub samples: Vec<i32>,
}

pub struct Tap {
    channels: usize,
    next: Option<usize>,
    start: usize,
    pending: Vec<i32>,
    scratch: Vec<i32>,
    seq: u32,
    gap: bool,
    late: bool,
}

impl Tap {
    pub fn new(channels: usize) -> Self {
        Self {
            channels,
            next: None,
            start: 0,
            pending: Vec::with_capacity(BLOCK * channels),
            scratch: Vec::with_capacity(BLOCK),
            seq: 0,
            gap: false,
            late: false,
        }
    }

    /// Read everything up to `now`. `read(index, position, out)` fills `out` from the index-th
    /// chosen channel; `emit` gets every finished block.
    pub fn advance(&mut self, now: usize, mut read: impl FnMut(usize, usize, &mut [i32]), mut emit: impl FnMut(Block)) {
        let Some(from) = self.next else {
            self.restart(now);
            return;
        };
        let behind = now.wrapping_sub(from);
        if behind == 0 || behind.wrapping_neg() <= BACKSTEP {
            return;
        }
        if behind > MAX_BEHIND {
            self.restart(now);
            self.gap = true;
            return;
        }
        if behind > LATE {
            self.late = true;
        }
        let mut pos = from;
        while pos != now {
            let filled = self.pending.len() / self.channels;
            let n = (BLOCK - filled).min(now.wrapping_sub(pos));
            self.pending.resize((filled + n) * self.channels, 0);
            for c in 0..self.channels {
                self.scratch.resize(n, 0);
                read(c, pos, &mut self.scratch);
                for (i, s) in self.scratch.iter().enumerate() {
                    self.pending[(filled + i) * self.channels + c] = *s;
                }
            }
            pos = pos.wrapping_add(n);
            if filled + n == BLOCK {
                emit(Block {
                    position: self.start,
                    seq: self.seq,
                    gap: self.gap,
                    late: std::mem::take(&mut self.late),
                    samples: std::mem::replace(&mut self.pending, Vec::with_capacity(BLOCK * self.channels)),
                });
                self.seq = self.seq.wrapping_add(1);
                self.gap = false;
                self.start = pos;
            }
        }
        self.next = Some(now);
    }

    fn restart(&mut self, now: usize) {
        self.pending.clear();
        self.next = Some(now);
        self.start = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, MediaRing, NetToDevice};
    use std::f64::consts::PI;

    const EPOCH: usize = usize::MAX - 100_000; // positions wrap during the tests

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn collect(tap: &mut Tap, ring: &MediaRing, chosen: &[usize], now: usize, out: &mut Vec<Block>) {
        tap.advance(now, |c, pos, buf| ring.peek(chosen[c], pos, buf), |b| out.push(b));
    }

    #[test]
    fn blocks_are_consecutive_and_exact() {
        let ring = MediaRing::new(3, 65536);
        let mut rng = Rng(7);
        let mut tap = Tap::new(2);
        let mut blocks = vec![];
        let mut now = EPOCH;
        collect(&mut tap, &ring, &[2, 0], now, &mut blocks);
        for _ in 0..6000 {
            let step = 1 + (rng.next() * LATE as f64) as usize;
            for i in 0..step {
                let p = now.wrapping_add(i);
                ring.write(p, &[p as i32, -1, -(p as i32)]);
            }
            now = now.wrapping_add(step);
            collect(&mut tap, &ring, &[2, 0], now, &mut blocks);
        }
        assert!(blocks.len() > 500);
        for (k, b) in blocks.iter().enumerate() {
            assert_eq!(b.seq, k as u32);
            assert_eq!(b.position, EPOCH.wrapping_add(k * BLOCK));
            assert!(!b.gap && !b.late);
            let want: Vec<i32> = (0..BLOCK)
                .flat_map(|i| {
                    let p = b.position.wrapping_add(i) as i32;
                    [-p, p]
                })
                .collect();
            assert_eq!(b.samples, want, "block {k}");
        }
    }

    #[test]
    fn far_behind_jumps_and_marks_the_gap() {
        let ring = MediaRing::new(1, 65536);
        let mut tap = Tap::new(1);
        let mut blocks = vec![];
        collect(&mut tap, &ring, &[0], 0, &mut blocks);
        collect(&mut tap, &ring, &[0], 960, &mut blocks);
        assert_eq!(blocks.len(), 2);
        // A small step back is ignored, a big step forward is a jump.
        collect(&mut tap, &ring, &[0], 900, &mut blocks);
        collect(&mut tap, &ring, &[0], 960 + 100_000, &mut blocks);
        assert_eq!(blocks.len(), 2);
        collect(&mut tap, &ring, &[0], 960 + 100_000 + BLOCK, &mut blocks);
        let last = blocks.last().unwrap();
        assert_eq!((last.seq, last.position, last.gap), (2, 960 + 100_000, true));
        collect(&mut tap, &ring, &[0], 960 + 100_000 + 2 * BLOCK, &mut blocks);
        assert!(!blocks.last().unwrap().gap);
    }

    #[test]
    fn reading_late_is_marked() {
        let ring = MediaRing::new(1, 65536);
        let mut tap = Tap::new(1);
        let mut blocks = vec![];
        collect(&mut tap, &ring, &[0], 0, &mut blocks);
        collect(&mut tap, &ring, &[0], 100, &mut blocks);
        collect(&mut tap, &ring, &[0], 100 + LATE + 1, &mut blocks); // in the first block
        let mut now = 100 + LATE + 1;
        while now < 5 * BLOCK {
            now += 96;
            collect(&mut tap, &ring, &[0], now, &mut blocks);
        }
        let late: Vec<bool> = blocks.iter().map(|b| b.late).collect();
        assert_eq!(late, [true, false, false, false, false]);
        assert!(blocks.iter().all(|b| !b.gap));
    }

    /// The USB playback takes received audio a little behind the clock. A tap that wakes every
    /// millisecond, sometimes 2 ms late, still gets every frame, and the playback loses none.
    #[test]
    fn keeps_up_with_the_usb_playback() {
        const FS: f64 = 48000.0;
        const PERIOD: usize = 96;
        let hz = 997.0;
        let sine = |p: usize| ((2.0 * PI * hz / FS * p.wrapping_sub(EPOCH) as f64).sin() * 1e9) as i32;
        let ring = MediaRing::new(1, 65536);
        let mut playback = NetToDevice::new(
            1,
            Config {
                sample_rate: 48000,
                target: 240 + 3 * PERIOD,
                resync_threshold: 960,
            },
        );
        let mut tap = Tap::new(1);
        let mut rng = Rng(99);
        let mut blocks = vec![];
        let (mut written, mut out, mut played) = (EPOCH, Vec::new(), Vec::new());
        let (mut next_tap, mut next_play) = (0.0, 0.0);
        let mut t: f64 = 0.0;
        while t < 30.0 {
            let now = EPOCH.wrapping_add((t * FS) as usize);
            // The network writes everything up to the clock.
            while now.wrapping_sub(written) as isize > 0 {
                ring.write(written, &[sine(written)]);
                written = written.wrapping_add(1);
            }
            if t >= next_tap {
                collect(&mut tap, &ring, &[0], now, &mut blocks);
                let late = if rng.next() < 0.01 { 0.002 } else { rng.next() * 0.0002 };
                next_tap += 0.001 + late;
            }
            if t >= next_play {
                playback.process(&mut out, PERIOD, now, 2 * PERIOD, &ring);
                played.extend_from_slice(&out);
                next_play += PERIOD as f64 / FS;
            }
            t += 1.0 / FS;
        }
        assert!(blocks.len() > 2900);
        for b in &blocks[1..] {
            assert!(!b.gap && !b.late, "block {}", b.seq);
            let want: Vec<i32> = (0..BLOCK).map(|i| sine(b.position.wrapping_add(i))).collect();
            assert_eq!(b.samples, want, "block {}", b.seq);
        }
        // The playback still gets the whole tone: no frame was lost to the tap.
        let k = 2.0 * (2.0 * PI * hz / FS).cos();
        let tail: Vec<f64> = played[48000..].iter().map(|s| *s as f64 / 1e9).collect();
        let glitch = tail.windows(3).map(|w| (w[2] + w[0] - k * w[1]).abs()).fold(0.0, f64::max);
        assert!(glitch < 1e-4, "playback glitch {glitch:e}");
    }
}
