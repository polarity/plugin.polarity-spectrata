//! Cumulative, allocation-free threshold learning with a fixed logarithmic grid.
use atomic_refcell::AtomicRefCell;
use nih_plug::prelude::util;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::curve::{
    octave_offset, CurvePoint, MAX_THRESHOLD_CURVE_POINTS, THRESHOLD_CURVE_BEND_LIMIT,
    THRESHOLD_CURVE_MAX_FREQUENCY_HZ, THRESHOLD_CURVE_MIN_FREQUENCY_HZ,
    THRESHOLD_CURVE_POINT_OFFSET_LIMIT_DB,
};

pub(crate) const MATCH_CURVE_UPDATE_SECONDS: f32 = 0.1;
const SILENCE_FLOOR_DB: f32 = -120.0;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MatchCurveFit {
    pub(crate) intercept: f32,
    pub(crate) curve: f32,
    pub(crate) points: [CurvePoint; MAX_THRESHOLD_CURVE_POINTS],
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MatchCurveSnapshot {
    pub(crate) session: u64,
    pub(crate) revision: u64,
    pub(crate) seconds: f32,
    pub(crate) fit: Option<MatchCurveFit>,
}

/// The audio thread owns the producer; the editor owns the consumer. AtomicRefCell
/// only guards accidental concurrent access to each endpoint, never waits or locks.
/// Odd sessions are active; ending a session invalidates all pending audio updates.
pub(crate) struct MatchCurveRuntime {
    session: AtomicU64,
    input: AtomicRefCell<triple_buffer::Input<MatchCurveSnapshot>>,
    output: AtomicRefCell<triple_buffer::Output<MatchCurveSnapshot>>,
}

impl MatchCurveRuntime {
    pub(crate) fn new() -> Self {
        let (input, output) =
            triple_buffer::TripleBuffer::new(&MatchCurveSnapshot::default()).split();
        Self {
            session: AtomicU64::new(0),
            input: AtomicRefCell::new(input),
            output: AtomicRefCell::new(output),
        }
    }

    pub(crate) fn start(&self) -> u64 {
        // UI is the sole starter. Supersede any unfinished previous session.
        let session = (self.session.load(Ordering::Acquire) | 1).wrapping_add(2);
        self.session.store(session, Ordering::Release);
        session
    }

    pub(crate) fn session(&self) -> u64 {
        self.session.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.session() & 1 != 0
    }

    pub(crate) fn stop(&self, session: u64) {
        let _ = self.session.compare_exchange(
            session,
            session.wrapping_add(1),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    pub(crate) fn cancel(&self) {
        let session = self.session();
        if session & 1 != 0 {
            self.stop(session);
        }
    }

    pub(crate) fn publish(&self, snapshot: MatchCurveSnapshot) {
        if self.session() != snapshot.session {
            return;
        }
        if let Ok(mut input) = self.input.try_borrow_mut() {
            *input.input_buffer() = snapshot;
            input.publish();
        }
    }

    pub(crate) fn latest(&self, session: u64) -> Option<MatchCurveSnapshot> {
        let mut output = self.output.try_borrow_mut().ok()?;
        let snapshot = *output.read();
        (snapshot.session == session).then_some(snapshot)
    }
}

pub(crate) struct MatchCurveMeter {
    magnitude_sums: Vec<f64>,
    spectrum_count: u64,
    measured_frames: u64,
    frames_since_update: u64,
    session: u64,
    mode: u8,
    sample_rate: f32,
    revision: u64,
}

impl MatchCurveMeter {
    pub(crate) fn new(max_num_bins: usize) -> Self {
        Self {
            magnitude_sums: vec![0.0; max_num_bins],
            spectrum_count: 0,
            measured_frames: 0,
            frames_since_update: 0,
            session: 0,
            mode: 0,
            sample_rate: 44_100.0,
            revision: 0,
        }
    }

    pub(crate) fn resize(&mut self, num_bins: usize) {
        self.magnitude_sums.resize(num_bins, 0.0);
        self.session = 0;
    }

    pub(crate) fn sync(&mut self, runtime: &MatchCurveRuntime, sample_rate: f32, mode: u8) {
        let session = runtime.session();
        if session & 1 == 0 {
            self.session = 0;
            return;
        }
        if session == self.session {
            if self.mode != mode || self.sample_rate != sample_rate {
                runtime.stop(session);
                self.session = 0;
            }
            return;
        }
        self.magnitude_sums.fill(0.0);
        self.spectrum_count = 0;
        self.measured_frames = 0;
        self.frames_since_update = 0;
        self.revision = 0;
        self.session = session;
        self.mode = mode;
        self.sample_rate = sample_rate;
    }

    pub(crate) fn is_active(&self) -> bool {
        self.session & 1 != 0
    }

    pub(crate) fn measure_magnitudes<I: IntoIterator<Item = f32>>(&mut self, magnitudes: I) {
        if !self.is_active() {
            return;
        }
        for (sum, magnitude) in self.magnitude_sums.iter_mut().zip(magnitudes) {
            if magnitude.is_finite() && magnitude > 0.0 {
                *sum += magnitude as f64;
            }
        }
        self.spectrum_count += 1;
    }

    pub(crate) fn advance(
        &mut self,
        frames: usize,
        ln_freqs: &[f32],
        downwards_offset_db: f32,
        center_frequency: f32,
        slope: f32,
    ) -> Option<MatchCurveSnapshot> {
        if frames == 0 || !self.is_active() {
            return None;
        }
        self.measured_frames += frames as u64;
        self.frames_since_update += frames as u64;
        let interval = (self.sample_rate * MATCH_CURVE_UPDATE_SECONDS)
            .ceil()
            .max(1.0) as u64;
        if self.frames_since_update < interval {
            return None;
        }
        self.frames_since_update = 0;
        self.revision += 1;
        Some(MatchCurveSnapshot {
            session: self.session,
            revision: self.revision,
            seconds: self.measured_frames as f32 / self.sample_rate,
            fit: fit_average_curve_constrained(
                ln_freqs,
                &self.magnitude_sums,
                self.spectrum_count,
                downwards_offset_db,
                center_frequency,
                slope,
                self.sample_rate / 2.0,
            ),
        })
    }
}

/// Eight equally weighted band targets prevent dense linear FFT bins from
/// dominating the base fit. Empty bands interpolate on the same logarithmic grid.
pub(crate) fn fit_average_curve_constrained(
    ln_freqs: &[f32],
    magnitude_sums: &[f64],
    spectrum_count: u64,
    downwards_offset_db: f32,
    center_frequency: f32,
    slope: f32,
    nyquist: f32,
) -> Option<MatchCurveFit> {
    const N: usize = MAX_THRESHOLD_CURVE_POINTS;
    let max_frequency = THRESHOLD_CURVE_MAX_FREQUENCY_HZ.min(nyquist);
    if spectrum_count == 0
        || !max_frequency.is_finite()
        || max_frequency <= THRESHOLD_CURVE_MIN_FREQUENCY_HZ
        || !center_frequency.is_finite()
        || !slope.is_finite()
        || !downwards_offset_db.is_finite()
    {
        return None;
    }
    let min_ln = THRESHOLD_CURVE_MIN_FREQUENCY_HZ.ln();
    let max_ln = max_frequency.ln();
    let step = (max_ln - min_ln) / (N - 1) as f32;
    let positions: [f32; N] = std::array::from_fn(|i| min_ln + step * i as f32);
    let mut sums = [0.0f64; N];
    let mut counts = [0u32; N];
    let mut has_signal = false;
    let floor_gain = util::db_to_gain(SILENCE_FLOOR_DB) as f64;
    for (&ln_freq, &sum) in ln_freqs.iter().zip(magnitude_sums).skip(1) {
        if !ln_freq.is_finite() || ln_freq < min_ln - 1.0e-5 || ln_freq > max_ln + 1.0e-5 {
            continue;
        }
        let index = (((ln_freq - min_ln) / step + 0.5).floor() as usize).min(N - 1);
        let magnitude = if sum.is_finite() && sum > 0.0 {
            sum / spectrum_count as f64
        } else {
            0.0
        };
        has_signal |= magnitude > floor_gain;
        sums[index] += magnitude;
        counts[index] += 1;
    }
    if !has_signal {
        return None;
    }
    let mut targets = [0.0; N];
    for i in 0..N {
        if counts[i] != 0 {
            let magnitude = (sums[i] / counts[i] as f64).max(floor_gain) as f32;
            targets[i] = util::gain_to_db(magnitude).max(SILENCE_FLOOR_DB) - downwards_offset_db;
        }
    }
    for i in 0..N {
        if counts[i] != 0 {
            continue;
        }
        let left = (0..i).rev().find(|&j| counts[j] != 0);
        let right = (i + 1..N).find(|&j| counts[j] != 0);
        targets[i] = match (left, right) {
            (Some(l), Some(r)) => {
                targets[l] + (targets[r] - targets[l]) * (i - l) as f32 / (r - l) as f32
            }
            (Some(l), None) => targets[l],
            (None, Some(r)) => targets[r],
            (None, None) => return None,
        };
    }
    let center_ln = center_frequency.clamp(20.0, 20_000.0).ln();
    let mut sx2 = 0.0f64;
    let mut sx4 = 0.0f64;
    let mut sy = 0.0f64;
    let mut syx2 = 0.0f64;
    for i in 0..N {
        let x = octave_offset(positions[i], center_ln) as f64;
        let x2 = x * x;
        let y = targets[i] as f64 - slope as f64 * x;
        sx2 += x2;
        sx4 += x2 * x2;
        sy += y;
        syx2 += y * x2;
    }
    let determinant = N as f64 * sx4 - sx2 * sx2;
    if determinant.abs() <= f64::EPSILON {
        return None;
    }
    // These are the existing host parameter limits. Residuals must use the
    // clamped base so that the visible nodes reproduce the learned targets.
    let intercept = (((sy * sx4 - syx2 * sx2) / determinant) as f32).clamp(-100.0, 20.0);
    let curve = (((N as f64 * syx2 - sx2 * sy) / determinant) as f32)
        .clamp(-THRESHOLD_CURVE_BEND_LIMIT, THRESHOLD_CURVE_BEND_LIMIT);
    let points = std::array::from_fn(|i| {
        let x = octave_offset(positions[i], center_ln);
        CurvePoint {
            enabled: true,
            frequency: positions[i]
                .exp()
                .clamp(THRESHOLD_CURVE_MIN_FREQUENCY_HZ, max_frequency),
            offset_db: (targets[i] - (intercept + slope * x + curve * x * x)).clamp(
                -THRESHOLD_CURVE_POINT_OFFSET_LIMIT_DB,
                THRESHOLD_CURVE_POINT_OFFSET_LIMIT_DB,
            ),
        }
    });
    Some(MatchCurveFit {
        intercept,
        curve,
        points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve::{Curve, CurveParams};

    fn frequencies(bins: usize, nyquist: f32) -> Vec<f32> {
        (0..bins)
            .map(|i| {
                if i == 0 {
                    0.0
                } else {
                    (i as f32 * nyquist / (bins - 1) as f32).ln()
                }
            })
            .collect()
    }
    fn fit(freqs: &[f32], db: impl Fn(f32) -> f32, nyquist: f32) -> MatchCurveFit {
        let sums: Vec<_> = freqs
            .iter()
            .map(|&f| util::db_to_gain(db(f)) as f64)
            .collect();
        fit_average_curve_constrained(freqs, &sums, 1, 0.0, 1_000.0, 0.0, nyquist).unwrap()
    }
    fn assert_grid(fit: MatchCurveFit, max: f32) {
        assert!(fit.points.iter().all(|p| p.enabled));
        assert!((fit.points[0].frequency - 30.0).abs() < 0.001);
        assert!((fit.points[7].frequency - max).abs() < 0.1);
        let step = (max / 30.0).ln() / 7.0;
        for pair in fit.points.windows(2) {
            assert!(((pair[1].frequency / pair[0].frequency).ln() - step).abs() < 1.0e-5);
        }
    }
    #[test]
    fn bass_peaks_do_not_move_nodes() {
        let freqs = frequencies(2049, 24_000.0);
        let result = fit(
            &freqs,
            |f| {
                if f.exp() < 250.0 {
                    -5.0 + 5.0 * (f * 10.0).sin()
                } else {
                    -50.0
                }
            },
            24_000.0,
        );
        assert_grid(result, 22_000.0);
    }
    #[test]
    fn flat_spectrum_has_eight_neutral_nodes() {
        let result = fit(&frequencies(1025, 24_000.0), |_| -18.0, 24_000.0);
        assert_grid(result, 22_000.0);
        assert!((result.intercept + 18.0).abs() < 0.001);
        assert!(result.curve.abs() < 0.001);
        assert!(result.points.iter().all(|p| p.offset_db.abs() < 0.001));
    }
    #[test]
    fn fixed_slope_and_bend_reconstruct_all_band_targets() {
        // One FFT sample per node isolates the polynomial solver from band averaging.
        let freqs: Vec<_> = std::iter::once(0.0)
            .chain((0..8).map(|i| 30.0f32.ln() + (22_000.0f32 / 30.0).ln() * i as f32 / 7.0))
            .collect();
        let slope = -2.0;
        let center = 1_200.0f32;
        let sums: Vec<_> = freqs
            .iter()
            .map(|&f| {
                let x = (f.exp() / center).log2();
                util::db_to_gain(-35.0 + slope * x + 1.25 * x * x) as f64
            })
            .collect();
        let result =
            fit_average_curve_constrained(&freqs, &sums, 1, 3.0, center, slope, 24_000.0).unwrap();
        assert!((result.intercept + 38.0).abs() < 0.001);
        assert!((result.curve - 1.25).abs() < 0.001);
        assert!(result.points.iter().all(|p| p.offset_db.abs() < 0.001));
    }
    #[test]
    fn sparse_fft_and_low_sample_rate_remain_finite() {
        for bins in [3, 33, 1025] {
            let result = fit(&frequencies(bins, 8_000.0), |_| -24.0, 8_000.0);
            assert_grid(result, 8_000.0);
            assert!(result.points.iter().all(|p| p.offset_db.is_finite()));
        }
    }
    #[test]
    fn residuals_use_clamped_base() {
        let freqs = frequencies(2049, 24_000.0);
        let result = fit(&freqs, |_| 30.0, 24_000.0);
        assert_eq!(result.intercept, 20.0);
        let params = CurveParams {
            intercept: result.intercept,
            center_frequency: 1_000.0,
            slope: 0.0,
            curve: result.curve,
            points: result.points,
        };
        for point in result.points {
            assert!((Curve::new(&params).evaluate_ln(point.frequency.ln()) - 30.0).abs() < 0.001);
        }
    }
    #[test]
    fn silence_and_non_finite_values_do_not_create_results() {
        let freqs = frequencies(65, 24_000.0);
        for value in [0.0, f64::NAN, f64::INFINITY] {
            assert!(fit_average_curve_constrained(
                &freqs,
                &[value; 65],
                1,
                0.0,
                1_000.0,
                0.0,
                24_000.0
            )
            .is_none());
        }
    }
    #[test]
    fn cumulative_learning_is_unbounded_and_rate_limited() {
        let runtime = MatchCurveRuntime::new();
        let session = runtime.start();
        let mut meter = MatchCurveMeter::new(65);
        meter.sync(&runtime, 1_000.0, 0);
        let freqs = frequencies(65, 500.0);
        let mut latest = None;
        for i in 0..120 {
            meter.measure_magnitudes([if i < 60 { 1.0 } else { 3.0 }; 65]);
            let update = meter.advance(50, &freqs, 0.0, 1_000.0, 0.0);
            assert_eq!(update.is_some(), i % 2 == 1);
            if let Some(snapshot) = update {
                latest = Some(snapshot);
                runtime.publish(snapshot);
            }
        }
        let latest = latest.unwrap();
        assert_eq!(latest.seconds, 6.0);
        assert_eq!(latest.revision, 60);
        assert!((latest.fit.unwrap().intercept - util::gain_to_db(2.0)).abs() < 0.001);
        // Stop works without another audio callback, and retains the last published fit.
        runtime.stop(session);
        assert!(!runtime.is_active());
        assert_eq!(runtime.latest(session).unwrap().revision, 60);
    }
    #[test]
    fn new_sessions_reject_late_results_and_clear_accumulators() {
        let runtime = MatchCurveRuntime::new();
        let first = runtime.start();
        runtime.publish(MatchCurveSnapshot {
            session: first,
            revision: 1,
            ..Default::default()
        });
        runtime.stop(first);
        let second = runtime.start();
        runtime.stop(first);
        runtime.publish(MatchCurveSnapshot {
            session: first,
            revision: 2,
            ..Default::default()
        });
        assert!(runtime.latest(second).is_none());
        assert_eq!(runtime.session(), second);
        let mut meter = MatchCurveMeter::new(65);
        meter.sync(&runtime, 1_000.0, 0);
        meter.measure_magnitudes([1.0; 65]);
        runtime.stop(second);
        let third = runtime.start();
        meter.sync(&runtime, 1_000.0, 0);
        assert_eq!(meter.session, third);
        assert_eq!(meter.spectrum_count, 0);
        assert!(meter.magnitude_sums.iter().all(|&v| v == 0.0));
    }
    #[test]
    fn mode_and_sample_rate_changes_cancel_learning() {
        for change_rate in [false, true] {
            let runtime = MatchCurveRuntime::new();
            runtime.start();
            let mut meter = MatchCurveMeter::new(65);
            meter.sync(&runtime, 48_000.0, 0);
            meter.sync(
                &runtime,
                if change_rate { 44_100.0 } else { 48_000.0 },
                if change_rate { 0 } else { 1 },
            );
            assert!(!runtime.is_active());
            assert!(!meter.is_active());
        }
    }
    #[test]
    fn live_audio_path_does_not_allocate() {
        let runtime = MatchCurveRuntime::new();
        runtime.start();
        let mut meter = MatchCurveMeter::new(2049);
        let freqs = frequencies(2049, 24_000.0);
        assert_no_alloc::assert_no_alloc(|| {
            meter.sync(&runtime, 48_000.0, 0);
            for _ in 0..100 {
                meter.measure_magnitudes([0.1; 2049]);
                if let Some(snapshot) = meter.advance(1024, &freqs, 0.0, 1_000.0, 0.0) {
                    runtime.publish(snapshot);
                }
            }
        });
    }
}
