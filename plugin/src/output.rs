//! Audio-owned output analysis. The editor only reads atomic snapshots.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU32};

#[derive(Default)]
pub(crate) struct Readings {
    pub peaks: [AtomicU32; 2],
    pub clipped: AtomicU32,
    pub short: AtomicF32,
    pub max: AtomicF32,
    pub ceiling: AtomicF32,
    pub reset: AtomicBool,
    pub capture: AtomicBool,
    pub seconds: AtomicU32,
    pub up: AtomicF32,
    pub down: AtomicF32,
    pub clear_capture: AtomicBool,
    pub relearn: AtomicBool,
    pub compensation: AtomicF32,
    pub learning: AtomicBool,
}

#[derive(Default, Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}
impl Biquad {
    // BS.1770 K weighting, bilinear transform at the actual sample rate.
    fn stage(rate: f64, shelf: bool) -> Self {
        let (hz, q) = if shelf {
            (1681.974450955533, 0.7071752369554196)
        } else {
            (38.13547087602444, 0.5003270373238773)
        };
        let k = (std::f64::consts::PI * hz / rate).tan();
        let k2 = k * k;
        let den = 1. + k / q + k2;
        let a = [2. * (k2 - 1.) / den, (1. - k / q + k2) / den];
        let b = if shelf {
            let h = 10f64.powf(3.999843853973347 / 20.);
            let m = h.powf(0.4996667741545416);
            [
                (h + m * k / q + k2) / den,
                2. * (k2 - h) / den,
                (h - m * k / q + k2) / den,
            ]
        } else {
            [1., -2., 1.]
        };
        Self { b, a, z: [0.; 2] }
    }
    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z = [
            self.b[1] * x - self.a[0] * y + self.z[1],
            self.b[2] * x - self.a[1] * y,
        ];
        y
    }
}

/// MAX-S and headroom must refer to the same output path.
#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) struct OutputMode {
    pub gain: f32,
    pub fully_wet: bool,
    pub clip: bool,
    pub bypass: bool,
    pub delta: bool,
}

#[derive(Default)]
pub(crate) struct Output {
    filters: [[Biquad; 2]; 2],
    history: [f64; 30],
    cursor: usize,
    filled: usize,
    sum: f64,
    count: usize,
    interval: usize,
    peak: f32,
    max_energy: f64,
    last: Option<OutputMode>,
}
impl Output {
    pub fn reset(&mut self, rate: f32, r: &Readings) {
        let sr = rate.max(8000.) as f64;
        *self = Self {
            filters: [[Biquad::stage(sr, true), Biquad::stage(sr, false)]; 2],
            interval: (sr / 10.).round() as usize,
            ..Self::default()
        };
        r.max.store(0., Ordering::Relaxed);
        r.short.store(0., Ordering::Relaxed);
        r.ceiling.store(0., Ordering::Relaxed);
        r.clipped.store(0, Ordering::Relaxed);
        for p in &r.peaks {
            p.store(0, Ordering::Relaxed);
        }
    }
    fn push(&mut self, energy: f64, r: &Readings) {
        self.sum += energy;
        self.count += 1;
        if self.count < self.interval {
            return;
        }
        self.history[self.cursor] = self.sum / self.count as f64;
        self.cursor = (self.cursor + 1) % 30;
        self.filled = (self.filled + 1).min(30);
        self.sum = 0.;
        self.count = 0;
        if self.filled == 30 {
            let energy = self.history.iter().sum::<f64>() / 30.;
            self.max_energy = self.max_energy.max(energy);
            r.short.store(energy as f32, Ordering::Relaxed);
            r.max.store(self.max_energy as f32, Ordering::Relaxed);
        }
    }
    pub fn process(
        &mut self,
        buf: &mut Buffer,
        params: &SpectralCompressorParams,
        rate: f32,
        mode: OutputMode,
    ) {
        let r = &params.readings;
        let clip = mode.clip;
        let meter = params.editor_state.is_open();
        if !meter && !clip {
            self.last = None;
            return;
        }
        if meter && (r.reset.swap(false, Ordering::Relaxed) || self.last != Some(mode)) {
            self.reset(rate, r);
        }
        self.last = meter.then_some(mode);
        let mut peaks = [0f32; 2];
        let mut clipped = 0f32;
        let len = buf.samples();
        let channels = buf.as_slice();
        for i in 0..len {
            let mut energy = 0.;
            for (ch, channel) in channels.iter_mut().enumerate() {
                let x = &mut channel[i];
                if clip && x.abs() > 1. {
                    clipped = clipped.max(x.abs());
                    *x = x.clamp(-1., 1.);
                }
                if meter && x.is_finite() {
                    peaks[ch] = peaks[ch].max(x.abs());
                    let f = &mut self.filters[ch];
                    let y = f[0].run(*x as f64);
                    let z = f[1].run(y);
                    energy += z * z;
                }
            }
            if meter {
                self.push(energy, r);
            }
        }
        if meter {
            for (p, value) in r.peaks.iter().zip(peaks) {
                p.fetch_max(value.to_bits(), Ordering::Relaxed);
                self.peak = self.peak.max(value);
            }
            self.peak = self.peak.max(clipped);
            r.ceiling.store(self.peak, Ordering::Relaxed);
            r.clipped.fetch_max(clipped.to_bits(), Ordering::Relaxed);
        }
    }
}
pub fn lufs(energy: f32) -> f32 {
    -0.691 + 10. * energy.log10()
}

pub(crate) struct AutoGain {
    meter: MatchMeter,
    signature: u64,
    target: f32,
    current: f32,
    settling: usize,
}
impl Default for AutoGain {
    fn default() -> Self {
        Self {
            meter: MatchMeter::new(),
            signature: 0,
            target: 1.,
            current: 1.,
            settling: 0,
        }
    }
}
impl AutoGain {
    pub fn begin(&mut self, p: &SpectralCompressorParams, b: &Buffer, rate: f32) {
        let r = &p.readings;
        if !p.global.automatic.value() {
            if self.signature != 0 {
                *self = Self {
                    current: self.current,
                    ..Self::default()
                };
                r.learning.store(false, Ordering::Relaxed);
                r.compensation.store(0., Ordering::Relaxed);
                r.reset.store(true, Ordering::Relaxed);
            }
            return;
        }
        let t = &p.threshold;
        let mut hash = 1u64;
        let mut add = |value: f32| {
            hash = hash.wrapping_mul(1099511628211) ^ value.to_bits() as u64;
        };
        for x in [
            t.threshold_db.value(),
            t.center_frequency.value(),
            t.curve_slope.value(),
            t.curve_curve.value(),
            t.signal_focus.value(),
            t.transient_focus.value(),
            t.gain_smoothing.value(),
            t.sc_channel_link.value(),
            t.mode.modulated_normalized_value(),
            p.global.compressor_attack_ms.value(),
            p.global.compressor_release_ms.value(),
            p.global.compressor_freeze.modulated_normalized_value(),
            p.global.window_size_order.value() as f32,
            p.global.overlap_times_order.value() as f32,
            p.compressors.upwards_gate_threshold_db.value(),
            p.compressors.upwards_gate_knee_width_db.value(),
        ] {
            add(x);
        }
        for bank in [&p.compressors.upwards, &p.compressors.downwards] {
            for x in [
                bank.ratio.value(),
                bank.threshold_offset_db.value(),
                bank.knee_width_db.value(),
                bank.high_freq_ratio_rolloff.value(),
            ] {
                add(x);
            }
        }
        for band in &t.eq_points {
            if band.enabled.value() && !band.muted.value() {
                for x in [
                    band.frequency.value(),
                    band.gain_db.value(),
                    band.q.value(),
                    band.shape.modulated_normalized_value(),
                    band.slope.value() as f32,
                ] {
                    add(x);
                }
            }
        }
        for point in &t.curve_points {
            if point.enabled.value() {
                add(point.frequency.value());
                add(point.offset_db.value());
            }
        }
        let signature = hash.max(1);
        if signature != self.signature || r.relearn.swap(false, Ordering::Relaxed) {
            self.signature = signature;
            self.settling = (rate * 0.35) as usize;
            self.meter.start(rate);
            r.learning.store(true, Ordering::Relaxed);
        }
        if self.settling == 0 && self.meter.is_active() {
            self.meter
                .measure_input(b, self.meter.frames_for_block(b.samples()));
        }
    }
    pub fn finish(&mut self, p: &SpectralCompressorParams, b: &mut Buffer, rate: f32, manual: f32) {
        if self.settling > 0 {
            self.settling = self.settling.saturating_sub(b.samples());
        } else if self.meter.is_active() {
            let frames = self.meter.frames_for_block(b.samples());
            match self.meter.measure_output_and_finish(b, frames) {
                Some(Some(g)) if g.is_finite() => {
                    self.target = g.clamp(0.25, 4.);
                    p.readings
                        .compensation
                        .store(util::gain_to_db(self.target), Ordering::Relaxed);
                    p.readings.learning.store(false, Ordering::Relaxed);
                    p.readings.reset.store(true, Ordering::Relaxed);
                }
                Some(_) => self.meter.start(rate),
                _ => {}
            }
        }
        if self.current != self.target {
            // Interpolate within each host block, including when AUTO is switched off.
            let frames = b.samples();
            if frames == 0 {
                return;
            }
            let alpha = 1. - (-(frames as f32) / (rate * 0.1)).exp();
            let start = self.current;
            self.current += (self.target - self.current) * alpha;
            if (self.current - self.target).abs() < 0.0001 {
                self.current = self.target;
            }
            let step = (self.current - start) / frames as f32;
            for channel in b.as_slice() {
                for (i, sample) in channel.iter_mut().enumerate() {
                    *sample *= manual * (start + step * (i + 1) as f32);
                }
            }
        } else {
            apply_output_gain(b, manual * self.current);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_term_window_and_reset() {
        for rate in [44100, 48000, 96000] {
            let r = Readings::default();
            let mut m = Output::default();
            m.reset(rate as f32, &r);
            for i in 0..3 * rate {
                let x = (std::f64::consts::TAU * 1000. * i as f64 / rate as f64).sin();
                let a = m.filters[0][0].run(x);
                let b = m.filters[0][1].run(a);
                m.push(b * b, &r);
                if i == rate * 3 - 2 {
                    assert_eq!(r.short.load(Ordering::Relaxed), 0.);
                }
            }
            assert!((lufs(r.short.load(Ordering::Relaxed)) + 3.).abs() < 0.1);
            for _ in 0..3 * rate {
                m.push(0., &r);
            }
            assert_eq!(r.short.load(Ordering::Relaxed), 0.);
            assert!(r.max.load(Ordering::Relaxed) > 0.);
            m.reset(rate as f32, &r);
            assert_eq!(r.max.load(Ordering::Relaxed), 0.);
        }
    }
}

#[test]
fn clip_is_optional_and_independent_of_editor() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let p = SpectralCompressor::default().params;
            let mut output = Output::default();
            let mut left = [1.5, 0.2];
            let mut right = [-2., -0.8];
            let mut buffer = Buffer::default();
            unsafe {
                buffer.set_slices(2, |v| *v = vec![left.as_mut_slice(), right.as_mut_slice()]);
            }
            output.process(&mut buffer, &p, 48000., OutputMode::default());
            assert_eq!(buffer.as_slice()[0][0], 1.5);
            output.process(
                &mut buffer,
                &p,
                48000.,
                OutputMode {
                    clip: true,
                    ..OutputMode::default()
                },
            );
            assert_eq!(left, [1., 0.2]);
            assert_eq!(right, [-1., -0.8]);
        })
        .unwrap()
        .join()
        .unwrap();
}
