//! Musical timing helpers. Host tempo is transient; only the manual fallback is saved.
pub(crate) fn host_bpm(tempo: Option<f64>) -> f32 {
    tempo
        .filter(|bpm| bpm.is_finite() && *bpm > 0.0 && *bpm <= f32::MAX as f64)
        .map(|bpm| bpm as f32)
        .filter(|bpm| *bpm > 0.0)
        .unwrap_or(0.0)
}

pub(crate) fn manual_bpm(bpm: f32) -> f32 {
    if bpm.is_finite() {
        bpm.clamp(20.0, 400.0)
    } else {
        120.0
    }
}

pub(crate) fn note_ms(bpm: f32, denominator: u32) -> Option<f32> {
    let ms = 240_000.0 / bpm / denominator as f32;
    (bpm.is_finite()
        && bpm > 0.0
        && denominator > 0
        && ms.is_finite()
        && (0.0..=10_000.0).contains(&ms))
    .then_some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn musical_times_follow_tempo_and_parameter_limits() {
        for (denom, ms) in [
            (128, 15.625),
            (64, 31.25),
            (32, 62.5),
            (16, 125.0),
            (8, 250.0),
            (4, 500.0),
            (2, 1000.0),
        ] {
            assert_eq!(note_ms(120.0, denom), Some(ms));
            assert_eq!(note_ms(60.0, denom), Some(ms * 2.0));
        }
        for bpm in [0.0, -120.0, f32::NAN, f32::INFINITY, 1.0] {
            assert_eq!(note_ms(bpm, 2), None);
        }
        assert_eq!(note_ms(120.0, 0), None);
    }

    #[test]
    fn invalid_host_tempo_uses_manual_fallback() {
        for bpm in [
            None,
            Some(f64::NAN),
            Some(f64::INFINITY),
            Some(-1.0),
            Some(0.0),
        ] {
            assert_eq!(host_bpm(bpm), 0.0);
        }
        assert_eq!(host_bpm(Some(127.5)), 127.5);
        assert_eq!(manual_bpm(f32::NAN), 120.0);
        assert_eq!(manual_bpm(1.0), 20.0);
        assert_eq!(manual_bpm(1000.0), 400.0);
    }
}
