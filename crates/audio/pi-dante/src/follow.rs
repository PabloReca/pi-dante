use crate::clock::Clock;
use std::{thread, time::Duration};

/// Small backwards steps of the clock are ignored up to this many frames.
const BACKSTEP: usize = 4800;

/// Splits a moving position into consecutive ranges.
pub struct Follower {
    last: Option<usize>,
    max: usize,
}

impl Follower {
    /// Gaps longer than `max` frames are skipped.
    pub fn new(max: usize) -> Self {
        Self { last: None, max }
    }

    pub fn advance(&mut self, to: usize) -> Option<(usize, usize)> {
        let Some(from) = self.last else {
            self.last = Some(to);
            return None;
        };
        let n = to.wrapping_sub(from);
        if n == 0 || n.wrapping_neg() <= BACKSTEP {
            return None;
        }
        self.last = Some(to);
        (n <= self.max).then_some((from, to))
    }
}

/// Call `f(from, to)` with consecutive ranges, `lag` frames behind the media clock.
pub fn follow(mut clock: Clock, lag: usize, max: usize, mut f: impl FnMut(usize, usize)) {
    let mut follower = Follower::new(max);
    loop {
        thread::sleep(Duration::from_millis(1));
        let Some(now) = clock.position() else { continue };
        if let Some((from, to)) = follower.advance(now.wrapping_sub(lag)) {
            f(from, to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_consecutive() {
        let mut f = Follower::new(1000);
        let start = usize::MAX - 20; // wraps
        assert_eq!(f.advance(start), None);
        let mut expected = start;
        for k in 1..10usize {
            let to = start.wrapping_add(k * 48);
            assert_eq!(f.advance(to), Some((expected, to)));
            expected = to;
        }
    }

    #[test]
    fn ignores_small_back_steps() {
        let mut f = Follower::new(1000);
        f.advance(10_000);
        assert_eq!(f.advance(9_990), None);
        assert_eq!(f.advance(10_000), None);
        assert_eq!(f.advance(10_010), Some((10_000, 10_010)));
    }

    #[test]
    fn skips_jumps_and_continues() {
        let mut f = Follower::new(1000);
        f.advance(0);
        for jump in [1_000_000usize, 500_000] {
            assert_eq!(f.advance(jump), None);
            assert_eq!(f.advance(jump + 48), Some((jump, jump + 48)));
        }
    }
}
