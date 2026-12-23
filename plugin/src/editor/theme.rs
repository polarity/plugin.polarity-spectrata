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

//! Analyzer colors derived from the same editor-local palette as the CSS.
use super::{
    palette::{Palette, Rgb},
    settings::Settings,
};
use nih_plug_vizia::vizia::{prelude::*, vg};

pub struct AnalyzerColors {
    pub background: vg::Color,
    pub axis_background: vg::Color,
    pub spectrum_bars: vg::Color,
    pub spectrum_mesh_light: vg::Color,
    pub spectrum_mesh_dark: vg::Color,
    pub frequency_guide_line: vg::Color,
    pub frequency_guide_label: vg::Color,
    pub gain_zero_line: vg::Color,
    pub gr_downwards: vg::Color,
    pub gr_upwards: vg::Color,
    pub threshold_reference: vg::Color,
    pub threshold_downwards: vg::Color,
    pub threshold_upwards: vg::Color,
    pub threshold_point_fill: vg::Color,
    pub threshold_point_stroke: vg::Color,
}
pub fn analyzer(cx: &DrawContext) -> AnalyzerColors {
    let p = cx
        .data::<Settings>()
        .map(|s| s.visible)
        .unwrap_or_else(Palette::default);
    let alpha = |c: Rgb, a| {
        vg::Color::rgbaf(
            c.0 as f32 / 255.0,
            c.1 as f32 / 255.0,
            c.2 as f32 / 255.0,
            a,
        )
    };
    AnalyzerColors {
        background: alpha(p.background.mix(Rgb(0, 9, 6), 0.72), 1.0),
        axis_background: alpha(p.background.mix(Rgb(0, 9, 6), 0.72), 1.0),
        spectrum_bars: alpha(p.graph_signal, 0.85),
        spectrum_mesh_light: alpha(p.graph_signal.mix(Rgb(255, 255, 255), 0.28), 0.9),
        spectrum_mesh_dark: alpha(p.graph_signal, 0.32),
        frequency_guide_line: alpha(p.text, 0.16),
        frequency_guide_label: alpha(p.text, 0.55),
        gain_zero_line: alpha(p.text, 0.30),
        gr_downwards: alpha(p.secondary, 0.65),
        gr_upwards: alpha(p.primary, 0.65),
        threshold_reference: alpha(p.text, 0.42),
        threshold_downwards: alpha(p.secondary, 0.9),
        threshold_upwards: alpha(p.primary, 0.9),
        threshold_point_fill: alpha(p.background, 1.0),
        threshold_point_stroke: alpha(p.secondary.mix(Rgb(245, 255, 110), 0.66), 1.0),
    }
}
