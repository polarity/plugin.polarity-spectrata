use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Peak {
    pub x: f32,
    pub y: f32,
    pub hz: f32,
    pub q: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Grab {
    pub peak: Peak,
    pub start_y: f32,
    pub gain: f32,
}

impl Grab {
    pub fn update(&mut self, y: f32, height: f32, range: u8, scale: f32) -> bool {
        let distance = (y - self.start_y - 3.0 * scale).max(0.0);
        self.gain =
            -(distance * 2.0 * range as f32 / height.max(1.0)).min(crate::eq::EQ_GAIN_LIMIT);
        distance > 0.0
    }
}

// Estimate the half-power bandwidth around the winning FFT bin. Stop at
// a neighbouring rise so a louder adjacent peak cannot widen this bell.
fn peak_q(values: &[f32], bin: usize) -> f32 {
    let cutoff = values[bin] * std::f32::consts::FRAC_1_SQRT_2;
    let mut lo = bin;
    let mut hi = bin;
    while lo > 1 && values[lo - 1] >= cutoff && values[lo - 1] <= values[lo] {
        lo -= 1;
    }
    while hi + 1 < values.len() && values[hi + 1] >= cutoff && values[hi + 1] <= values[hi] {
        hi += 1;
    }
    (bin as f32 / (hi - lo + 1) as f32).clamp(0.7, 16.0)
}

pub(super) fn collect(
    peaks: &mut Vec<Peak>,
    bounds: BoundingBox,
    heights: &[f32],
    bins: &[usize],
    values: &[f32],
    nyquist: f32,
) {
    let step = bounds.w / heights.len() as f32;
    for (i, &bin) in bins.iter().enumerate() {
        let h = heights[i];
        if bin == 0
            || h <= 0.0
            || (i > 0 && h <= heights[i - 1])
            || (i + 1 < heights.len() && h < heights[i + 1])
        {
            continue;
        }
        let hz = fft_bin_frequency(bin as f32, values.len(), nyquist);
        if (30.0..=22000.0).contains(&hz) {
            peaks.push(Peak {
                x: bounds.x + (i as f32 + 0.5) * step,
                y: bounds.bottom() - h * bounds.h,
                hz,
                q: peak_q(values, bin),
            });
        }
    }
}

pub(super) fn nearest(peaks: &[Peak], x: f32, y: f32, scale: f32) -> Option<Peak> {
    let distance = |p: &Peak| (p.x - x).powi(2) + (p.y - y).powi(2);
    peaks
        .iter()
        .filter(|p| distance(p) <= (16.0 * scale).powi(2))
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .copied()
}

pub(super) fn draw(
    cx: &mut DrawContext,
    canvas: &mut Canvas,
    font: vg::FontId,
    peak: Peak,
    gain: Option<f32>,
    full: bool,
) {
    let s = cx.scale_factor();
    let b = plot_bounds(cx.bounds(), s);
    let colors = theme::analyzer(cx);
    let ink = vg::Paint::color(colors.threshold_point_stroke).with_line_width(1.5 * s);
    let bg = vg::Paint::color(colors.axis_background);
    let mut marker = vg::Path::new();
    marker.circle(peak.x, peak.y, 5.0 * s);
    canvas.fill_path(&marker, &bg);
    canvas.stroke_path(&marker, &ink);
    let label = if full {
        "All 8 bands in use".to_owned()
    } else if let Some(db) = gain {
        format!("{:.1} Hz  {:.1} dB  Q {:.1}", peak.hz, db, peak.q)
    } else {
        format!("{:.1} Hz  Drag down", peak.hz)
    };
    let w = (label.len() as f32 * 6.7 + 16.0) * s;
    let x = (peak.x - w / 2.0).max(b.x).min(b.right() - w);
    let y = if peak.y - b.y >= 36.0 * s {
        peak.y - 34.0 * s
    } else {
        peak.y + 12.0 * s
    };
    let mut tag = vg::Path::new();
    tag.rounded_rect(x, y, w, 21.0 * s, 3.0 * s);
    canvas.fill_path(&tag, &bg);
    let text = ink
        .with_font(&[font])
        .with_font_size(11.0 * s)
        .with_text_align(vg::Align::Center);
    let _ = canvas.fill_text(x + w * 0.5, y + 14.0 * s, &label, &text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_uses_winning_bin_and_ignores_interpolated_bars_and_silence() {
        let b = BoundingBox {
            x: 20.,
            y: 30.,
            w: 100.,
            h: 200.,
        };
        let mut peaks = Vec::new();
        let mut values = [0.0; 1025];
        values[43] = 1.0;
        collect(
            &mut peaks,
            b,
            &[0., 0.25, 0.75, 0.5, 0.],
            &[0, 0, 43, 0, 0],
            &values,
            24000.,
        );
        assert_eq!(peaks.len(), 1);
        let p = nearest(&peaks, 79., 85., 1.).unwrap();
        assert_eq!((p.x, p.y, p.hz), (70., 80., 1007.8125));
        assert!(nearest(&peaks, 90., 80., 1.).is_none());
        assert!(nearest(&peaks, 90., 80., 1.5).is_some());
        peaks.clear();
        collect(&mut peaks, b, &[0.; 5], &[0; 5], &values, 24000.);
        assert!(peaks.is_empty());
    }

    #[test]
    fn bandwidth_stops_at_the_next_peak() {
        let mut values = [0.; 33];
        values[16] = 1.;
        assert_eq!(peak_q(&values, 16), 16.);
        values[14..19].copy_from_slice(&[0.75, 0.9, 1., 0.8, 1.2]);
        assert_eq!(peak_q(&values, 16), 4.);
    }

    #[test]
    fn dragging_only_cuts_after_scaled_dead_zone() {
        for scale in [0.75, 1., 1.5, 2.] {
            let mut grab = Grab {
                peak: Peak {
                    x: 60.,
                    y: 100.,
                    hz: 440.,
                    q: 4.,
                },
                start_y: 100.,
                gain: 0.,
            };
            let height = 400. * scale;
            assert!(!grab.update(100. + 3. * scale, height, 12, scale));
            assert!(grab.update(100. + 103. * scale, height, 12, scale));
            assert_eq!(grab.gain, -6.);
            grab.update(10000., height, 12, scale);
            assert_eq!(grab.gain, -crate::eq::EQ_GAIN_LIMIT);
            grab.update(50., height, 12, scale);
            assert_eq!(grab.gain, 0.);
        }
    }
}
