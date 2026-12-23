// Spectral Compressor: an FFT based compressor
// Copyright (C) 2021-2024 Robbert van der Helm
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use atomic_float::AtomicF32;
use atomic_refcell::AtomicRefCell;

use nih_plug::prelude::{BoolParam, FloatParam, Param};
use nih_plug_vizia::vizia::prelude::*;
use nih_plug_vizia::vizia::vg;
use nih_plug_vizia::widgets::RawParamEvent;
use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::analyzer::AnalyzerData;
use crate::curve::{
    octave_offset, Curve, CurvePoint, PINK_NOISE_SLOPE_OFFSET_DB_PER_OCT,
    THRESHOLD_CURVE_MAX_FREQUENCY_HZ, THRESHOLD_CURVE_MIN_FREQUENCY_HZ,
    THRESHOLD_CURVE_POINT_OFFSET_LIMIT_DB,
};
use crate::SpectralCompressorParams;

use super::display::{gain_labels, gain_to_y, DEFAULT_GAIN_RANGE};
use super::settings::Settings;
use super::theme;
mod peak_grab;
const BARS: usize = 104;

const LN_FREQ_RANGE_START_HZ: f32 = 2.9957323; // 20.0f32.ln();
const LN_FREQ_RANGE_END_HZ: f32 = 9.998797; // 22_000.0f32.ln();
const LN_FREQ_RANGE: f32 = LN_FREQ_RANGE_END_HZ - LN_FREQ_RANGE_START_HZ;
const VISUAL_TILT_ANCHOR_HZ: f32 = 1_000.0;
const LN_VISUAL_TILT_ANCHOR_HZ: f32 = 6.9077554; // 1_000.0f32.ln();
const FREQUENCY_GUIDES: [(f32, &str); 7] = [
    (300., "300"),
    (3000., "3k"),
    (20000., "20k"),
    (30.0, "30"),
    (100.0, "100"),
    (1_000.0, "1k"),
    (10_000.0, "10k"),
];

// All analyzer colors are defined in `theme.rs`.

/// A very analyzer showing the envelope followers as a magnitude spectrum with an overlay for the
/// gain reduction.
pub struct Analyzer {
    analyzer_data: Arc<AtomicRefCell<triple_buffer::Output<AnalyzerData>>>,
    sample_rate: Arc<AtomicF32>,
    params: Arc<SpectralCompressorParams>,
    frequency_guide_label_font: Cell<Option<vg::FontId>>,
    selected_point_index: Option<usize>,
    drag_active: bool,
    held_peaks: RefCell<Vec<peak_grab::Peak>>,
    pointer: Option<(f32, f32)>,
    grab: Option<peak_grab::Grab>,
    threshold_drag: Option<(u8, f32, f32)>,
    eq_mode: bool,
    eq_range: u8,
    eq_cache: RefCell<Option<([crate::eq::EqPoint; crate::eq::MAX_EQ_POINTS], Vec<f32>)>>,
}

impl Analyzer {
    /// Creates a new [`Analyzer`].
    pub fn new<LAnalyzerData, LRate>(
        cx: &mut Context,
        analyzer_data: LAnalyzerData,
        sample_rate: LRate,
        params: impl Lens<Target = Arc<SpectralCompressorParams>>,
    ) -> Handle<'_, Self>
    where
        LAnalyzerData: Lens<Target = Arc<AtomicRefCell<triple_buffer::Output<AnalyzerData>>>>,
        LRate: Lens<Target = Arc<AtomicF32>>,
    {
        Self {
            analyzer_data: analyzer_data.get(cx),
            sample_rate: sample_rate.get(cx),
            params: params.get(cx),
            frequency_guide_label_font: Cell::new(None),
            selected_point_index: None,
            drag_active: false,
            held_peaks: RefCell::new(Vec::with_capacity(BARS)),
            pointer: None,
            grab: None,
            threshold_drag: None,
            eq_mode: false,
            eq_range: DEFAULT_GAIN_RANGE,
            eq_cache: RefCell::new(None),
        }
        .build(
            cx,
            // This is an otherwise empty element only used for custom drawing
            |_cx| (),
        )
    }

    fn strip_param(&self, target: u8) -> &FloatParam {
        match target {
            0 => &self.params.compressors.upwards.threshold_offset_db,
            1 => &self.params.compressors.downwards.threshold_offset_db,
            _ => &self.params.threshold.threshold_db,
        }
    }

    fn strip_levels(&self) -> [f32; 2] {
        let base = self.params.threshold.threshold_db.value();
        [
            base + self.strip_param(0).value(),
            base + self.strip_param(1).value(),
        ]
    }

    fn strip_y(&self, bounds: BoundingBox) -> [f32; 2] {
        self.strip_levels()
            .map(|db| bounds.y + (1.0 - db_to_unclamped_t(db)).clamp(0.0, 1.0) * bounds.h)
    }

    fn strip_event(&mut self, cx: &mut EventContext, event: &mut Event) -> bool {
        let mut handled = false;
        event.map(|e, meta| {
            let b = graph_bounds(cx.bounds(), cx.scale_factor());
            let scale = cx.scale_factor();
            match e {
                WindowEvent::MouseDown(MouseButton::Left)
                | WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                    let x = cx.mouse().cursorx;
                    let y = cx.mouse().cursory;
                    if x < b.x
                        || x >= b.x + THRESHOLD_STRIP_WIDTH * scale
                        || y < b.y
                        || y > b.bottom()
                    {
                        return;
                    }
                    let ys = self.strip_y(b);
                    let near = [(y - ys[0]).abs(), (y - ys[1]).abs()];
                    let target = if near[0].min(near[1]) <= 9.0 * scale {
                        if (ys[0] - ys[1]).abs() < 18.0 * scale {
                            let fraction = (x - b.x) / (THRESHOLD_STRIP_WIDTH * scale);
                            if fraction < 0.35 {
                                0
                            } else if fraction > 0.65 {
                                1
                            } else {
                                2
                            }
                        } else if near[0] < near[1] {
                            0
                        } else {
                            1
                        }
                    } else if y >= ys[0].min(ys[1]) && y <= ys[0].max(ys[1]) {
                        2
                    } else {
                        return;
                    };
                    if super::ExportUiModel::curve_learning.get(cx) {
                        return;
                    }
                    if matches!(e, WindowEvent::MouseDoubleClick(MouseButton::Left)) {
                        // End the second click's drag gesture before resetting the offsets.
                        if let Some((active_target, _, _)) = self.threshold_drag.take() {
                            Self::emit_end(cx, self.strip_param(active_target));
                            cx.release();
                            cx.set_active(false);
                        }
                        for offset_target in [0, 1] {
                            if target == offset_target || target == 2 {
                                let param = self.strip_param(offset_target);
                                Self::emit_begin(cx, param);
                                Self::emit_set(cx, param, param.default_plain_value());
                                Self::emit_end(cx, param);
                            }
                        }
                        handled = true;
                        meta.consume();
                        return;
                    }
                    let param = self.strip_param(target);
                    Self::emit_begin(cx, param);
                    self.threshold_drag = Some((target, y, param.value()));
                    cx.capture();
                    cx.focus();
                    cx.set_active(true);
                    handled = true;
                }
                WindowEvent::MouseMove(_, y) => {
                    if let Some((target, start_y, value)) = self.threshold_drag {
                        if b.h > 0.0 {
                            Self::emit_set(
                                cx,
                                self.strip_param(target),
                                value + (start_y - y) * 100.0 / b.h,
                            );
                        }
                        handled = true;
                    }
                }
                WindowEvent::MouseUp(MouseButton::Left) => {
                    if let Some((target, _, _)) = self.threshold_drag.take() {
                        Self::emit_end(cx, self.strip_param(target));
                        cx.release();
                        cx.set_active(false);
                        handled = true;
                    }
                }
                _ => {}
            }
            if handled {
                meta.consume();
            }
        });
        handled
    }

    fn draw_threshold_strip(
        &self,
        cx: &mut DrawContext,
        canvas: &mut Canvas,
        font: Option<vg::FontId>,
    ) {
        let b = graph_bounds(cx.bounds(), cx.scale_factor());
        let scale = cx.scale_factor();
        let width = THRESHOLD_STRIP_WIDTH * scale;
        let colors = theme::analyzer(cx);
        let ys = self.strip_y(b);
        let mut background = vg::Path::new();
        background.rect(b.x, b.y, width, b.h);
        canvas.fill_path(&background, &vg::Paint::color(colors.axis_background));
        canvas.scissor(b.x, b.y, width, b.h);
        let mut middle = vg::Path::new();
        let mid_y = (ys[0] + ys[1]) * 0.5;
        for i in 0..8 {
            let x = b.x + (4.0 + i as f32 * 8.0) * scale;
            middle.move_to(x, mid_y);
            middle.line_to(x + 4.0 * scale, mid_y);
        }
        canvas.stroke_path(
            &middle,
            &vg::Paint::color(colors.threshold_reference).with_line_width(scale),
        );
        let levels = self.strip_levels();
        for (i, color) in [colors.threshold_upwards, colors.threshold_downwards]
            .into_iter()
            .enumerate()
        {
            let mut line = vg::Path::new();
            // Offset the grips horizontally so coincident thresholds remain reachable.
            let (left, right) = if (ys[0] - ys[1]).abs() < 18.0 * scale {
                if i == 0 {
                    (3.0, 24.0)
                } else {
                    (48.0, 69.0)
                }
            } else {
                (3.0, 69.0)
            };
            line.move_to(b.x + left * scale, ys[i]);
            line.line_to(b.x + right * scale, ys[i]);
            canvas.stroke_path(&line, &vg::Paint::color(color).with_line_width(2.0 * scale));
            if let Some(font) = font {
                let text = format!("{} {:.1}", if i == 0 { "U" } else { "D" }, levels[i]);
                let y = if i == 0 {
                    ys[i] - 6.0 * scale
                } else {
                    ys[i] + 14.0 * scale
                };
                let paint = vg::Paint::color(color)
                    .with_font(&[font])
                    .with_font_size(10.0 * scale);
                let _ = canvas.fill_text(
                    b.x + 4.0 * scale,
                    y.clamp(b.y + 12.0 * scale, b.bottom() - 3.0 * scale),
                    &text,
                    &paint,
                );
            }
        }
        canvas.reset_scissor();
    }

    fn begin_drag(&mut self, cx: &mut EventContext, point_index: usize) {
        if self.eq_mode {
            cx.emit(super::bands::SelectBand(point_index));
        }
        self.selected_point_index = Some(point_index);
        self.drag_active = true;

        let (_, frequency, gain) = self.point_params(point_index);
        Self::emit_begin(cx, frequency);
        Self::emit_begin(cx, gain);
    }

    fn finish_drag(&mut self, cx: &mut EventContext) {
        self.grab = None;
        cx.needs_redraw();
        if let Some(point_index) = self.selected_point_index {
            let (_, frequency, gain) = self.point_params(point_index);
            Self::emit_end(cx, frequency);
            Self::emit_end(cx, gain);
        }

        self.selected_point_index = None;
        self.drag_active = false;
        cx.release();
        cx.set_active(false);
    }

    fn point_params(&self, index: usize) -> (&BoolParam, &FloatParam, &FloatParam) {
        if self.eq_mode {
            let p = &self.params.threshold.eq_points[index];
            (&p.enabled, &p.frequency, &p.gain_db)
        } else {
            let p = &self.params.threshold.curve_points[index];
            (&p.enabled, &p.frequency, &p.offset_db)
        }
    }
    fn first_free_point_index(&self) -> Option<usize> {
        (0..crate::eq::MAX_EQ_POINTS).find(|&i| !self.point_params(i).0.value())
    }

    fn drag_peak(&mut self, cx: &mut EventContext, y: f32, height: f32) {
        let Some(mut grab) = self.grab else { return };
        let pulled = grab.update(y, height, self.eq_range, cx.scale_factor());
        self.grab = Some(grab);
        if let Some(i) = self.selected_point_index {
            Self::emit_set(cx, &self.params.threshold.eq_points[i].gain_db, grab.gain);
        } else if pulled {
            let Some(i) = self.first_free_point_index() else { return };
            self.begin_drag(cx, i);
            let band = &self.params.threshold.eq_points[i];
            // Configure the disabled slot first, including any previous cut or mute state.
            super::bands::reset_with_q(cx, band, grab.peak.q);
            Self::emit_set(cx, &band.frequency, grab.peak.hz);
            Self::emit_set(cx, &band.gain_db, grab.gain);
            super::bands::set(cx, &band.enabled, true);
        }
        cx.needs_redraw();
    }
    fn set_point_enabled(&self, cx: &mut EventContext, index: usize, enabled: bool) {
        let p = self.point_params(index).0;
        Self::emit_begin(cx, p);
        Self::emit_set(cx, p, enabled);
        Self::emit_end(cx, p);
        if self.eq_mode && enabled {
            super::bands::reset(cx, &self.params.threshold.eq_points[index]);
        }
    }
    fn set_point_position(&self, cx: &mut EventContext, index: usize, frequency: f32, gain: f32) {
        let (_, f, g) = self.point_params(index);
        Self::emit_set(cx, f, frequency);
        if !self.eq_mode || self.params.threshold.eq_points[index].shape.value().gain() {
            Self::emit_set(cx, g, gain);
        }
    }

    fn hit_test_point(
        &self,
        bounds: BoundingBox,
        x: f32,
        y: f32,
        scale_factor: f32,
    ) -> Option<usize> {
        if bounds.w <= 0.0 || bounds.h <= 0.0 {
            return None;
        }

        if self.eq_mode {
            let range = self.eq_range;
            return self
                .params
                .threshold
                .eq_points
                .iter()
                .enumerate()
                .filter(|(_, p)| p.enabled.value())
                .filter_map(|(i, p)| {
                    let px = bounds.x
                        + (p.frequency.value().ln() - LN_FREQ_RANGE_START_HZ) / LN_FREQ_RANGE
                            * bounds.w;
                    let py = bounds.y
                        + gain_to_y(
                            if p.shape.value().gain() {
                                p.gain_db.value()
                            } else {
                                0.
                            },
                            range,
                        ) * bounds.h;
                    let d = (x - px).powi(2) + (y - py).powi(2);
                    (d <= (scale_factor * 8.0).powi(2)).then_some((i, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i);
        }
        let curve_params = self.params.threshold.curve_params();
        let curve = Curve::new(&curve_params);
        let display_offset_db = self.editable_curve_display_offset_db();
        let hit_radius = scale_factor * 8.0;
        let max_distance_squared = hit_radius * hit_radius;
        let mut nearest = None;

        for (index, point) in curve_params.points.iter().enumerate() {
            let Some((point_x, point_y)) =
                point_screen_position(bounds, &curve, point, display_offset_db)
            else {
                continue;
            };

            let dx = x - point_x;
            let dy = y - point_y;
            let distance_squared = (dx * dx) + (dy * dy);
            if distance_squared <= max_distance_squared
                && nearest
                    .map(|(_, nearest_distance_squared)| {
                        distance_squared < nearest_distance_squared
                    })
                    .unwrap_or(true)
            {
                nearest = Some((index, distance_squared));
            }
        }

        nearest.map(|(index, _)| index)
    }

    fn screen_to_point_values(&self, bounds: BoundingBox, x: f32, y: f32) -> (f32, f32) {
        let x_t = if bounds.w <= 0.0 {
            0.0
        } else {
            ((x - bounds.x) / bounds.w).clamp(0.0, 1.0)
        };
        let y_t = if bounds.h <= 0.0 {
            0.0
        } else {
            (1.0 - ((y - bounds.y) / bounds.h)).clamp(0.0, 1.0)
        };

        let ln_freq = LN_FREQ_RANGE_START_HZ + (LN_FREQ_RANGE * x_t);
        let frequency = ln_freq.exp().clamp(
            THRESHOLD_CURVE_MIN_FREQUENCY_HZ,
            THRESHOLD_CURVE_MAX_FREQUENCY_HZ,
        );
        if self.eq_mode {
            return (
                frequency,
                ((y_t - 0.5) * 2.0 * self.eq_range as f32)
                    .clamp(-crate::eq::EQ_GAIN_LIMIT, crate::eq::EQ_GAIN_LIMIT),
            );
        }
        let clicked_db = display_db_to_raw_db(unclamped_t_to_db(y_t), ln_freq);
        let curve_params = self.params.threshold.curve_params();
        let curve = Curve::new(&curve_params);
        let offset_db = (clicked_db
            - self.editable_curve_display_offset_db()
            - curve.evaluate_base_ln(ln_freq))
        .clamp(
            -THRESHOLD_CURVE_POINT_OFFSET_LIMIT_DB,
            THRESHOLD_CURVE_POINT_OFFSET_LIMIT_DB,
        );

        (frequency, offset_db)
    }

    fn editable_curve_display_offset_db(&self) -> f32 {
        let upwards_offset_db = self.params.compressors.upwards.threshold_offset_db.value();
        let downwards_offset_db = self
            .params
            .compressors
            .downwards
            .threshold_offset_db
            .value();

        (upwards_offset_db + downwards_offset_db) * 0.5
    }

    fn draw_eq(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        let points = std::array::from_fn(|i| self.params.threshold.eq_points[i].point());
        let active = super::CurveEditor::eq.get(cx);
        if !active && !points.iter().any(|p| p.enabled) {
            return;
        }
        let b = plot_bounds(cx.bounds(), cx.scale_factor());
        let range = gain_range(cx);
        let color = theme::analyzer(cx).threshold_point_stroke;
        let paint = vg::Paint::color(color)
            .with_line_width(cx.scale_factor() * if active { 2.0 } else { 1.0 });
        let mut path = vg::Path::new();
        let steps = (b.w / cx.scale_factor()).ceil().max(1.0) as usize;
        let mut cache = self.eq_cache.borrow_mut();
        if cache
            .as_ref()
            .map(|(p, values)| p != &points || values.len() != steps + 1)
            .unwrap_or(true)
        {
            let curve = crate::eq::EqCurve::new(&points);
            let values = (0..=steps)
                .map(|i| {
                    curve.gain_db(
                        (LN_FREQ_RANGE_START_HZ + i as f32 / steps as f32 * LN_FREQ_RANGE).exp(),
                    )
                })
                .collect();
            *cache = Some((points, values));
        }
        let values = &cache.as_ref().unwrap().1;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let gain = values[i];
            let x = b.x + t * b.w;
            let y = b.y + gain_to_y(gain, range) * b.h;
            if i == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        canvas.scissor(b.x, b.y, b.w, b.h);
        canvas.stroke_path(&path, &paint);
        if active {
            for (i, p) in points
                .iter()
                .enumerate()
                .filter(|(i, _)| self.params.threshold.eq_points[*i].enabled.value())
            {
                let x = b.x + (p.frequency.ln() - LN_FREQ_RANGE_START_HZ) / LN_FREQ_RANGE * b.w;
                let y = b.y + gain_to_y(if p.shape.gain() { p.gain_db } else { 0. }, range) * b.h;
                let r = 5.0 * cx.scale_factor();
                let mut node = vg::Path::new();
                node.rect(x - r, y - r, 2.0 * r, 2.0 * r);
                canvas.fill_path(
                    &node,
                    &vg::Paint::color(if super::CurveEditor::band.get(cx) == i {
                        color
                    } else {
                        theme::analyzer(cx).threshold_point_fill
                    }),
                );
                canvas.stroke_path(&node, &paint);
                if let Some(font) = self.frequency_guide_label_font.get() {
                    let text = vg::Paint::color(color)
                        .with_font(&[font])
                        .with_font_size(10. * cx.scale_factor())
                        .with_text_align(vg::Align::Center);
                    let _ = canvas.fill_text(
                        x,
                        (y - 2.4 * r).max(b.y + 2.5 * r),
                        ["01", "02", "03", "04", "05", "06", "07", "08"][i],
                        &text,
                    );
                }
            }
        }
        canvas.reset_scissor();
    }

    fn emit_begin<P: Param>(cx: &mut EventContext, param: &P) {
        cx.emit(RawParamEvent::BeginSetParameter(param.as_ptr()));
    }

    fn emit_set<P: Param>(cx: &mut EventContext, param: &P, value: P::Plain) {
        cx.emit(RawParamEvent::SetParameterNormalized(
            param.as_ptr(),
            param.preview_normalized(value),
        ));
    }

    fn emit_end<P: Param>(cx: &mut EventContext, param: &P) {
        cx.emit(RawParamEvent::EndSetParameter(param.as_ptr()));
    }
}

impl View for Analyzer {
    fn element(&self) -> Option<&'static str> {
        Some("analyzer")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        if (!super::CurveEditor::eq.get(cx) || self.threshold_drag.is_some())
            && self.strip_event(cx, event)
        {
            return;
        }
        let eq_mode = super::CurveEditor::eq.get(cx);
        if eq_mode != self.eq_mode {
            self.pointer = None;
            if self.drag_active {
                self.finish_drag(cx);
            }
        }
        self.eq_mode = eq_mode;
        self.eq_range = cx
            .data::<Settings>()
            .map(|s| s.gain_range_db)
            .unwrap_or(DEFAULT_GAIN_RANGE);
        if !eq_mode && super::ExportUiModel::curve_learning.get(cx) {
            if self.drag_active {
                self.finish_drag(cx);
            }
            return;
        }
        event.map(|window_event, meta| match window_event {
            WindowEvent::MouseDown(MouseButton::Left)
            | WindowEvent::MouseDoubleClick(MouseButton::Left)
            | WindowEvent::MouseTripleClick(MouseButton::Left) => {
                if self.drag_active {
                    self.finish_drag(cx);
                    meta.consume();
                    return;
                }

                let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
                let x = cx.mouse().cursorx;
                let y = cx.mouse().cursory;
                if !inside_plot(bounds, x, y) {
                    return;
                }

                if let Some(point_index) = self.hit_test_point(bounds, x, y, cx.scale_factor()) {
                    self.begin_drag(cx, point_index);
                } else if let Some(peak) = self.eq_mode.then(|| {
                    peak_grab::nearest(&self.held_peaks.borrow(), x, y, cx.scale_factor())
                }).flatten() {
                    self.grab = Some(peak_grab::Grab { peak, start_y: y, gain: 0.0 });
                    self.drag_active = true;
                } else if let Some(point_index) = self.first_free_point_index() {
                    let (frequency, offset_db) = self.screen_to_point_values(bounds, x, y);
                    self.set_point_enabled(cx, point_index, true);
                    self.begin_drag(cx, point_index);
                    self.set_point_position(cx, point_index, frequency, offset_db);
                } else {
                    meta.consume();
                    return;
                }

                cx.capture();
                cx.focus();
                cx.set_active(true);
                meta.consume();
            }
            WindowEvent::MouseDown(MouseButton::Right)
            | WindowEvent::MouseDoubleClick(MouseButton::Right)
            | WindowEvent::MouseTripleClick(MouseButton::Right) => {
                if self.drag_active {
                    self.finish_drag(cx);
                    meta.consume();
                    return;
                }

                let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
                let x = cx.mouse().cursorx;
                let y = cx.mouse().cursory;
                if !inside_plot(bounds, x, y) {
                    return;
                }

                if let Some(point_index) = self.hit_test_point(bounds, x, y, cx.scale_factor()) {
                    self.set_point_enabled(cx, point_index, false);
                    meta.consume();
                }
            }
            WindowEvent::MouseScroll(_, delta) if self.eq_mode => {
                if !inside_plot(
                    plot_bounds(cx.bounds(), cx.scale_factor()),
                    cx.mouse().cursorx,
                    cx.mouse().cursory,
                ) {
                    return;
                }
                if let Some(i) = self.hit_test_point(
                    plot_bounds(cx.bounds(), cx.scale_factor()),
                    cx.mouse().cursorx,
                    cx.mouse().cursory,
                    cx.scale_factor(),
                ) {
                    cx.emit(super::bands::SelectBand(i));
                    if self.params.threshold.eq_points[i].shape.value().cut() {
                        return;
                    }
                    let q = &self.params.threshold.eq_points[i].q;
                    let value = (q.value() * 2.0_f32.powf(*delta * 0.125))
                        .clamp(crate::eq::EQ_Q_MIN, crate::eq::EQ_Q_MAX);
                    Self::emit_begin(cx, q);
                    Self::emit_set(cx, q, value);
                    Self::emit_end(cx, q);
                    meta.consume();
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) => {
                if self.drag_active {
                    self.finish_drag(cx);
                    meta.consume();
                }
            }
            WindowEvent::MouseLeave => {
                if self.pointer.take().is_some() {
                    cx.needs_redraw();
                }
            }
            WindowEvent::MouseMove(x, y) => {
                if self.eq_mode {
                    self.pointer = Some((*x, *y));
                    if !self.held_peaks.borrow().is_empty() {
                        cx.needs_redraw();
                    }
                }
                if self.drag_active {
                    if self.grab.is_some() {
                        self.drag_peak(cx, *y, plot_bounds(cx.bounds(), cx.scale_factor()).h);
                    } else if let Some(point_index) = self.selected_point_index {
                        let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
                        let (frequency, offset_db) = self.screen_to_point_values(bounds, *x, *y);
                        self.set_point_position(cx, point_index, frequency, offset_db);
                    }

                    meta.consume();
                }
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        let bounds = cx.bounds();
        if bounds.w == 0.0 || bounds.h == 0.0 {
            return;
        }

        // Fill the analyzer background explicitly since custom canvas drawing
        // bypasses the CSS background-color property
        let mut bg_path = vg::Path::new();
        bg_path.rect(bounds.x, bounds.y, bounds.w, bounds.h);
        canvas.fill_path(&bg_path, &vg::Paint::color(theme::analyzer(cx).background));

        let mut scan = vg::Path::new();
        let stride = 4. * cx.scale_factor();
        for row in 1..(bounds.h / stride) as usize {
            let y = bounds.y + row as f32 * stride;
            scan.move_to(bounds.x, y);
            scan.line_to(bounds.right(), y);
        }
        canvas.stroke_path(
            &scan,
            &vg::Paint::color(vg::Color::rgba(131, 207, 193, 10))
                .with_line_width(cx.scale_factor()),
        );
        draw_frequency_guide_lines(cx, canvas);
        draw_gain_guides(cx, canvas);

        // The analyzer data is pulled directly from the spectral `CompressorBank`
        let Ok(mut analyzer_data) = self.analyzer_data.try_borrow_mut() else {
            return;
        };
        let analyzer_data = analyzer_data.read();
        let nyquist = self.sample_rate.load(Ordering::Relaxed) / 2.0;

        draw_spectrum(cx, canvas, analyzer_data, nyquist, &mut self.held_peaks.borrow_mut());
        if !super::CurveEditor::eq.get(cx) {
            draw_threshold_curve(cx, canvas, analyzer_data);
            draw_gain_reduction(cx, canvas, analyzer_data, nyquist);
        }
        self.draw_eq(cx, canvas);
        let label_font = self.frequency_guide_label_font.get().or_else(|| {
            canvas
                .add_font_mem(include_bytes!(
                    "../../assets/fonts/JetBrainsMono-Regular.ttf"
                ))
                .ok()
                .inspect(|font_id| self.frequency_guide_label_font.set(Some(*font_id)))
        });
        draw_frequency_guide_labels(cx, canvas, label_font);
        draw_gain_axis(cx, canvas, label_font);
        if !super::CurveEditor::eq.get(cx) {
            self.draw_threshold_strip(cx, canvas, label_font);
        } else if let Some(font) = label_font {
            let scale = cx.scale_factor();
            let plot = plot_bounds(bounds, scale);
            let peak = self.grab.map(|g| g.peak).or_else(|| {
                let (x, y) = self.pointer?;
                if self.drag_active || !inside_plot(plot, x, y)
                    || self.hit_test_point(plot, x, y, scale).is_some() {
                    return None;
                }
                peak_grab::nearest(&self.held_peaks.borrow(), x, y, scale)
            });
            if let Some(peak) = peak {
                let full = !self.params.threshold.eq_points.iter().any(|b| !b.enabled.value())
                    && self.selected_point_index.is_none();
                peak_grab::draw(cx, canvas, font, peak, self.grab.map(|g| g.gain), full);
            }
        }

        // Draw the border last
        let border_width = cx.border_width();
        let border_color: vg::Color = cx.border_color().into();

        let mut path = vg::Path::new();
        {
            let x = bounds.x + border_width / 2.0;
            let y = bounds.y + border_width / 2.0;
            let w = bounds.w - border_width;
            let h = bounds.h - border_width;
            path.move_to(x, y);
            path.line_to(x, y + h);
            path.line_to(x + w, y + h);
            path.line_to(x + w, y);
            path.close();
        }

        let paint = vg::Paint::color(border_color).with_line_width(border_width);
        canvas.stroke_path(&path, &paint);
    }
}

/// Compute an unclamped value based on a decibel value -80 and is mapped to 0, +20 is mapped to 1,
/// and all other values are linearly interpolated from there
#[inline]
fn db_to_unclamped_t(db_value: f32) -> f32 {
    (db_value + 80.0) / 100.0
}

// Keep the frequency mapping identical for rendering, hit testing and dragging.
const GAIN_AXIS_WIDTH: f32 = 48.0;
const THRESHOLD_STRIP_WIDTH: f32 = 72.0;

fn graph_bounds(mut bounds: BoundingBox, scale: f32) -> BoundingBox {
    bounds.h = (bounds.h - 26. * scale).max(0.);
    bounds
}
fn plot_bounds(bounds: BoundingBox, scale: f32) -> BoundingBox {
    let mut bounds = graph_bounds(bounds, scale);
    bounds.x += THRESHOLD_STRIP_WIDTH * scale;
    bounds.w = (bounds.w - (GAIN_AXIS_WIDTH + THRESHOLD_STRIP_WIDTH) * scale).max(0.0);
    bounds
}

fn inside_plot(bounds: BoundingBox, x: f32, y: f32) -> bool {
    bounds.w > 0.0 && x >= bounds.x && x < bounds.right() && y >= bounds.y && y <= bounds.bottom()
}

fn draw_gain_axis(cx: &mut DrawContext, canvas: &mut Canvas, font: Option<vg::FontId>) {
    let bounds = cx.bounds();
    let s = cx.scale_factor();
    let plot = plot_bounds(bounds, s);
    let bounds = graph_bounds(bounds, s);
    let colors = theme::analyzer(cx);
    let mut background = vg::Path::new();
    background.rect(plot.right(), bounds.y, GAIN_AXIS_WIDTH * s, bounds.h);
    canvas.fill_path(&background, &vg::Paint::color(colors.axis_background));

    canvas.scissor(bounds.x, bounds.y, bounds.w, bounds.h);
    let mut separator = vg::Path::new();
    separator.move_to(plot.right(), bounds.y);
    separator.line_to(plot.right(), bounds.bottom());
    canvas.stroke_path(
        &separator,
        &vg::Paint::color(colors.frequency_guide_line).with_line_width(s),
    );
    for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let y = bounds.y + bounds.h * fraction;
        let mut tick = vg::Path::new();
        tick.move_to(plot.right(), y);
        tick.line_to(plot.right() + 4.0 * s, y);
        let color = if fraction == 0.5 {
            colors.gain_zero_line
        } else {
            colors.frequency_guide_line
        };
        canvas.stroke_path(&tick, &vg::Paint::color(color).with_line_width(s));
    }
    canvas.reset_scissor();
    draw_gain_labels(cx, canvas, font);
}

fn gain_range(cx: &DrawContext) -> u8 {
    cx.data::<Settings>()
        .map(|s| s.gain_range_db)
        .unwrap_or(DEFAULT_GAIN_RANGE)
}

fn draw_gain_guides(cx: &mut DrawContext, canvas: &mut Canvas) {
    let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
    let colors = theme::analyzer(cx);
    canvas.scissor(bounds.x, bounds.y, bounds.w, bounds.h);
    for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let y = bounds.y + bounds.h * fraction;
        let mut path = vg::Path::new();
        path.move_to(bounds.x, y);
        path.line_to(bounds.right(), y);
        let color = if fraction == 0.5 {
            colors.gain_zero_line
        } else {
            colors.frequency_guide_line
        };
        canvas.stroke_path(
            &path,
            &vg::Paint::color(color).with_line_width(cx.scale_factor()),
        );
    }
    canvas.reset_scissor();
}

fn draw_gain_labels(cx: &mut DrawContext, canvas: &mut Canvas, font: Option<vg::FontId>) {
    let b = graph_bounds(cx.bounds(), cx.scale_factor());
    let s = cx.scale_factor();
    let colors = theme::analyzer(cx);
    let mut paint = vg::Paint::color(colors.frequency_guide_label)
        .with_font_size(9.0 * s)
        .with_text_align(vg::Align::Right)
        .with_text_baseline(vg::Baseline::Top);
    if let Some(font) = font {
        paint = paint.with_font(&[font]);
    }
    canvas.scissor(b.x, b.y, b.w, b.h);
    for (fraction, label) in std::iter::once((0.0, "Gain dB")).chain(
        [0.0, 0.25, 0.5, 0.75, 1.0]
            .into_iter()
            .zip(gain_labels(gain_range(cx))),
    ) {
        // Keep the top label below both the frequency labels and the axis title.
        let y = if label == "Gain dB" {
            b.y + 7.0 * s
        } else {
            (b.y + b.h * fraction - 6.0 * s).clamp(b.y + 23.0 * s, b.bottom() - 15.0 * s)
        };
        let _ = canvas.fill_text(b.right() - 6.0 * s, y, label, &paint);
    }
    canvas.reset_scissor();
}

#[inline]
fn unclamped_t_to_db(t: f32) -> f32 {
    (t * 100.0) - 80.0
}

#[inline]
fn visual_tilt_offset_db(ln_frequency: f32) -> f32 {
    debug_assert!((LN_VISUAL_TILT_ANCHOR_HZ - VISUAL_TILT_ANCHOR_HZ.ln()).abs() < 1.0e-6);
    PINK_NOISE_SLOPE_OFFSET_DB_PER_OCT * octave_offset(ln_frequency, LN_VISUAL_TILT_ANCHOR_HZ)
}

#[inline]
fn raw_db_to_display_db(raw_db: f32, ln_frequency: f32) -> f32 {
    raw_db + visual_tilt_offset_db(ln_frequency)
}

#[inline]
fn display_db_to_raw_db(display_db: f32, ln_frequency: f32) -> f32 {
    display_db - visual_tilt_offset_db(ln_frequency)
}

fn editable_curve_display_offset_db(analyzer_data: &AnalyzerData) -> f32 {
    let (upwards_offset_db, downwards_offset_db) = analyzer_data.curve_offsets_db;
    (upwards_offset_db + downwards_offset_db) * 0.5
}

#[inline]
fn frequency_to_x_t(frequency_hz: f32) -> f32 {
    ln_frequency_to_x_t(frequency_hz.ln())
}

#[inline]
fn ln_frequency_to_x_t(ln_frequency: f32) -> f32 {
    (ln_frequency - LN_FREQ_RANGE_START_HZ) / LN_FREQ_RANGE
}

fn draw_frequency_guide_lines(cx: &mut DrawContext, canvas: &mut Canvas) {
    let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
    let scale_factor = cx.scale_factor();
    let line_width = scale_factor;
    let line_paint =
        vg::Paint::color(theme::analyzer(cx).frequency_guide_line).with_line_width(line_width);

    canvas.scissor(bounds.x, bounds.y, bounds.w, bounds.h);
    for (frequency_hz, _) in FREQUENCY_GUIDES {
        let x_t = frequency_to_x_t(frequency_hz);
        if !(0.0..=1.0).contains(&x_t) {
            continue;
        }

        let x = bounds.x + (bounds.w * x_t);

        let mut path = vg::Path::new();
        path.move_to(x, bounds.y);
        path.line_to(x, bounds.y + bounds.h);
        canvas.stroke_path(&path, &line_paint);
    }
    canvas.reset_scissor();
}

fn draw_frequency_guide_labels(
    cx: &mut DrawContext,
    canvas: &mut Canvas,
    font_id: Option<vg::FontId>,
) {
    let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
    let scale_factor = cx.scale_factor();
    let label_padding = scale_factor * 12.0;
    let label_y = bounds.bottom() + 6.0 * scale_factor;
    let label_paint = vg::Paint::color(theme::analyzer(cx).frequency_guide_label)
        .with_font_size(scale_factor * 11.0)
        .with_text_baseline(vg::Baseline::Top);
    let label_paint = if let Some(font_id) = font_id {
        label_paint.with_font(&[font_id])
    } else {
        label_paint
    };

    canvas.scissor(bounds.x, bounds.y, bounds.w, cx.bounds().h);
    for (frequency_hz, label) in FREQUENCY_GUIDES {
        let x_t = frequency_to_x_t(frequency_hz);
        if !(0.0..=1.0).contains(&x_t) {
            continue;
        }

        let line_x = bounds.x + (bounds.w * x_t);
        let min_label_x = bounds.x + label_padding;
        let max_label_x = bounds.x + bounds.w - label_padding;
        let label_x = if min_label_x <= max_label_x {
            line_x.clamp(min_label_x, max_label_x)
        } else {
            bounds.x + (bounds.w * 0.5)
        };
        let label_paint = label_paint.clone().with_text_align(vg::Align::Center);

        let _ = canvas.fill_text(label_x, label_y, label, &label_paint);
    }
    canvas.reset_scissor();
}

fn point_screen_position(
    bounds: BoundingBox,
    curve: &Curve,
    point: &CurvePoint,
    display_offset_db: f32,
) -> Option<(f32, f32)> {
    if !point.enabled || !point.frequency.is_finite() {
        return None;
    }

    let ln_freq = point
        .frequency
        .clamp(
            THRESHOLD_CURVE_MIN_FREQUENCY_HZ,
            THRESHOLD_CURVE_MAX_FREQUENCY_HZ,
        )
        .ln();
    let x_t = ln_frequency_to_x_t(ln_freq);
    if !(0.0..=1.0).contains(&x_t) {
        return None;
    }

    let y_db = raw_db_to_display_db(curve.evaluate_ln(ln_freq) + display_offset_db, ln_freq);
    let y_t = db_to_unclamped_t(y_db);

    Some((
        bounds.x + (bounds.w * x_t),
        bounds.y + (bounds.h * (1.0 - y_t)),
    ))
}

/// Draw the spectrum analyzer part of the analyzer. These are drawn as vertical bars until the
/// spacing between the bars becomes less the line width, at which point it's drawn as a solid mesh
/// instead.
fn draw_spectrum(
    cx: &mut DrawContext,
    canvas: &mut Canvas,
    analyzer_data: &AnalyzerData,
    nyquist_hz: f32,
    held_peaks: &mut Vec<peak_grab::Peak>,
) {
    let bounds = plot_bounds(cx.bounds(), cx.scale_factor());

    held_peaks.clear();
    let mut bins = [0usize; BARS];
    let mut peaks = [0.0f32; BARS];
    let mut held = [0.0f32; BARS];
    let mut occupied = [false; BARS];
    let eq = super::CurveEditor::eq.get(cx);
    let hold = eq && analyzer_data.capture_frames > 0;
    for i in 1..analyzer_data.num_bins {
        let hz = fft_bin_frequency(i as f32, analyzer_data.num_bins, nyquist_hz);
        let ln = hz.ln();
        let t = ln_frequency_to_x_t(ln);
        if !(0.0..1.0).contains(&t) {
            continue;
        }
        let idx = (t * BARS as f32) as usize;
        let height = |v| {
            db_to_unclamped_t(raw_db_to_display_db(nih_plug::util::gain_to_db(v), ln)).clamp(0., 1.)
        };
        peaks[idx] = peaks[idx].max(height(analyzer_data.envelope_followers[i]));
        if hold {
            let level = height(analyzer_data.peak_hold[i]);
            if level > held[idx] {
                held[idx] = level;
                bins[idx] = i;
            }
        }
        occupied[idx] = true;
    }
    // Interpolate across sparse low-frequency FFT bins without changing the DSP.
    let mut last = 0;
    for i in 0..BARS {
        if occupied[i] {
            for j in last + 1..i {
                let t = (j - last) as f32 / (i - last) as f32;
                peaks[j] = peaks[last] * (1. - t) + peaks[i] * t;
                held[j] = held[last] * (1. - t) + held[i] * t;
            }
            last = i;
        }
    }
    let colors = theme::analyzer(cx);
    let scale = cx.scale_factor();
    let step = bounds.w / BARS as f32;
    let mut bars = vg::Path::new();
    let mut crest = vg::Path::new();
    let mut history = vg::Path::new();
    for i in 0..BARS {
        let x = bounds.x + (i as f32 + 0.5) * step;
        let y = bounds.bottom() - peaks[i] * bounds.h;
        bars.rect(x - 0.31 * step, y, 0.62 * step, bounds.bottom() - y);
        if i == 0 {
            crest.move_to(x, y);
        } else {
            crest.line_to(x, y);
        }
        if hold {
            let py = bounds.bottom() - held[i] * bounds.h;
            if i == 0 {
                history.move_to(x, py);
            } else {
                history.line_to(x, py);
            }
        }
    }
    canvas.scissor(bounds.x, bounds.y, bounds.w, bounds.h);
    canvas.fill_path(
        &bars,
        &vg::Paint::linear_gradient(
            0.,
            bounds.y,
            0.,
            bounds.bottom(),
            colors.spectrum_bars,
            colors.spectrum_mesh_dark,
        ),
    );
    canvas.stroke_path(
        &crest,
        &vg::Paint::color(colors.spectrum_mesh_light).with_line_width(scale),
    );
    if hold {
        peak_grab::collect(held_peaks, bounds, &held, &bins,
            &analyzer_data.peak_hold[..analyzer_data.num_bins], nyquist_hz);
        canvas.stroke_path(
            &history,
            &vg::Paint::color(colors.frequency_guide_label).with_line_width(1.4 * scale),
        );
    }
    canvas.reset_scissor();
}

/// Overlays the threshold curve over the spectrum analyzer. If either the upwards or downwards
/// threshold offsets are non-zero then two curves are drawn.
fn draw_threshold_curve(cx: &mut DrawContext, canvas: &mut Canvas, analyzer_data: &AnalyzerData) {
    let bounds = plot_bounds(cx.bounds(), cx.scale_factor());

    let line_width = cx.scale_factor() * 2.0;
    let downwards_paint =
        vg::Paint::color(theme::analyzer(cx).threshold_downwards).with_line_width(line_width);
    let upwards_paint =
        vg::Paint::color(theme::analyzer(cx).threshold_upwards).with_line_width(line_width);

    // This can be done slightly cleverer but for our purposes drawing line segments that are either
    // 1 pixel apart or that split the curve up into 100 segments (whichever results in the least
    // amount of line segments) should be sufficient
    let curve = Curve::new(&analyzer_data.curve_params);
    let num_points = 100.min(bounds.w.ceil() as usize).max(2);

    draw_threshold_reference_curve(cx, canvas, analyzer_data, &curve, num_points);

    let mut draw_with_offset = |offset_db: f32, paint: vg::Paint| {
        let mut path = vg::Path::new();
        for i in 0..num_points {
            let x_t = i as f32 / (num_points - 1) as f32;
            let ln_freq = LN_FREQ_RANGE_START_HZ + (LN_FREQ_RANGE * x_t);

            // Evaluating the curve results in a value in dB, which must then be mapped to the same
            // scale used in `draw_spectrum()`
            let y_db = raw_db_to_display_db(curve.evaluate_ln(ln_freq) + offset_db, ln_freq);
            let y_t = db_to_unclamped_t(y_db);

            let physical_x_pos = bounds.x + (bounds.w * x_t);
            // This value increases from bottom to top
            let physical_y_pos = bounds.y + (bounds.h * (1.0 - y_t));

            if i == 0 {
                path.move_to(physical_x_pos, physical_y_pos);
            } else {
                path.line_to(physical_x_pos, physical_y_pos);
            }
        }

        // This does a way better job at cutting off the tops and bottoms of the graph than we could do
        // by hand
        canvas.scissor(bounds.x, bounds.y, bounds.w, bounds.h);
        canvas.stroke_path(&path, &paint);
        canvas.reset_scissor();
    };

    let (upwards_offset_db, downwards_offset_db) = analyzer_data.curve_offsets_db;
    draw_with_offset(upwards_offset_db, upwards_paint);
    draw_with_offset(downwards_offset_db, downwards_paint);
    if !super::CurveEditor::eq.get(cx) {
        draw_curve_points(cx, canvas, analyzer_data, &curve);
    }
}

fn draw_threshold_reference_curve(
    cx: &mut DrawContext,
    canvas: &mut Canvas,
    analyzer_data: &AnalyzerData,
    curve: &Curve,
    num_points: usize,
) {
    if num_points < 2 {
        return;
    }

    let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
    let scale_factor = cx.scale_factor();
    let display_offset_db = editable_curve_display_offset_db(analyzer_data);
    let paint = vg::Paint::color(theme::analyzer(cx).threshold_reference)
        .with_line_width(scale_factor * 1.5);
    let dash_len = scale_factor * 7.0;
    let gap_len = scale_factor * 5.0;
    let mut path = vg::Path::new();
    let mut dash_remaining = dash_len;
    let mut drawing_dash = true;

    let mut previous_point = None;
    for i in 0..num_points {
        let x_t = i as f32 / (num_points - 1) as f32;
        let ln_freq = LN_FREQ_RANGE_START_HZ + (LN_FREQ_RANGE * x_t);
        let y_db =
            raw_db_to_display_db(curve.evaluate_base_ln(ln_freq) + display_offset_db, ln_freq);
        let y_t = db_to_unclamped_t(y_db);
        let point = (
            bounds.x + (bounds.w * x_t),
            bounds.y + (bounds.h * (1.0 - y_t)),
        );

        if let Some(previous) = previous_point {
            append_dashed_segment(
                &mut path,
                previous,
                point,
                dash_len,
                gap_len,
                &mut dash_remaining,
                &mut drawing_dash,
            );
        }

        previous_point = Some(point);
    }

    canvas.scissor(bounds.x, bounds.y, bounds.w, bounds.h);
    canvas.stroke_path(&path, &paint);
    canvas.reset_scissor();
}

fn append_dashed_segment(
    path: &mut vg::Path,
    start: (f32, f32),
    end: (f32, f32),
    dash_len: f32,
    gap_len: f32,
    remaining: &mut f32,
    drawing_dash: &mut bool,
) {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let segment_len = ((dx * dx) + (dy * dy)).sqrt();
    if segment_len <= f32::EPSILON {
        return;
    }

    let mut consumed = 0.0;
    while consumed < segment_len {
        let step = (*remaining).min(segment_len - consumed);
        let from_t = consumed / segment_len;
        let to_t = (consumed + step) / segment_len;

        if *drawing_dash {
            path.move_to(start.0 + (dx * from_t), start.1 + (dy * from_t));
            path.line_to(start.0 + (dx * to_t), start.1 + (dy * to_t));
        }

        consumed += step;
        *remaining -= step;
        if *remaining <= f32::EPSILON {
            *drawing_dash = !*drawing_dash;
            *remaining = if *drawing_dash { dash_len } else { gap_len };
        }
    }
}

fn draw_curve_points(
    cx: &mut DrawContext,
    canvas: &mut Canvas,
    analyzer_data: &AnalyzerData,
    curve: &Curve,
) {
    let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
    let radius = cx.scale_factor() * 4.5;
    let stroke_width = cx.scale_factor() * 1.5;
    let display_offset_db = editable_curve_display_offset_db(analyzer_data);
    let fill_paint = vg::Paint::color(theme::analyzer(cx).threshold_point_fill);
    let stroke_paint =
        vg::Paint::color(theme::analyzer(cx).threshold_point_stroke).with_line_width(stroke_width);

    canvas.scissor(bounds.x, bounds.y, bounds.w, bounds.h);
    for point in &analyzer_data.curve_params.points {
        let Some((x, y)) = point_screen_position(bounds, curve, point, display_offset_db) else {
            continue;
        };

        let mut path = vg::Path::new();
        path.circle(x, y, radius);
        canvas.fill_path(&path, &fill_paint);
        canvas.stroke_path(&path, &stroke_paint);
    }
    canvas.reset_scissor();
}

/// Overlays the gain reduction display over the spectrum analyzer.
/// Downwards compression (negative gain_difference_db) is drawn in yellow,
/// upwards expansion (positive gain_difference_db) is drawn in blue.
fn draw_gain_reduction(
    cx: &mut DrawContext,
    canvas: &mut Canvas,
    analyzer_data: &AnalyzerData,
    nyquist_hz: f32,
) {
    let bounds = plot_bounds(cx.bounds(), cx.scale_factor());
    let range = gain_range(cx);

    let downwards_paint = vg::Paint::color(theme::analyzer(cx).gr_downwards).with_anti_alias(false);
    let upwards_paint = vg::Paint::color(theme::analyzer(cx).gr_upwards).with_anti_alias(false);

    let bin_frequency =
        |bin_idx: f32| fft_bin_frequency(bin_idx, analyzer_data.num_bins, nyquist_hz);

    let mut downwards_path = vg::Path::new();
    let mut upwards_path = vg::Path::new();

    for (bin_idx, &gain_db) in analyzer_data
        .gain_difference_db
        .iter()
        .enumerate()
        .take(analyzer_data.num_bins)
    {
        // Avoid drawing tiny slivers for low gain values
        if gain_db.abs() < 0.2 {
            continue;
        }

        // The gain reduction bars are drawn with the width of the bin, centered on the bin's center
        // frequency. The first and the last bin are extended to the edges of the graph because
        // otherwise it looks weird.
        let t_start = if bin_idx == 0 {
            0.0
        } else {
            let gr_start_ln_frequency = bin_frequency(bin_idx as f32 - 0.5).ln();
            (gr_start_ln_frequency - LN_FREQ_RANGE_START_HZ) / LN_FREQ_RANGE
        };
        let t_end = if bin_idx == analyzer_data.num_bins - 1 {
            1.0
        } else {
            let gr_end_ln_frequency = bin_frequency(bin_idx as f32 + 0.5).ln();
            (gr_end_ln_frequency - LN_FREQ_RANGE_START_HZ) / LN_FREQ_RANGE
        };
        if t_end < 0.0 || t_start > 1.0 {
            continue;
        }

        let (t_start, t_end) = (t_start.max(0.0), t_end.min(1.0));

        let t_y = gain_to_y(gain_db, range);

        let path = if gain_db < 0.0 {
            &mut downwards_path
        } else {
            &mut upwards_path
        };

        path.move_to(bounds.x + (bounds.w * t_start), bounds.y + (bounds.h * 0.5));
        path.line_to(bounds.x + (bounds.w * t_end), bounds.y + (bounds.h * 0.5));
        path.line_to(bounds.x + (bounds.w * t_end), bounds.y + (bounds.h * t_y));
        path.line_to(bounds.x + (bounds.w * t_start), bounds.y + (bounds.h * t_y));
        path.close();
    }

    // Use standard alpha blending so the overlay looks correct on dark backgrounds
    canvas
        .global_composite_blend_func(vg::BlendFactor::SrcAlpha, vg::BlendFactor::OneMinusSrcAlpha);
    canvas.scissor(bounds.x, bounds.y, bounds.w, bounds.h);
    canvas.fill_path(&downwards_path, &downwards_paint);
    canvas.fill_path(&upwards_path, &upwards_paint);
    canvas.reset_scissor();
    canvas.global_composite_blend_func(vg::BlendFactor::One, vg::BlendFactor::OneMinusSrcAlpha);
}

/// Real FFT data includes both DC and Nyquist, leaving `num_bins - 1` intervals.
fn fft_bin_frequency(bin_idx: f32, num_bins: usize, nyquist_hz: f32) -> f32 {
    bin_idx * nyquist_hz / num_bins.saturating_sub(1).max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_bin_centers_and_edges_match_sample_rate_and_window_size() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            let nyquist = sample_rate / 2.0;
            let spacing = sample_rate / 2048.0;
            assert_eq!(fft_bin_frequency(0.0, 1025, nyquist), 0.0);
            assert_eq!(fft_bin_frequency(1.0, 1025, nyquist), spacing);
            assert_eq!(fft_bin_frequency(1.5, 1025, nyquist), 1.5 * spacing);
            assert_eq!(fft_bin_frequency(1024.0, 1025, nyquist), nyquist);
            let first_bin_t = (spacing.ln() - LN_FREQ_RANGE_START_HZ) / LN_FREQ_RANGE;
            assert!(first_bin_t > 0.0 && first_bin_t < 1.0);
        }
        assert!((LN_FREQ_RANGE_START_HZ.exp() - 20.0).abs() < 0.00001);
    }

    #[test]
    fn axis_gutter_scales_and_excludes_plot_interaction() {
        for scale in [0.75, 1.0, 1.25, 1.5, 2.0] {
            let full = BoundingBox {
                x: 100.0 * scale,
                y: 20.0 * scale,
                w: 666.0 * scale,
                h: 560.0 * scale,
            };
            let plot = plot_bounds(full, scale);
            assert!((full.right() - plot.right() - 48.0 * scale).abs() < 0.001);
            assert_eq!(plot.h, full.h - 26. * scale);
            assert!((plot.x - full.x - THRESHOLD_STRIP_WIDTH * scale).abs() < 0.001);
            assert!(!inside_plot(plot, plot.x - scale, plot.y + scale));
            assert!(inside_plot(plot, plot.right() - scale, plot.y + scale));
            assert!(!inside_plot(plot, plot.right(), plot.y + scale));
            assert!(!inside_plot(plot, full.right() - scale, plot.y + scale));
        }
        let empty = plot_bounds(
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 20.0,
                h: 100.0,
            },
            1.0,
        );
        assert_eq!(empty.w, 0.0);
        assert!(!inside_plot(empty, 0.0, 50.0));
    }

    #[test]
    fn pink_noise_slope_displays_flat_around_one_khz() {
        for (hz, raw) in [
            (250.0_f32, -12.0),
            (1_000.0, -18.0),
            (2_000.0, -21.0),
            (4_000.0, -24.0),
        ] {
            let display = raw_db_to_display_db(raw, hz.ln());
            assert!((display + 18.0).abs() < 1e-5);
            assert!((display_db_to_raw_db(-18.0, hz.ln()) - raw).abs() < 1e-5);
        }
    }

    #[test]
    fn raw_flat_line_displays_as_rising_tilt() {
        let low_display_db = raw_db_to_display_db(-18.0, 100.0f32.ln());
        let high_display_db = raw_db_to_display_db(-18.0, 10_000.0f32.ln());

        assert!(high_display_db > low_display_db);
    }

    #[test]
    fn display_to_raw_mapping_inverts_visual_tilt() {
        let ln_freq = 4_200.0f32.ln();
        let raw_db = -24.0;
        let display_db = raw_db_to_display_db(raw_db, ln_freq);

        assert!((display_db_to_raw_db(display_db, ln_freq) - raw_db).abs() < 1.0e-6);
    }
}
