use std::f64::consts::PI;

const TAPS: usize = 64;
const PHASES: usize = 1024;
const KAISER_BETA: f64 = 10.0;

/// Windowed-sinc interpolator for ratios very close to 1.
pub struct Resampler {
    channels: usize,
    table: Vec<f32>,
    /// One contiguous history per channel.
    history: Vec<Vec<f32>>,
    /// Fractional read position into the history.
    position: f64,
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-14 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

impl Resampler {
    pub fn new(channels: usize) -> Self {
        let half = (TAPS / 2) as f64;
        let mut table = Vec::with_capacity((PHASES + 1) * TAPS);
        for phase in 0..=PHASES {
            let frac = phase as f64 / PHASES as f64;
            let row: Vec<f64> = (0..TAPS)
                .map(|t| {
                    let x = t as f64 - (half - 1.0) - frac;
                    let sinc = if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) };
                    let w = (1.0 - (x / half).powi(2)).max(0.0).sqrt();
                    sinc * bessel_i0(KAISER_BETA * w) / bessel_i0(KAISER_BETA)
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|v| (v / sum) as f32));
        }
        let mut r = Self {
            channels,
            table,
            history: vec![Vec::new(); channels],
            position: 0.0,
        };
        r.reset();
        r
    }

    pub fn reset(&mut self) {
        for h in &mut self.history {
            h.clear();
            h.resize(TAPS / 2 - 1, 0.0);
        }
        self.position = 0.0;
    }

    /// Input frames that arrived but were not consumed yet.
    pub fn pending(&self) -> f64 {
        (self.history[0].len() - (TAPS / 2 - 1)) as f64 - self.position
    }

    /// Input frames still needed before `output` frames can be produced at `step`.
    pub fn input_needed(&self, output: usize, step: f64) -> usize {
        if output == 0 {
            return 0;
        }
        let last = (self.position + step * (output - 1) as f64) as usize;
        (last + TAPS + 1).saturating_sub(self.history[0].len())
    }

    pub fn push(&mut self, interleaved: &[i32]) {
        for (c, h) in self.history.iter_mut().enumerate() {
            h.extend(interleaved[c..].iter().step_by(self.channels).map(|s| *s as f32));
        }
    }

    /// Append up to `max` output frames, advancing `step` input frames for each.
    pub fn pull(&mut self, step: f64, max: usize, out: &mut Vec<i32>) -> usize {
        let len = self.history[0].len();
        let mut produced = 0;
        while produced < max {
            let base = self.position as usize;
            if base + TAPS > len {
                break;
            }
            let phase = (self.position - base as f64) * PHASES as f64;
            let row = phase as usize;
            let mix = (phase - row as f64) as f32;
            let a = &self.table[row * TAPS..(row + 1) * TAPS];
            let b = &self.table[(row + 1) * TAPS..(row + 2) * TAPS];
            for h in &self.history {
                let mut acc = 0f64;
                for ((x, a), b) in h[base..base + TAPS].iter().zip(a).zip(b) {
                    acc += (*x * (a + (b - a) * mix)) as f64;
                }
                out.push(acc.round() as i32);
            }
            self.position += step;
            produced += 1;
        }
        let drop = (self.position as usize).min(len);
        if drop > 0 {
            for h in &mut self.history {
                h.drain(..drop);
            }
            self.position -= drop as f64;
        }
        produced
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Level of everything except the best-fit sine, relative to the sine, in dB.
    fn residual_db(x: &[i32], freq: f64) -> f64 {
        let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let (s, c) = (2.0 * PI * freq * i as f64).sin_cos();
            let v = *v as f64;
            ss += s * s;
            cc += c * c;
            sc += s * c;
            xs += v * s;
            xc += v * c;
        }
        let det = ss * cc - sc * sc;
        let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
        let (mut err, mut sig) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let (s, c) = (2.0 * PI * freq * i as f64).sin_cos();
            let fit = a * s + b * c;
            err += (*v as f64 - fit).powi(2);
            sig += fit * fit;
        }
        10.0 * (err / sig).log10()
    }

    #[test]
    fn tones_stay_clean() {
        for (hz, limit) in [(100.0, -100.0), (997.0, -100.0), (10_000.0, -100.0), (19_000.0, -95.0)] {
            for ppm in [-300.0, 0.0, 7.0, 300.0] {
                let step = 1.0 + ppm * 1e-6;
                let mut r = Resampler::new(1);
                let mut out = Vec::new();
                for block in 0..400usize {
                    let input: Vec<i32> = (0..240)
                        .map(|i| {
                            let n = (block * 240 + i) as f64;
                            ((2.0 * PI * hz / 48000.0 * n).sin() * 1e9) as i32
                        })
                        .collect();
                    r.push(&input);
                    r.pull(step, usize::MAX, &mut out);
                }
                let db = residual_db(&out[2000..90_000], hz * step / 48000.0);
                assert!(db < limit, "{hz} Hz at {ppm} ppm: {db:.1} dB");
            }
        }
    }

    #[test]
    fn input_needed_is_enough() {
        let mut r = Resampler::new(2);
        for k in 0..2000 {
            let step = 1.0 + 1e-3 * ((k % 7) as f64 - 3.0) / 3.0;
            let n = r.input_needed(96, step);
            r.push(&vec![0; n * 2]);
            let mut out = Vec::new();
            assert_eq!(r.pull(step, 96, &mut out), 96);
        }
    }

    #[test]
    fn full_scale_does_not_wrap() {
        let mut r = Resampler::new(1);
        r.push(&vec![i32::MAX; 1000]);
        let mut out = Vec::new();
        r.pull(1.0001, usize::MAX, &mut out);
        assert!(out[100..800].iter().all(|s| *s > i32::MAX / 2));
    }
}
