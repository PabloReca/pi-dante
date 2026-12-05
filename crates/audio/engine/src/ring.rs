use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

/// Multi-channel sample ring indexed by media clock position.
pub struct MediaRing {
    channels: Vec<Box<[AtomicI32]>>,
    mask: usize,
    /// Channels kept for a second writer (the oscillator): bit i is channel i.
    reserved: AtomicU64,
}

impl MediaRing {
    /// `frames` must be a power of two, so positions may wrap.
    pub fn new(channels: usize, frames: usize) -> Self {
        assert!(frames.is_power_of_two());
        let channels = (0..channels).map(|_| (0..frames).map(|_| AtomicI32::new(0)).collect()).collect();
        Self {
            channels,
            mask: frames - 1,
            reserved: AtomicU64::new(0),
        }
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

    /// Write interleaved frames starting at `pos`, except on reserved channels.
    pub fn write(&self, pos: usize, interleaved: &[i32]) {
        self.write_where(pos, interleaved, !self.reserved())
    }

    /// Write interleaved frames starting at `pos`, only on reserved channels.
    pub fn write_reserved(&self, pos: usize, interleaved: &[i32]) {
        self.write_where(pos, interleaved, self.reserved())
    }

    /// Channels that `write` leaves alone, as a bit mask (channel 0 is bit 0). Up to 64 channels.
    pub fn reserved(&self) -> u64 {
        self.reserved.load(Ordering::Relaxed)
    }

    pub fn reserve(&self, channels: u64) {
        self.reserved.store(channels, Ordering::Relaxed);
    }

    fn write_where(&self, pos: usize, interleaved: &[i32], channels: u64) {
        let n = self.channels.len();
        if n == 0 || channels == 0 {
            return;
        }
        for (i, frame) in interleaved.chunks_exact(n).enumerate() {
            for (c, (ch, s)) in self.channels.iter().zip(frame).enumerate() {
                if channels >> c & 1 == 1 {
                    ch[pos.wrapping_add(i) & self.mask].store(*s, Ordering::Relaxed);
                }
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

    /// Read one channel without changing it, so other readers still get the audio.
    pub fn peek(&self, channel: usize, pos: usize, out: &mut [i32]) {
        let ch = &self.channels[channel];
        for (i, s) in out.iter_mut().enumerate() {
            *s = ch[pos.wrapping_add(i) & self.mask].load(Ordering::Relaxed);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_channels_have_one_writer() {
        let r = MediaRing::new(3, 8);
        r.write(0, &[1, 1, 1]);
        r.reserve(0b010);
        r.write(1, &[2, 2, 2]);
        r.write_reserved(1, &[9, 9, 9]);
        r.write_reserved(2, &[9, 9, 9]);
        let mut out = [0; 9];
        r.take(0, &mut out);
        assert_eq!(out, [1, 1, 1, 2, 9, 2, 0, 9, 0]);
        r.reserve(0);
        r.write_reserved(3, &[5, 5, 5]);
        r.write(3, &[4, 4, 4]);
        let mut out = [0; 3];
        r.take(3, &mut out);
        assert_eq!(out, [4, 4, 4]);
    }

    #[test]
    fn peek_leaves_the_audio_for_the_others() {
        let r = MediaRing::new(2, 8);
        r.write(6, &[1, 10, 2, 20, 3, 30]); // wraps
        let mut x = [0; 3];
        r.peek(1, 6, &mut x);
        assert_eq!(x, [10, 20, 30]);
        let mut all = [0; 6];
        r.take(6, &mut all);
        assert_eq!(all, [1, 10, 2, 20, 3, 30]);
    }
}
