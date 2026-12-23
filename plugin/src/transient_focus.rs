//! Temporal spectral selection; no audio separation or additional FFT is needed.
use realfft::num_complex::Complex32;

use crate::signal_focus::FocusTiming;

#[derive(Clone, Copy, Default)]
struct BinState {
    fast: f32,
    slow: f32,
    transient: f32,
    sustain: f32,
    total: f32,
    transient_mask: f32,
    sustain_mask: f32,
}

pub(crate) struct TransientFocus {
    magnitudes: Vec<f32>,
    channels: Vec<Vec<BinState>>,
    amounts: Vec<f32>,
    sidechain_source: Option<bool>,
}

impl TransientFocus {
    pub fn new(channels: usize, bins: usize) -> Self {
        Self {
            magnitudes: vec![0.0; bins],
            channels: vec![vec![BinState::default(); bins]; channels],
            amounts: vec![0.0; channels],
            sidechain_source: None,
        }
    }

    /// Initialization only. Reserve all supported FFT sizes before processing.
    pub fn reserve(&mut self, channels: usize, bins: usize) {
        self.magnitudes
            .reserve(bins.saturating_sub(self.magnitudes.len()));
        self.channels.resize_with(channels, Vec::new);
        for channel in &mut self.channels {
            channel.reserve(bins.saturating_sub(channel.len()));
        }
        self.amounts.resize(channels, 0.0);
    }

    pub fn resize(&mut self, bins: usize) {
        self.magnitudes.resize(bins, 0.0);
        for channel in &mut self.channels {
            channel.resize(bins, BinState::default());
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.fill(BinState::default());
        }
        self.amounts.fill(0.0);
        self.sidechain_source = None;
    }

    pub fn update(
        &mut self,
        input: &[Complex32],
        sidechain: Option<&[Vec<f32>]>,
        channel: usize,
        link: f32,
        amount: f32,
        hop_seconds: f32,
        timing: FocusTiming,
    ) {
        let source = sidechain.is_some();
        if self.sidechain_source != Some(source) {
            self.reset();
            self.sidechain_source = Some(source);
        }
        let automation_old = (-hop_seconds / 0.015).exp();
        let smoothed = &mut self.amounts[channel];
        *smoothed = amount + automation_old * (*smoothed - amount);
        if (*smoothed - amount).abs() < 1.0e-5 {
            *smoothed = amount;
        }
        if let Some(spectra) = sidechain {
            let other = link / spectra.len() as f32;
            for (i, magnitude) in self.magnitudes.iter_mut().enumerate() {
                *magnitude = spectra
                    .iter()
                    .enumerate()
                    .map(|(c, bins)| {
                        bins[i]
                            * if c == channel {
                                1.0 - other * (spectra.len() as f32 - 1.0)
                            } else {
                                other
                            }
                    })
                    .sum();
            }
        } else {
            for (magnitude, bin) in self.magnitudes.iter_mut().zip(input) {
                *magnitude = bin.norm();
            }
        }

        let fast_old = (-hop_seconds / 0.001).exp();
        let slow_old = (-hop_seconds / 0.040).exp();
        let n = self.magnitudes.len();
        // Keep history warm at All: enabling selection on a held note must not
        // manufacture an onset. Classification is independent of compressor timing.
        for (i, state) in self.channels[channel].iter_mut().enumerate() {
            let magnitude = self.magnitudes[i];
            // A small neighborhood reduces sensitivity to energy moving between bins.
            let local = if i == 0 || i + 1 == n {
                magnitude
            } else {
                0.25 * self.magnitudes[i - 1] + 0.5 * magnitude + 0.25 * self.magnitudes[i + 1]
            };
            state.fast = fast_old * state.fast + (1.0 - fast_old) * local;
            // Compare against the preceding baseline before updating it. Even
            // a hop longer than 40 ms must still recognize a fresh onset.
            let confidence = if state.fast > 1.0e-15 {
                (2.0 * (state.fast - state.slow) / state.fast).clamp(0.0, 1.0)
            } else {
                0.0
            };
            state.slow = slow_old * state.slow + (1.0 - slow_old) * local;
            state.transient = timing.follow(state.transient, magnitude * confidence);
            state.sustain = timing.follow(state.sustain, magnitude * (1.0 - confidence));
            state.total = timing.follow(state.total, magnitude);
            if state.total > f32::MIN_POSITIVE {
                // Separate component tails may overlap during release. Dividing
                // by their sum would cancel the selected component's attack.
                state.transient_mask = (state.transient / state.total).clamp(0.0, 1.0);
                state.sustain_mask = (state.sustain / state.total).clamp(0.0, 1.0);
            }
            // Preserve classification in silence until the compressor has released.
        }
    }

    pub fn apply(&self, gains_db: &mut [f32], channel: usize) {
        let amount = self.amounts[channel];
        if amount == 0.0 {
            return;
        }
        for (gain, state) in gains_db.iter_mut().zip(&self.channels[channel]) {
            let mask = if amount > 0.0 {
                state.transient_mask
            } else {
                state.sustain_mask
            };
            *gain *= 1.0 - amount.abs() * (1.0 - mask);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(detector: &mut TransientFocus, level: f32, amount: f32, attack: f32, release: f32) {
        detector.update(
            &[Complex32::new(level, 0.0); 5],
            None,
            0,
            0.0,
            amount,
            0.001,
            FocusTiming::new(0.001, attack, release),
        );
    }

    fn warm(detector: &mut TransientFocus, level: f32, amount: f32) {
        for _ in 0..400 {
            tick(detector, level, amount, 0.0, 0.0);
        }
    }

    #[test]
    fn onset_sustain_and_decay_are_distinguished_at_both_endpoints() {
        for amount in [-1.0, 1.0] {
            let mut detector = TransientFocus::new(1, 5);
            warm(&mut detector, 0.0, amount);
            tick(&mut detector, 1.0, amount, 0.0, 0.0);
            let mut gains = [-12.0; 5];
            detector.apply(&mut gains, 0);
            assert!((gains[2] - if amount > 0.0 { -12.0 } else { 0.0 }).abs() < 0.01);
            warm(&mut detector, 1.0, amount);
            gains.fill(12.0);
            detector.apply(&mut gains, 0);
            assert!((gains[2] - if amount > 0.0 { 0.0 } else { 12.0 }).abs() < 0.01);
            for i in 0..100 {
                tick(&mut detector, (-0.01 * i as f32).exp(), amount, 0.0, 0.0);
                assert!(detector.channels[0][2].transient_mask < 0.01);
            }
        }
    }

    #[test]
    fn selection_is_per_bin_and_combines_continuously_for_both_gain_signs() {
        let mut detector = TransientFocus::new(1, 9);
        let mut input = [Complex32::new(0.0, 0.0); 9];
        input[2].re = 1.0;
        for _ in 0..400 {
            detector.update(
                &input,
                None,
                0,
                0.0,
                0.5,
                0.001,
                FocusTiming::new(0.001, 0.0, 0.0),
            );
        }
        input[6].re = 1.0;
        detector.update(
            &input,
            None,
            0,
            0.0,
            0.5,
            0.001,
            FocusTiming::new(0.001, 0.0, 0.0),
        );
        for gain in [-12.0, 12.0] {
            let mut gains = [gain; 9];
            detector.apply(&mut gains, 0);
            assert!((gains[2] - gain * 0.5).abs() < 0.01);
            assert!((gains[6] - gain).abs() < 0.01);
        }
    }

    #[test]
    fn attack_controls_selection_and_release_survives_silence() {
        let response = |attack| {
            let mut detector = TransientFocus::new(1, 5);
            warm(&mut detector, 0.1, 1.0);
            tick(&mut detector, 1.0, 1.0, attack, 300.0);
            detector.channels[0][2].transient_mask
        };
        assert!(response(0.0) > 0.8);
        assert!(response(500.0) < 0.03);
        for amount in [-1.0, 1.0] {
            let mut detector = TransientFocus::new(1, 5);
            warm(&mut detector, 0.0, amount);
            if amount < 0.0 {
                warm(&mut detector, 1.0, amount);
            } else {
                tick(&mut detector, 1.0, amount, 0.0, 300.0);
            }
            let before = detector.channels[0][2];
            for _ in 0..100 {
                tick(&mut detector, 0.0, amount, 0.0, 300.0);
            }
            let after = detector.channels[0][2];
            assert!((before.transient_mask - after.transient_mask).abs() < 1.0e-5);
            assert!((before.sustain_mask - after.sustain_mask).abs() < 1.0e-5);
        }
    }

    #[test]
    fn all_is_exact_and_enabling_on_a_held_note_does_not_create_an_onset() {
        let mut detector = TransientFocus::new(1, 5);
        warm(&mut detector, 1.0, 0.0);
        let mut gains = [-9.25, 0.0, 4.5, -0.001, 1.0];
        let original = gains;
        detector.apply(&mut gains, 0);
        assert_eq!(gains, original);
        warm(&mut detector, 1.0, 1.0);
        detector.apply(&mut gains, 0);
        assert!(gains.iter().all(|gain| gain.abs() < 0.001));
        warm(&mut detector, 1.0, 0.0);
        gains = original;
        detector.apply(&mut gains, 0);
        assert_eq!(gains, original);
    }

    #[test]
    fn detection_is_level_and_hop_independent() {
        let response = |level: f32, hop: f32| {
            let mut detector = TransientFocus::new(1, 5);
            for _ in 0..(0.01 / hop).round() as usize {
                detector.update(
                    &[Complex32::new(level, 0.0); 5],
                    None,
                    0,
                    0.0,
                    1.0,
                    hop,
                    FocusTiming::new(hop, 0.0, 0.0),
                );
            }
            detector.channels[0][2].transient_mask
        };
        for hop in [0.0005, 0.001, 0.002] {
            assert!((response(0.001, hop) - response(1.0, 0.001)).abs() < 0.01);
        }
    }

    #[test]
    fn a_long_fft_hop_still_detects_a_new_onset() {
        let mut detector = TransientFocus::new(1, 5);
        let hop = 32768.0 / 4.0 / 48000.0;
        detector.update(
            &[Complex32::new(1.0, 0.0); 5],
            None,
            0,
            0.0,
            1.0,
            hop,
            FocusTiming::new(hop, 0.0, 0.0),
        );
        assert!(detector.channels[0][2].transient_mask > 0.99);
    }

    #[test]
    fn sidechain_link_source_switch_and_stereo_are_respected() {
        let mut detector = TransientFocus::new(2, 5);
        let input = [Complex32::new(1.0, 0.0); 5];
        let mut spectra = vec![vec![0.0; 5]; 2];
        for _ in 0..400 {
            for c in 0..2 {
                detector.update(
                    &input,
                    Some(&spectra),
                    c,
                    0.0,
                    1.0,
                    0.001,
                    FocusTiming::new(0.001, 0.0, 0.0),
                );
            }
        }
        spectra[1].fill(1.0);
        for c in 0..2 {
            detector.update(
                &input,
                Some(&spectra),
                c,
                0.0,
                1.0,
                0.001,
                FocusTiming::new(0.001, 0.0, 0.0),
            );
        }
        assert_eq!(detector.channels[0][2].transient_mask, 0.0);
        assert!(detector.channels[1][2].transient_mask > 0.99);
        detector.update(
            &input,
            Some(&spectra),
            0,
            1.0,
            1.0,
            0.001,
            FocusTiming::new(0.001, 0.0, 0.0),
        );
        assert!(detector.channels[0][2].transient_mask > 0.99);
        detector.update(
            &input,
            None,
            0,
            0.0,
            1.0,
            0.001,
            FocusTiming::new(0.001, 0.0, 0.0),
        );
        assert!(detector.channels[0][2].transient_mask > 0.99);
        assert_eq!(detector.channels[1][2].total, 0.0);
    }

    #[test]
    fn reserved_resizing_processing_silence_and_reset_do_not_allocate() {
        let mut detector = TransientFocus::new(2, 5);
        detector.reserve(2, 16385);
        let input = vec![Complex32::new(1.0e-20, 0.0); 16385];
        let mut gains = vec![-6.0; 16385];
        assert_no_alloc::assert_no_alloc(|| {
            for bins in [33, 16385, 65] {
                detector.resize(bins);
                for amount in [-1.0, 1.0, 0.0] {
                    for c in 0..2 {
                        detector.update(
                            &input[..bins],
                            None,
                            c,
                            0.0,
                            amount,
                            0.001,
                            FocusTiming::new(0.001, 150.0, 300.0),
                        );
                        detector.apply(&mut gains[..bins], c);
                    }
                }
                detector.reset();
            }
        });
        assert!(gains
            .iter()
            .all(|gain| gain.is_finite() && *gain >= -6.0 && *gain <= 0.0));
        assert!(detector
            .channels
            .iter()
            .flatten()
            .all(|state| state.total == 0.0));
    }
}
