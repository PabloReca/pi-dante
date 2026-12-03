use std::sync::atomic::{AtomicI32, Ordering};

/// Multi-channel sample ring indexed by media clock position.
pub struct MediaRing {
    channels: Vec<Box<[AtomicI32]>>,
    mask: usize,
}

impl MediaRing {
    /// `frames` must be a power of two, so positions may wrap.
    pub fn new(channels: usize, frames: usize) -> Self {
        assert!(frames.is_power_of_two());
        let channels = (0..channels).map(|_| (0..frames).map(|_| AtomicI32::new(0)).collect()).collect();
        Self { channels, mask: frames - 1 }
    }

    pub fn channels(&self) -> usize {
        self.channels.len()
    }

    pub fn frames(&self) -> usize {
        self.mask + 1
    }

    pub fn channel(&self, index: usize) -> &[AtomicI32] {
        &self.channels[index]
    }

    /// Write interleaved frames starting at `pos`.
    pub fn write(&self, pos: usize, interleaved: &[i32]) {
        let n = self.channels.len();
        if n == 0 {
            return;
        }
        for (i, frame) in interleaved.chunks_exact(n).enumerate() {
            for (ch, s) in self.channels.iter().zip(frame) {
                ch[pos.wrapping_add(i) & self.mask].store(*s, Ordering::Relaxed);
            }
        }
    }

    /// Read interleaved frames and replace them with silence, so stale audio never repeats.
    pub fn take(&self, pos: usize, interleaved: &mut [i32]) {
        let n = self.channels.len();
        if n == 0 {
            return;
        }
        for (i, frame) in interleaved.chunks_exact_mut(n).enumerate() {
            for (ch, s) in self.channels.iter().zip(frame) {
                *s = ch[pos.wrapping_add(i) & self.mask].swap(0, Ordering::Relaxed);
            }
        }
    }

    /// Highest absolute sample in a range, per channel.
    pub fn peaks(&self, pos: usize, frames: usize) -> Vec<u32> {
        self.channels
            .iter()
            .map(|ch| {
                (0..frames.min(self.mask + 1))
                    .map(|i| ch[pos.wrapping_add(i) & self.mask].load(Ordering::Relaxed).unsigned_abs())
                    .max()
                    .unwrap_or(0)
            })
            .collect()
    }

    pub fn clear(&self, pos: usize, frames: usize) {
        for ch in &self.channels {
            for i in 0..frames.min(self.mask + 1) {
                ch[pos.wrapping_add(i) & self.mask].store(0, Ordering::Relaxed);
            }
        }
    }
}
