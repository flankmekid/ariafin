//! Linear-interpolation resampler and channel mapper.

/// Converts interleaved audio between sample rates and channel counts. It keeps
/// its phase and the last input frame between calls, so decoding packet by
/// packet produces the same output as converting the whole track at once.
pub(crate) struct Resampler {
    src_ch: usize,
    dst_ch: usize,
    /// Source frames advanced per output frame.
    step:   f64,
    /// Position of the next output frame; index 0 is `prev`, index 1 the first
    /// frame of the current input.
    pos:    f64,
    prev:   Vec<f32>,
    primed: bool,
}

impl Resampler {
    pub(crate) fn new(src_rate: u32, src_ch: usize, dst_rate: u32, dst_ch: usize) -> Self {
        let src_ch = src_ch.max(1);
        Self {
            src_ch,
            dst_ch: dst_ch.max(1),
            step:   src_rate.max(1) as f64 / dst_rate.max(1) as f64,
            pos:    0.0,
            prev:   vec![0.0; src_ch],
            primed: false,
        }
    }

    /// Forget the carried-over frame, e.g. after a seek.
    pub(crate) fn reset(&mut self) {
        self.primed = false;
    }

    /// Convert `input` and append the result to `out`.
    pub(crate) fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let (sc, dc) = (self.src_ch, self.dst_ch);
        let n = input.len() / sc;
        if n == 0 { return; }

        if self.step == 1.0 && sc == dc {
            out.extend_from_slice(&input[..n * sc]);
            return;
        }

        if !self.primed {
            self.prev.copy_from_slice(&input[..sc]);
            self.pos    = 1.0;
            self.primed = true;
        }

        let sample = |prev: &[f32], i: usize, c: usize| -> f32 {
            if i == 0 { prev[c] } else { input[(i - 1) * sc + c] }
        };

        out.reserve(((n as f64 / self.step) as usize + 1) * dc);
        while (self.pos as usize) < n {
            let lo   = self.pos as usize;
            let frac = (self.pos - lo as f64) as f32;
            for c in 0..dc {
                let src_c = c.min(sc - 1);
                let a = sample(&self.prev, lo, src_c);
                let b = sample(&self.prev, lo + 1, src_c);
                out.push(a + (b - a) * frac);
            }
            self.pos += self.step;
        }

        self.pos -= n as f64;
        self.prev.copy_from_slice(&input[(n - 1) * sc..n * sc]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_when_formats_match() {
        let mut r = Resampler::new(48_000, 2, 48_000, 2);
        let mut out = Vec::new();
        r.process(&[0.1, 0.2, 0.3, 0.4], &mut out);
        assert_eq!(out, vec![0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn chunked_output_matches_single_call() {
        let input: Vec<f32> = (0..64).map(|i| i as f32).collect();

        let mut whole = Vec::new();
        Resampler::new(44_100, 1, 48_000, 1).process(&input, &mut whole);

        let mut chunked = Vec::new();
        let mut r = Resampler::new(44_100, 1, 48_000, 1);
        for chunk in input.chunks(7) {
            r.process(chunk, &mut chunked);
        }

        assert_eq!(whole.len(), chunked.len());
        for (a, b) in whole.iter().zip(&chunked) {
            assert!((a - b).abs() < 1e-4, "{a} != {b}");
        }
    }

    #[test]
    fn upsamples_by_interpolating() {
        let mut out = Vec::new();
        Resampler::new(1, 1, 2, 1).process(&[0.0, 1.0, 2.0, 3.0], &mut out);
        assert_eq!(out, vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.5]);
    }

    #[test]
    fn maps_mono_to_stereo() {
        let mut out = Vec::new();
        Resampler::new(1, 1, 2, 2).process(&[0.0, 1.0], &mut out);
        assert_eq!(out, vec![0.0, 0.0, 0.5, 0.5]);
    }
}
