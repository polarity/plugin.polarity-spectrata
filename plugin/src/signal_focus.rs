//! Allocation-free spectral prominence detector and post-smoothing gain mask.
use realfft::num_complex::Complex32;

/// Same time constants and startup scaling as the compressor envelope followers.
#[derive(Clone, Copy)]
pub(crate) struct FocusTiming {
    hop_seconds: f32,
    attack_old: f32,
    release_old: f32,
}

impl FocusTiming {
    pub fn new(hop_seconds: f32, attack_ms: f32, release_ms: f32) -> Self {
        let coefficient = |ms: f32| {
            if ms <= 0.0 {
                0.0
            } else {
                (-hop_seconds / (ms * 0.001)).exp()
            }
        };
        Self {
            hop_seconds,
            attack_old: coefficient(attack_ms),
            release_old: coefficient(release_ms),
        }
    }

    pub(crate) fn follow(self, previous: f32, target: f32) -> f32 {
        let old = if target < previous {
            self.release_old
        } else {
            self.attack_old
        };
        // The convex form reaches exact zero with zero release and avoids cancellation
        // when a quiet component follows a loud one.
        old * previous + (1.0 - old) * target
    }
}

pub(crate) struct SignalFocus {
    magnitudes: Vec<f32>,
    prefix: Vec<f64>,
    target: Vec<f32>,
    continuity: Vec<f32>,
    peaks: Vec<bool>,
    previous_peaks: Vec<Vec<f32>>,
    tonal: Vec<Vec<f32>>,
    noise: Vec<Vec<f32>>,
    tonal_magnitudes: Vec<Vec<f32>>,
    noise_magnitudes: Vec<Vec<f32>>,
    total_magnitudes: Vec<Vec<f32>>,
    initialized: Vec<bool>,
    amounts: Vec<f32>,
    sidechain_source: Option<bool>,
}

impl SignalFocus {
    pub fn new(channels: usize, bins: usize) -> Self {
        Self {
            magnitudes: vec![0.0; bins],
            prefix: vec![0.0; bins + 1],
            target: vec![0.0; bins],
            continuity: vec![0.0; bins],
            peaks: vec![false; bins],
            previous_peaks: vec![vec![0.0; bins]; channels],
            tonal: vec![vec![0.0; bins]; channels],
            noise: vec![vec![1.0; bins]; channels],
            tonal_magnitudes: vec![vec![0.0; bins]; channels],
            noise_magnitudes: vec![vec![0.0; bins]; channels],
            total_magnitudes: vec![vec![0.0; bins]; channels],
            initialized: vec![false; channels],
            amounts: vec![0.0; channels],
            sidechain_source: None,
        }
    }

    /// Called only during initialization, never from an audio callback.
    pub fn reserve(&mut self, channels: usize, bins: usize) {
        self.magnitudes
            .reserve(bins.saturating_sub(self.magnitudes.len()));
        self.prefix
            .reserve((bins + 1).saturating_sub(self.prefix.len()));
        self.target.reserve(bins.saturating_sub(self.target.len()));
        self.continuity
            .reserve(bins.saturating_sub(self.continuity.len()));
        self.peaks.reserve(bins.saturating_sub(self.peaks.len()));
        for buffers in [
            &mut self.previous_peaks,
            &mut self.tonal,
            &mut self.noise,
            &mut self.tonal_magnitudes,
            &mut self.noise_magnitudes,
            &mut self.total_magnitudes,
        ] {
            buffers.resize_with(channels, Vec::new);
            for buffer in buffers {
                buffer.reserve(bins.saturating_sub(buffer.len()));
            }
        }
        self.initialized.resize(channels, false);
        self.amounts.resize(channels, 0.0);
    }

    /// Existing capacity covers every supported FFT size.
    pub fn resize(&mut self, bins: usize) {
        self.magnitudes.resize(bins, 0.0);
        self.prefix.resize(bins + 1, 0.0);
        self.target.resize(bins, 0.0);
        self.continuity.resize(bins, 0.0);
        self.peaks.resize(bins, false);
        for buffers in [
            &mut self.previous_peaks,
            &mut self.tonal,
            &mut self.noise,
            &mut self.tonal_magnitudes,
            &mut self.noise_magnitudes,
            &mut self.total_magnitudes,
        ] {
            for buffer in buffers {
                buffer.resize(bins, 0.0);
            }
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        self.initialized.fill(false);
        self.amounts.fill(0.0);
        self.sidechain_source = None;
        for buffers in [
            &mut self.previous_peaks,
            &mut self.tonal,
            &mut self.tonal_magnitudes,
            &mut self.noise_magnitudes,
            &mut self.total_magnitudes,
        ] {
            for buffer in buffers {
                buffer.fill(0.0);
            }
        }
        for mask in &mut self.noise {
            mask.fill(1.0);
        }
    }

    pub fn update(
        &mut self,
        input: &[Complex32],
        sidechain: Option<&[Vec<f32>]>,
        channel: usize,
        link: f32,
        focus: f32,
        timing: FocusTiming,
    ) {
        let sc_source = sidechain.is_some();
        if self.sidechain_source != Some(sc_source) {
            self.reset();
            self.sidechain_source = Some(sc_source);
        }
        // Smooth automation independently of compressor attack/release. Snap the tail so
        // returning to All eventually takes the exact legacy path again.
        let old = (-timing.hop_seconds / 0.015).exp();
        let amount = &mut self.amounts[channel];
        *amount = focus + old * (*amount - focus);
        if (*amount - focus).abs() < 1.0e-5 {
            *amount = focus;
        }
        if *amount == 0.0 && focus == 0.0 {
            self.initialized[channel] = false;
            return;
        }

        if let Some(spectra) = sidechain {
            let other = link / spectra.len() as f32;
            for (i, magnitude) in self.magnitudes.iter_mut().enumerate() {
                *magnitude = spectra
                    .iter()
                    .enumerate()
                    .map(|(c, bins)| {
                        bins[i]
                            * (if c == channel {
                                1.0 - other * (spectra.len() as f32 - 1.0)
                            } else {
                                other
                            })
                    })
                    .sum();
            }
        } else {
            for (magnitude, bin) in self.magnitudes.iter_mut().zip(input) {
                *magnitude = bin.norm();
            }
        }
        self.detect(channel);
        for i in 0..self.magnitudes.len() {
            let tonal_target = self.magnitudes[i] * self.target[i];
            let noise_target = self.magnitudes[i] * (1.0 - self.target[i]);
            let tonal = &mut self.tonal_magnitudes[channel][i];
            let noise = &mut self.noise_magnitudes[channel][i];
            let total = &mut self.total_magnitudes[channel][i];
            if self.initialized[channel] {
                // Carry only an already established classification with a moving
                // peak. Transfer no audio/gain between bins and never promote a
                // newly appearing stationary tone past its configured attack.
                let inherited = self.continuity[i];
                if inherited > 0.0 {
                    *tonal = tonal.max(*total * inherited);
                    *noise = noise.min(*total * (1.0 - inherited));
                }
                *tonal = timing.follow(*tonal, tonal_target);
                *noise = timing.follow(*noise, noise_target);
                *total = timing.follow(*total, self.magnitudes[i]);
            } else {
                *tonal = tonal_target;
                *noise = noise_target;
                *total = self.magnitudes[i];
            }
            if *total > f32::MIN_POSITIVE {
                // Normalize against the full detector, not the sum of the two
                // component followers: independently timed components can overlap
                // during release. Sum normalization would cancel attack when the
                // opposite component has already fallen to zero.
                self.tonal[channel][i] = (*tonal / *total).clamp(0.0, 1.0);
                self.noise[channel][i] = (*noise / *total).clamp(0.0, 1.0);
            }
            // With no new energy, retain the last classification. A disappearing
            // tone must not turn into Noise and cut off the compressor's release.
            self.previous_peaks[channel][i] = if self.peaks[i] {
                self.tonal[channel][i]
            } else {
                0.0
            };
        }
        self.initialized[channel] = true;
    }

    fn detect(&mut self, channel: usize) {
        let n = self.magnitudes.len();
        self.target.fill(0.0);
        self.continuity.fill(0.0);
        self.peaks.fill(false);
        self.prefix[0] = 0.0;
        for (i, magnitude) in self.magnitudes.iter().enumerate() {
            // f64 avoids loss of the quiet background next to a strong tone.
            self.prefix[i + 1] = self.prefix[i] + *magnitude as f64;
        }
        for peak in 1..n {
            let magnitude = self.magnitudes[peak];
            if magnitude < 1.0e-15
                || magnitude <= self.magnitudes[peak - 1]
                || (peak + 1 < n && magnitude < self.magnitudes[peak + 1])
            {
                continue;
            }
            // Follow a descending spectral lobe, including broad pitch sweeps/FM.
            // The bounded search cannot grow to cover the broadband noise floor.
            let mut lobe_left = peak;
            let mut lobe_right = peak + 1;
            let floor = magnitude * 0.1;
            while lobe_left > 1 && peak - lobe_left < 32 {
                let next = self.magnitudes[lobe_left - 1];
                if next < floor || next > self.magnitudes[lobe_left] * 1.1 {
                    break;
                }
                lobe_left -= 1;
            }
            while lobe_right < n && lobe_right - peak <= 32 {
                let next = self.magnitudes[lobe_right];
                if next < floor || next > self.magnitudes[lobe_right - 1] * 1.1 {
                    break;
                }
                lobe_right += 1;
            }
            let width = (peak - lobe_left).max(lobe_right - peak - 1).max(2);
            let radius = (peak / 8).max(8).max(width * 2 + 2);
            let left = peak.saturating_sub(radius).max(1);
            let right = (peak + radius + 1).min(n);
            let inner_left = peak.saturating_sub(width).max(left);
            let inner_right = (peak + width + 1).min(right);
            let count = (inner_left - left) + (right - inner_right);
            if count == 0 {
                continue;
            }
            let sum = (self.prefix[inner_left] - self.prefix[left])
                + (self.prefix[right] - self.prefix[inner_right]);
            let background = (sum / count as f64).max(1.0e-15) as f32;
            let prominence_db = 20.0 * (magnitude / background).log10();
            let t = ((prominence_db - 6.0) / 12.0).clamp(0.0, 1.0);
            let confidence = t * t * (3.0 - 2.0 * t);
            let mut inherited = 0.0;
            if confidence > 0.9 {
                self.peaks[peak] = true;
                // The same peak staying in place is already represented by its
                // component followers. Follow a nearby peak only after it moves.
                if self.previous_peaks[channel][peak] == 0.0 {
                    for distance in 1..=8 {
                        let left = peak.saturating_sub(distance);
                        let right = (peak + distance).min(n - 1);
                        inherited = self.previous_peaks[channel][left]
                            .max(self.previous_peaks[channel][right]);
                        if inherited > 0.0 {
                            break;
                        }
                    }
                }
            }
            for i in inner_left..inner_right {
                // Only include bins belonging to this peak, not quiet neighbours.
                let membership = (self.magnitudes[i] / (magnitude * 0.1)).min(1.0);
                self.target[i] = self.target[i].max(confidence * membership);
                self.continuity[i] = self.continuity[i].max(inherited * confidence * membership);
            }
        }
    }

    pub fn apply(&self, gains_db: &mut [f32], channel: usize) {
        let amount = self.amounts[channel];
        if amount == 0.0 {
            return;
        }
        let mask = if amount > 0.0 {
            &self.tonal[channel]
        } else {
            &self.noise[channel]
        };
        for (gain, selected) in gains_db.iter_mut().zip(mask) {
            *gain *= 1.0 - amount.abs() * (1.0 - selected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use realfft::RealFftPlanner;

    fn spectrum(tones: &[f32], noise: f32, pink: bool, size: usize) -> Vec<Complex32> {
        let mut seed = 0x12345678u32;
        let mut samples: Vec<f32> = (0..size)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let random = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
                let phase = std::f32::consts::TAU * i as f32 / size as f32;
                let sample =
                    tones.iter().map(|bin| (phase * bin).sin()).sum::<f32>() + random * noise;
                sample * (0.5 - 0.5 * phase.cos()) / size as f32
            })
            .collect();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let mut output = fft.make_output_vec();
        fft.process(&mut samples, &mut output).unwrap();
        if pink {
            for (i, bin) in output.iter_mut().enumerate().skip(1) {
                *bin /= (i as f32).sqrt();
            }
        }
        output
    }

    fn settled(detector: &mut SignalFocus, input: &[Complex32], focus: f32) {
        for _ in 0..100 {
            detector.update(input, None, 0, 0.0, focus, FocusTiming::new(0.01, 0.0, 0.0));
        }
    }

    fn moving_tone(center_bin: f32, sweep_bins: f32, size: usize) -> Vec<Complex32> {
        let mut samples: Vec<f32> = (0..size)
            .map(|i| {
                let x = i as f32 / size as f32 - 0.5;
                let phase = std::f32::consts::TAU * (center_bin * x + 0.5 * sweep_bins * x * x);
                phase.sin() * (0.5 + 0.5 * (std::f32::consts::TAU * x).cos()) / size as f32
            })
            .collect();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let mut output = fft.make_output_vec();
        fft.process(&mut samples, &mut output).unwrap();
        output
    }

    fn tonal_energy_fraction(detector: &SignalFocus, input: &[Complex32]) -> f32 {
        let energy: f32 = input.iter().map(|bin| bin.norm_sqr()).sum();
        input
            .iter()
            .zip(&detector.tonal[0])
            .map(|(bin, mask)| bin.norm_sqr() * mask)
            .sum::<f32>()
            / energy
    }

    fn flat_or_tonal(tonal: bool) -> Vec<Complex32> {
        let mut input = vec![Complex32::new(if tonal { 0.001 } else { 1.0 }, 0.0); 129];
        input[48] = Complex32::new(1.0, 0.0);
        input
    }

    #[test]
    fn focused_attack_and_release_follow_host_times_for_both_endpoints() {
        for focus in [-1.0, 1.0] {
            let selected = flat_or_tonal(focus > 0.0);
            let other = flat_or_tonal(focus < 0.0);
            let response = |attack_ms, release_ms, entering| {
                let mut detector = SignalFocus::new(1, selected.len());
                settled(
                    &mut detector,
                    if entering { &other } else { &selected },
                    focus,
                );
                for _ in 0..5 {
                    detector.update(
                        if entering { &selected } else { &other },
                        None,
                        0,
                        0.0,
                        focus,
                        FocusTiming::new(0.01, attack_ms, release_ms),
                    );
                }
                let mut gain = vec![-12.0; selected.len()];
                detector.apply(&mut gain, 0);
                gain[48].abs() / 12.0
            };
            let fast_attack = response(0.0, 0.0, true);
            let slow_attack = response(500.0, 0.0, true);
            assert!(
                fast_attack > 0.99 && slow_attack < 0.15,
                "focus={focus}, attack: fast={fast_attack}, slow={slow_attack}"
            );
            let fast_release = response(0.0, 0.0, false);
            let slow_release = response(0.0, 500.0, false);
            assert!(
                fast_release < 0.01 && slow_release > 0.85,
                "focus={focus}, release: fast={fast_release}, slow={slow_release}"
            );
        }
    }

    #[test]
    fn silence_preserves_classification_through_a_long_release() {
        for focus in [-1.0, 1.0] {
            let input = flat_or_tonal(focus > 0.0);
            let silence = vec![Complex32::new(0.0, 0.0); input.len()];
            let mut detector = SignalFocus::new(1, input.len());
            settled(&mut detector, &input, focus);
            for _ in 0..100 {
                detector.update(
                    &silence,
                    None,
                    0,
                    0.0,
                    focus,
                    FocusTiming::new(0.01, 150.0, 1000.0),
                );
            }
            let mut gains = vec![-12.0; input.len()];
            detector.apply(&mut gains, 0);
            assert!(
                (gains[48] + 12.0).abs() < 1.0e-4,
                "focus={focus}: release mask cut gain to {}",
                gains[48]
            );
        }
    }

    #[test]
    fn moving_pitch_does_not_wait_for_a_fixed_bin_mask() {
        let mut detector = SignalFocus::new(1, 1025);
        let first = moving_tone(60.3, 12.0, 2048);
        settled(&mut detector, &first, 1.0);
        for frame in 1..80 {
            let input = moving_tone(60.3 + frame as f32 * 0.7, 12.0, 2048);
            detector.update(
                &input,
                None,
                0,
                0.0,
                1.0,
                FocusTiming::new(0.002667, 150.0, 300.0),
            );
            let fraction = tonal_energy_fraction(&detector, &input);
            assert!(
                fraction > 0.9,
                "frame={frame}: moving tonal energy={fraction}"
            );
        }
    }

    #[test]
    fn focus_time_constants_are_independent_of_hop_and_sample_rate() {
        let initial = flat_or_tonal(false);
        let target = flat_or_tonal(true);
        let mut reference: Option<f32> = None;
        for (sample_rate, hop_frames) in [(48000.0, 48), (48000.0, 480), (96000.0, 240)] {
            let hop = hop_frames as f32 / sample_rate;
            let mut detector = SignalFocus::new(1, initial.len());
            settled(&mut detector, &initial, 1.0);
            for _ in 0..(0.1 / hop).round() as usize {
                detector.update(
                    &target,
                    None,
                    0,
                    0.0,
                    1.0,
                    FocusTiming::new(hop, 150.0, 300.0),
                );
            }
            if let Some(expected) = reference {
                assert!((detector.tonal[0][48] - expected).abs() < 1.0e-5);
            } else {
                reference = Some(detector.tonal[0][48]);
            }
        }
    }

    #[test]
    fn pitch_sweeps_remain_tonal_including_broad_fft_lobes() {
        for size in [2048, 8192] {
            for sweep in [0.0, 4.0, 12.0, 24.0, -12.0, -24.0] {
                let input = moving_tone(80.3, sweep, size);
                let mut detector = SignalFocus::new(1, input.len());
                settled(&mut detector, &input, 1.0);
                let fraction = tonal_energy_fraction(&detector, &input);
                assert!(
                    fraction > 0.9,
                    "size={size}, sweep={sweep}: tonal energy={fraction}"
                );
            }
        }
    }

    #[test]
    fn vibrato_stays_tonal_across_fft_frames() {
        let size = 4096;
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let mut detector = SignalFocus::new(1, size / 2 + 1);
        let mut samples = fft.make_input_vec();
        let mut output = fft.make_output_vec();
        let mut scratch = fft.make_scratch_vec();
        // 440 Hz with +/- one semitone-ish sinusoidal pitch movement at 6 Hz.
        let sample_rate = 48000.0;
        let hop = size / 16;
        for frame in 0..100 {
            for (i, sample) in samples.iter_mut().enumerate() {
                let t = (frame * hop + i) as f32 / sample_rate;
                let phase = std::f32::consts::TAU * 440.0 * t
                    - (26.0 / 6.0) * (std::f32::consts::TAU * 6.0 * t).cos();
                let window = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos();
                *sample = phase.sin() * window / size as f32;
            }
            fft.process_with_scratch(&mut samples, &mut output, &mut scratch)
                .unwrap();
            detector.update(
                &output,
                None,
                0,
                0.0,
                1.0,
                FocusTiming::new(hop as f32 / sample_rate, 150.0, 300.0),
            );
            let fraction = tonal_energy_fraction(&detector, &output);
            assert!(
                fraction > 0.9,
                "frame={frame}: vibrato tonal energy={fraction}"
            );
        }
    }

    #[test]
    fn detects_on_and_off_bin_tones_and_inharmonic_resonances() {
        for tones in [&[48.0][..], &[48.37][..], &[48.37, 103.1, 177.4][..]] {
            let input = spectrum(tones, 0.0, false, 1024);
            let mut detector = SignalFocus::new(1, input.len());
            settled(&mut detector, &input, 1.0);
            for tone in tones {
                let peak = tone.round() as usize;
                assert!(detector.tonal[0][peak] > 0.95);
                assert!(detector.tonal[0][peak - 1] > 0.8);
                assert!(detector.tonal[0][peak + 1] > 0.8);
            }
        }
    }

    #[test]
    fn white_and_pink_noise_remain_predominantly_noise() {
        for pink in [false, true] {
            let input = spectrum(&[], 1.0, pink, 4096);
            let mut detector = SignalFocus::new(1, input.len());
            settled(&mut detector, &input, 1.0);
            let mean = detector.tonal[0][8..].iter().sum::<f32>() / (input.len() - 8) as f32;
            assert!(mean < 0.15, "noise tonal fraction: {mean}");
        }
    }

    #[test]
    fn changing_noise_does_not_accumulate_tonal_tracks() {
        let mut input = spectrum(&[], 1.0, false, 2048);
        let mut detector = SignalFocus::new(1, input.len());
        let mut mean_fraction = 0.0;
        for _ in 0..200 {
            // Fresh relative positions of random peaks; a persistent tonal track
            // must not grow merely because unrelated peaks appear nearby.
            input[1..].rotate_left(37);
            detector.update(
                &input,
                None,
                0,
                0.0,
                1.0,
                FocusTiming::new(0.002667, 150.0, 300.0),
            );
            mean_fraction += tonal_energy_fraction(&detector, &input);
        }
        mean_fraction /= 200.0;
        assert!(
            mean_fraction < 0.15,
            "changing-noise tonal energy={mean_fraction}"
        );
    }

    #[test]
    fn mixed_signal_focus_preserves_selected_gain_for_both_polarities() {
        let input = spectrum(&[80.3], 0.6, false, 2048);
        let mut detector = SignalFocus::new(1, input.len());
        for focus in [-1.0, -0.5, 0.5, 1.0] {
            settled(&mut detector, &input, focus);
            for gain in [-12.0, 12.0] {
                let mut gains = vec![gain; input.len()];
                detector.apply(&mut gains, 0);
                let background = gains[300..500].iter().map(|v| v.abs()).sum::<f32>() / 200.0;
                if focus > 0.0 {
                    assert!(gains[80].abs() > background + 2.0);
                } else {
                    assert!(gains[80].abs() + 2.0 < background);
                }
                assert!(gains
                    .iter()
                    .all(|v| v.abs() <= gain.abs() && v.signum() == gain.signum()));
            }
        }
    }

    #[test]
    fn all_is_bit_exact_and_automation_returns_to_all() {
        let input = spectrum(&[80.3], 0.6, false, 2048);
        let mut detector = SignalFocus::new(1, input.len());
        let original: Vec<f32> = (0..input.len()).map(|i| i as f32 * 0.03 - 10.0).collect();
        let mut gains = original.clone();
        detector.update(&input, None, 0, 0.0, 0.0, FocusTiming::new(0.01, 0.0, 0.0));
        detector.apply(&mut gains, 0);
        assert_eq!(gains, original);
        settled(&mut detector, &input, -1.0);
        detector.update(&input, None, 0, 0.0, 1.0, FocusTiming::new(0.001, 0.0, 0.0));
        assert!(
            detector.amounts[0] < 0.0,
            "automation must not jump to the new endpoint"
        );
        settled(&mut detector, &input, 0.0);
        detector.apply(&mut gains, 0);
        assert_eq!(gains, original);
    }

    #[test]
    fn sidechain_source_and_link_select_correct_spectrum() {
        let input = spectrum(&[80.3], 0.0, false, 1024);
        let noise = spectrum(&[], 1.0, false, 1024);
        let sc = vec![
            noise.iter().map(|v| v.norm()).collect(),
            input.iter().map(|v| v.norm()).collect(),
        ];
        let mut detector = SignalFocus::new(2, input.len());
        for _ in 0..100 {
            for c in 0..2 {
                detector.update(
                    &input,
                    Some(&sc),
                    c,
                    0.0,
                    1.0,
                    FocusTiming::new(0.01, 0.0, 0.0),
                );
            }
        }
        assert!(detector.tonal[0][80] < 0.2);
        assert!(detector.tonal[1][80] > 0.95);
        for _ in 0..100 {
            for c in 0..2 {
                detector.update(
                    &noise,
                    Some(&sc),
                    c,
                    1.0,
                    1.0,
                    FocusTiming::new(0.01, 0.0, 0.0),
                );
            }
        }
        assert!(detector.tonal[0]
            .iter()
            .zip(&detector.tonal[1])
            .all(|(a, b)| (a - b).abs() < 1.0e-6));
        // Changing back to main input must discard the old source immediately.
        detector.update(&noise, None, 0, 0.0, 1.0, FocusTiming::new(0.01, 0.0, 0.0));
        assert!(detector.tonal[0][80] < 0.2);
    }

    #[test]
    fn silence_tiny_levels_resets_and_resize_remain_finite() {
        let mut detector = SignalFocus::new(2, 16385);
        let capacities = (
            detector.magnitudes.capacity(),
            detector.prefix.capacity(),
            detector.tonal[0].capacity(),
        );
        for size in [64, 2048, 32768, 512] {
            detector.resize(size / 2 + 1);
            for scale in [0.0, 1.0e-30, 1.0e-12] {
                let mut input = spectrum(&[12.3], 0.1, false, size);
                for bin in &mut input {
                    *bin *= scale;
                }
                for c in 0..2 {
                    detector.update(
                        &input,
                        None,
                        c,
                        0.0,
                        1.0,
                        FocusTiming::new(size as f32 / 16.0 / 96000.0, 150.0, 300.0),
                    );
                    assert!(detector.tonal[c]
                        .iter()
                        .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
                }
            }
            detector.reset();
            assert!(detector.tonal.iter().flatten().all(|v| *v == 0.0));
            assert_eq!(
                capacities,
                (
                    detector.magnitudes.capacity(),
                    detector.prefix.capacity(),
                    detector.tonal[0].capacity()
                )
            );
        }
    }

    #[test]
    #[cfg(debug_assertions)]
    fn processing_and_reserved_resize_do_not_allocate() {
        let mut detector = SignalFocus::new(2, 16385);
        let input = spectrum(&[80.3], 0.5, false, 32768);
        let sc = vec![input.iter().map(|bin| bin.norm()).collect::<Vec<_>>(); 2];
        let mut gains = vec![-12.0; input.len()];
        assert_no_alloc::assert_no_alloc(|| {
            for focus in [0.0, -1.0, 1.0, 0.0] {
                for c in 0..2 {
                    detector.update(
                        &input,
                        None,
                        c,
                        0.8,
                        focus,
                        FocusTiming::new(0.01, 0.0, 0.0),
                    );
                    detector.update(
                        &input,
                        Some(&sc),
                        c,
                        0.8,
                        focus,
                        FocusTiming::new(0.01, 0.0, 0.0),
                    );
                    detector.apply(&mut gains, c);
                }
            }
            detector.reset();
            detector.resize(33);
            detector.resize(16385);
        });
    }

    #[test]
    #[ignore = "manual release-mode timing measurement"]
    fn measure_detector_cost() {
        for size in [2048, 32768] {
            let input = spectrum(&[80.3, 160.7], 1.0, false, size);
            let mut detector = SignalFocus::new(2, input.len());
            for focus in [0.0, 1.0] {
                let start = std::time::Instant::now();
                let frames = 1000;
                for _ in 0..frames {
                    for c in 0..2 {
                        detector.update(
                            std::hint::black_box(&input),
                            None,
                            c,
                            0.8,
                            focus,
                            FocusTiming::new(size as f32 / 16.0 / 48000.0, 150.0, 300.0),
                        );
                    }
                }
                let cost = start.elapsed().as_secs_f64() / frames as f64;
                let hop_seconds = size as f64 / 16.0 / 48000.0;
                eprintln!("size={size}, focus={focus}: {:.2} us/stereo hop, {:.2}% of one core at 48k/16x", cost * 1.0e6, cost / hop_seconds * 100.0);
            }
        }
    }
}
