//! Static spectral EQ bands, evaluated directly on the STFT frequency grid.
use nih_plug::prelude::*;

pub const MAX_EQ_POINTS: usize = 8;
pub const EQ_GAIN_LIMIT: f32 = 30.0;
pub const EQ_Q_MIN: f32 = 0.1;
pub const EQ_Q_MAX: f32 = 40.0;

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    #[id = "bell"]
    Bell,
    #[id = "notch"]
    Notch,
    #[id = "low_cut"]
    LowCut,
    #[id = "high_cut"]
    HighCut,
    #[id = "low_shelf"]
    LowShelf,
    #[id = "high_shelf"]
    HighShelf,
}
impl Shape {
    pub fn cut(self) -> bool {
        matches!(self, Self::LowCut | Self::HighCut)
    }
    pub fn gain(self) -> bool {
        !self.cut() && self != Self::Notch
    }
    pub fn label(self) -> &'static str {
        [
            "Bell",
            "Notch",
            "Low cut",
            "High cut",
            "Low shelf",
            "High shelf",
        ][self.to_index()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqPoint {
    pub enabled: bool,
    pub shape: Shape,
    pub slope: i32,
    pub frequency: f32,
    pub gain_db: f32,
    pub q: f32,
}
impl Default for EqPoint {
    fn default() -> Self {
        Self {
            enabled: false,
            shape: Shape::Bell,
            slope: 2,
            frequency: 1000.0,
            gain_db: 0.0,
            q: 1.0,
        }
    }
}

/// Magnitudes only. All bands share the existing STFT grid and smoothing.
pub struct EqCurve {
    bands: [(EqPoint, f32, f32); MAX_EQ_POINTS],
}
impl EqCurve {
    pub fn new(points: &[EqPoint; MAX_EQ_POINTS]) -> Self {
        Self {
            bands: std::array::from_fn(|i| {
                let p = points[i];
                (p, p.frequency.recip(), 10.0_f32.powf(p.gain_db / 20.0))
            }),
        }
    }
    pub fn gain_db(&self, frequency: f32) -> f32 {
        if !frequency.is_finite() || frequency < 0.0 {
            return 0.0;
        }
        self.bands
            .iter()
            .filter(|(p, _, _)| p.enabled)
            .map(|&(p, inv, a)| {
                let r = (frequency * inv).max(1e-6);
                match p.shape {
                    Shape::LowCut | Shape::HighCut => {
                        let x = if p.shape == Shape::LowCut {
                            r.recip()
                        } else {
                            r
                        };
                        // Butterworth magnitude, order 2, 4, 6 or 8.
                        -10.0 * (1.0 + x.powi(4 * p.slope)).log10().min(12.0)
                    }
                    Shape::LowShelf | Shape::HighShelf => {
                        let x = if p.shape == Shape::LowShelf {
                            r
                        } else {
                            r.recip()
                        };
                        p.gain_db / (1.0 + x.powf(2.0 * p.q.clamp(0.1, 8.0)))
                    }
                    _ if frequency == 0.0 => 0.0,
                    _ => {
                        let d = p.q * (r - r.recip());
                        let d2 = d * d;
                        if p.shape == Shape::Notch {
                            10.0 * (d2 / (1.0 + d2)).max(1e-12).log10()
                        } else {
                            10.0 * ((d2 + a) / (d2 + a.recip())).log10()
                        }
                    }
                }
            })
            .sum()
    }
}
#[cfg(test)]
fn gain_db(points: &[EqPoint; MAX_EQ_POINTS], frequency: f32) -> f32 {
    EqCurve::new(points).gain_db(frequency)
}

#[derive(Params)]
pub struct EqPointParams {
    #[id = "eq_shape"]
    pub shape: EnumParam<Shape>,
    #[id = "eq_order"]
    pub slope: IntParam,
    #[id = "eq_mute"]
    pub muted: BoolParam,
    #[id = "eq_enabled"]
    pub enabled: BoolParam,
    #[id = "eq_frequency"]
    pub frequency: FloatParam,
    #[id = "eq_gain"]
    pub gain_db: FloatParam,
    #[id = "eq_q"]
    pub q: FloatParam,
}
impl EqPointParams {
    pub fn new(index: usize) -> Self {
        let name = format!("EQ {}", index + 1);
        Self {
            shape: EnumParam::new(format!("{name} Type"), Shape::Bell)
                .hide()
                .hide_in_generic_ui(),
            slope: IntParam::new(
                format!("{name} Slope"),
                2,
                IntRange::Linear { min: 1, max: 4 },
            )
            .hide()
            .hide_in_generic_ui(),
            muted: BoolParam::new(format!("{name} Bypass"), false)
                .hide()
                .hide_in_generic_ui(),
            enabled: BoolParam::new(format!("{name} Enabled"), false)
                .hide()
                .hide_in_generic_ui(),
            frequency: FloatParam::new(
                format!("{name} Frequency"),
                1000.0,
                FloatRange::Skewed {
                    min: 30.0,
                    max: 22000.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(2))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz())
            .hide()
            .hide_in_generic_ui(),
            gain_db: FloatParam::new(
                format!("{name} Gain"),
                0.0,
                FloatRange::Linear {
                    min: -EQ_GAIN_LIMIT,
                    max: EQ_GAIN_LIMIT,
                },
            )
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(2))
            .hide()
            .hide_in_generic_ui(),
            q: FloatParam::new(
                format!("{name} Q"),
                1.0,
                FloatRange::Skewed {
                    min: EQ_Q_MIN,
                    max: EQ_Q_MAX,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_value_to_string(formatters::v2s_f32_rounded(2))
            .hide()
            .hide_in_generic_ui(),
        }
    }
    pub fn point(&self) -> EqPoint {
        EqPoint {
            enabled: self.enabled.value() && !self.muted.value(),
            shape: self.shape.value(),
            slope: self.slope.value(),
            frequency: self.frequency.value(),
            gain_db: self.gain_db.value(),
            q: self.q.value(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filter_shapes_are_finite_and_directional() {
        for shape in [
            Shape::LowCut,
            Shape::HighCut,
            Shape::LowShelf,
            Shape::HighShelf,
            Shape::Notch,
        ] {
            let mut bands = [EqPoint::default(); MAX_EQ_POINTS];
            bands[0] = EqPoint {
                enabled: true,
                shape,
                gain_db: 6.0,
                ..EqPoint::default()
            };
            let eq = EqCurve::new(&bands);
            let (lo, mid, hi) = (eq.gain_db(100.0), eq.gain_db(1000.0), eq.gain_db(10000.0));
            assert!(eq.gain_db(0.0).is_finite());
            match shape {
                Shape::LowCut => assert!(lo < -75.0 && hi.abs() < 0.01),
                Shape::HighCut => assert!(hi < -75.0 && lo.abs() < 0.01),
                Shape::LowShelf => assert!(lo > 5.9 && hi < 0.1),
                Shape::HighShelf => assert!(hi > 5.9 && lo < 0.1),
                Shape::Notch => assert!(mid <= -100.0 && hi > -0.1),
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn bell_center_q_symmetry_and_addition() {
        let mut points = [EqPoint::default(); MAX_EQ_POINTS];
        assert_eq!(gain_db(&points, 1000.0), 0.0);
        points[0] = EqPoint {
            enabled: true,
            gain_db: -6.0,
            ..EqPoint::default()
        };
        assert!((gain_db(&points, 1000.0) + 6.0).abs() < 1e-5);
        let wide = gain_db(&points, 2000.0);
        assert!((wide - gain_db(&points, 500.0)).abs() < 1e-5);
        points[0].q = 10.0;
        assert!(gain_db(&points, 2000.0).abs() < wide.abs());
        points[1] = EqPoint {
            gain_db: 6.0,
            ..points[0]
        };
        assert!(gain_db(&points, 1000.0).abs() < 1e-5);
        assert_eq!(gain_db(&points, 0.0), 0.0);
    }
}
