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
use nih_plug::prelude::*;
use nih_plug_vizia::vizia::prelude::*;
use nih_plug_vizia::widgets::*;
use nih_plug_vizia::{assets, create_vizia_editor, ViziaState, ViziaTheming};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use self::analyzer::Analyzer;
use self::export_ir_button::ExportIrButton;
use self::match_button::MatchButton;
use self::match_curve_button::{ClearCurveButton, MatchCurveButton};
use crate::analyzer::AnalyzerData;
use crate::compressor_bank::ThresholdMode;
use crate::curve_preset::{
    delete_user_preset, load_curve_presets, save_user_preset_to_path, user_preset_dir, CurvePreset,
    CurvePresetEntry, CurvePresetSource,
};
use crate::frozen_ir::FrozenIrData;
use crate::match_curve::{MatchCurveFit, MatchCurveRuntime};
use crate::match_level::{MatchResult, MatchRuntime};
use crate::{SpectralCompressor, SpectralCompressorParams};
use nih_plug_vizia::vizia::events::TimedEventHandle;
use std::time::{Duration as MatchDuration, Instant as MatchInstant};

mod analyzer;
mod bands;
mod display;
mod export_ir_button;
mod layout;
mod match_button;
mod match_curve_button;
mod mix_knob;
mod palette;
mod settings;
mod strip_slider;
mod studio;
mod tempo_controls;
pub mod theme;
mod theme_service;

/// The entire GUI's width, in logical pixels.
const GUI_WIDTH: u32 = 1360;
/// The entire GUI's height, in logical pixels.
const GUI_HEIGHT: u32 = 736;

// All GUI colors are defined in `editor::theme`.

#[derive(Clone, Lens)]
/// Editor state passed into the vizia views. This bundles the parameter tree and the
/// shared runtime handles the custom widgets need to talk to the audio thread.
pub(crate) struct Data {
    pub(crate) params: Arc<SpectralCompressorParams>,
    /// Display labels for the threshold mode pick list.
    pub(crate) mode_options: Vec<String>,

    /// Request/result handoff for the editor-triggered output gain match.
    pub(crate) match_runtime: Arc<MatchRuntime>,
    /// Request/result handoff for the editor-triggered threshold curve match.
    pub(crate) match_curve_runtime: Arc<MatchCurveRuntime>,

    pub(crate) analyzer_data: Arc<AtomicRefCell<triple_buffer::Output<AnalyzerData>>>,
    pub(crate) frozen_ir_data: Arc<AtomicRefCell<triple_buffer::Output<FrozenIrData>>>,
    /// Used by the analyzer to determine which FFT bins belong to which frequencies.
    pub(crate) sample_rate: Arc<AtomicF32>,
    pub(crate) host_tempo: Arc<AtomicF32>,
}

impl Model for Data {}

#[derive(Lens)]
/// Editor-local state for the status label and the export button's enabled flag.
struct ExportUiModel {
    can_export: bool,
    export_timer: Option<TimedEventHandle>,
    status_text: String,
    selected_curve_preset_index: usize,
    can_delete_curve_preset: bool,
    curve_preset_options: Vec<String>,
    curve_preset_entries: Vec<CurvePresetEntry>,
    curve_learning: bool,
    curve_session: u64,
    curve_revision: u64,
    curve_has_fit: bool,
    curve_configuration: (f32, i32),
    curve_timer: Option<TimedEventHandle>,
    match_curve_runtime: Arc<MatchCurveRuntime>,
    frozen_ir_data: Arc<AtomicRefCell<triple_buffer::Output<FrozenIrData>>>,
    params: Arc<SpectralCompressorParams>,
    gui_context: Arc<dyn GuiContext>,
}

impl Drop for ExportUiModel {
    fn drop(&mut self) {
        if self.curve_learning {
            self.match_curve_runtime.stop(self.curve_session);
            self.curve_parameter_gestures(false);
        }
    }
}

impl ExportUiModel {
    fn build(
        cx: &mut Context,
        frozen_ir_data: Arc<AtomicRefCell<triple_buffer::Output<FrozenIrData>>>,
        params: Arc<SpectralCompressorParams>,
        gui_context: Arc<dyn GuiContext>,
        match_curve_runtime: Arc<MatchCurveRuntime>,
    ) {
        let can_export = Self::read_can_export(&frozen_ir_data);
        let loaded_presets = load_curve_presets();
        for warning in &loaded_presets.warnings {
            nih_log!("Could not load curve preset: {warning}");
        }
        let curve_preset_options = curve_preset_options(&loaded_presets.entries);

        Self {
            can_export,
            export_timer: None,
            status_text: String::new(),
            selected_curve_preset_index: 0,
            can_delete_curve_preset: false,
            curve_preset_options,
            curve_preset_entries: loaded_presets.entries,
            curve_learning: false,
            curve_session: 0,
            curve_revision: 0,
            curve_has_fit: false,
            curve_configuration: (0.0, 0),
            curve_timer: None,
            match_curve_runtime,
            frozen_ir_data,
            params,
            gui_context,
        }
        .build(cx);
    }

    fn read_can_export(
        frozen_ir_data: &Arc<AtomicRefCell<triple_buffer::Output<FrozenIrData>>>,
    ) -> bool {
        if let Ok(mut frozen_ir_data) = frozen_ir_data.try_borrow_mut() {
            frozen_ir_data.read().valid
        } else {
            false
        }
    }

    fn refresh_export_availability(&mut self) {
        self.can_export = Self::read_can_export(&self.frozen_ir_data);
    }

    fn wait_for_frozen_snapshot(&mut self, cx: &mut EventContext) {
        self.refresh_export_availability();
        let waiting = self.params.global.compressor_freeze.value() && !self.can_export;
        if waiting && self.export_timer.is_none() {
            self.export_timer = Some(cx.schedule_emit(
                FrozenSnapshotReady,
                MatchInstant::now() + MatchDuration::from_millis(250),
            ));
        } else if self.can_export {
            if let Some(timer) = self.export_timer.take() {
                cx.cancel_scheduled(timer);
            }
        }
    }
}

#[derive(Debug)]
struct FrozenSnapshotReady;

enum CurvePresetEvent {
    Apply(usize),
    SaveRequested,
    SaveDialogFinished(Option<PathBuf>),
    DeleteSelected,
}

#[derive(Clone, Copy)]
enum CurvePresetButtonAction {
    SaveRequested,
    DeleteSelected,
}

struct CurvePresetButton {
    action: CurvePresetButtonAction,
}

impl CurvePresetButton {
    fn new<T>(
        cx: &mut Context,
        action: CurvePresetButtonAction,
        label: impl Res<T> + Clone,
    ) -> Handle<'_, Self>
    where
        T: ToString,
    {
        Self { action }
            .build(cx, |cx| {
                Label::new(cx, label).hoverable(false);
            })
            .class("editor-mode")
    }
}

impl View for CurvePresetButton {
    fn element(&self) -> Option<&'static str> {
        Some("param-button")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event, meta| match window_event {
            WindowEvent::MouseDown(MouseButton::Left)
            | WindowEvent::MouseDoubleClick(MouseButton::Left)
            | WindowEvent::MouseTripleClick(MouseButton::Left) => {
                meta.consume();
                if cx.is_disabled() {
                    return;
                }

                match self.action {
                    CurvePresetButtonAction::SaveRequested => {
                        cx.emit(layout::ChromeEvent::CloseMenus);
                        cx.emit(CurvePresetEvent::SaveRequested)
                    }
                    CurvePresetButtonAction::DeleteSelected => {
                        cx.emit(layout::ChromeEvent::ConfirmDelete)
                    }
                }
            }
            _ => {}
        });
    }
}

impl Model for ExportUiModel {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &FrozenSnapshotReady, _| {
            self.export_timer = None;
            self.wait_for_frozen_snapshot(cx);
        });
        event.map(|_: &studio::Normalize, _| {
            let p = &self.params;
            let g = &p.global;
            self.status_text = match studio::normalize(p) {
                Ok(value) => {
                    let setter = ParamSetter::new(self.gui_context.as_ref());
                    setter.begin_set_parameter(&g.output_gain);
                    setter.set_parameter(&g.output_gain, value);
                    setter.end_set_parameter(&g.output_gain);
                    p.readings
                        .reset
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                    cx.emit(RawParamEvent::ParametersChanged);
                    format!("Normalized to {:.1} LUFS-S", g.target.value())
                }
                Err(reason) => reason.into(),
            };
        });
        // Events from the match poll thread arrive here as `MatchEvent::Result`.
        event.map(
            |match_event: &match_button::MatchEvent, _meta| match match_event {
                match_button::MatchEvent::Started => {
                    self.status_text = String::from("Matching...");
                }
                match_button::MatchEvent::Result(result) => {
                    match result {
                        MatchResult::Matched(_) if self.params.global.automatic.value() => {
                            self.status_text =
                                String::from("Manual match cancelled while AUTO is active.");
                        }
                        MatchResult::Matched(output_gain) => {
                            let output_gain = *output_gain;
                            let setter = ParamSetter::new(self.gui_context.as_ref());
                            setter.begin_set_parameter(&self.params.global.output_gain);
                            setter.set_parameter(&self.params.global.output_gain, output_gain);
                            setter.end_set_parameter(&self.params.global.output_gain);
                            cx.emit(RawParamEvent::ParametersChanged);

                            let output_gain_db = nih_plug::prelude::util::gain_to_db(output_gain);
                            self.status_text = format!("Matched {output_gain_db:+.2} dB");
                        }
                        MatchResult::Failed => {
                            self.status_text = String::from("Match failed: signal too quiet.");
                        }
                    }

                    self.refresh_export_availability();
                }
            },
        );

        event.map(
            |match_curve_event: &match_curve_button::MatchCurveEvent, _meta| match match_curve_event
            {
                match_curve_button::MatchCurveEvent::Toggle => {
                    if self.curve_learning {
                        self.finish_curve_learning(cx, true);
                    } else {
                        self.curve_session = self.match_curve_runtime.start();
                        self.curve_learning = true;
                        self.curve_revision = 0;
                        self.curve_has_fit = false;
                        self.curve_configuration = self.learning_configuration();
                        self.curve_parameter_gestures(true);
                        self.refresh_curve_preset_delete_enabled();
                        self.status_text = String::from("Learning curve \u{b7} 0.0 s");
                        self.schedule_curve_tick(cx);
                    }
                }
                match_curve_button::MatchCurveEvent::Tick(session) => {
                    if !self.curve_learning || *session != self.curve_session {
                        return;
                    }
                    self.curve_timer = None;
                    if self.match_curve_runtime.session() != self.curve_session
                        || self.learning_configuration() != self.curve_configuration
                    {
                        self.finish_curve_learning(cx, false);
                    } else {
                        self.update_learned_curve(cx);
                        self.schedule_curve_tick(cx);
                    }
                }
                match_curve_button::MatchCurveEvent::ClearRequested => {
                    self.finish_curve_learning(cx, false);
                    self.clear_match_curve();
                    cx.emit(RawParamEvent::ParametersChanged);
                    self.selected_curve_preset_index = 0;
                    self.refresh_curve_preset_delete_enabled();
                    self.status_text = String::from("Curve cleared");
                    self.refresh_export_availability();
                }
            },
        );

        event.map(|curve_preset_event: &CurvePresetEvent, _meta| {
            if self.curve_learning {
                return;
            }
            match curve_preset_event {
                CurvePresetEvent::Apply(index) => {
                    if *index == 0 {
                        return;
                    }

                    if let Some(entry) = self.curve_preset_entries.get(index - 1) {
                        let preset = entry.preset.clone();
                        let source = entry.source;
                        self.apply_curve_preset(preset.clone(), source);
                        self.selected_curve_preset_index = *index;
                        self.refresh_curve_preset_delete_enabled();
                        cx.emit(RawParamEvent::ParametersChanged);
                        self.status_text = format!("Applied: {}", preset.name);
                        self.refresh_export_availability();
                    }
                }
                CurvePresetEvent::SaveRequested => {
                    let Some(dir) = user_preset_dir() else {
                        self.status_text = String::from("Could not find preset folder");
                        return;
                    };

                    self.status_text = String::from("Choose preset name...");
                    cx.spawn(move |proxy| {
                        let path = prompt_for_curve_preset_path(&dir);
                        let _ = proxy.emit(CurvePresetEvent::SaveDialogFinished(path));
                    });
                }
                CurvePresetEvent::SaveDialogFinished(path) => {
                    let Some(path) = path else {
                        self.status_text = String::new();
                        return;
                    };

                    let preset = self.current_curve_preset();
                    match save_user_preset_to_path(path, preset) {
                        Ok(entry) => {
                            self.upsert_user_preset(entry);
                            self.curve_preset_options =
                                curve_preset_options(&self.curve_preset_entries);
                            self.refresh_curve_preset_delete_enabled();
                            let name = self
                                .selected_curve_preset_name()
                                .unwrap_or_else(|| String::from("Preset"));
                            self.status_text = format!("Saved preset: {name}");
                        }
                        Err(err) => {
                            self.selected_curve_preset_index = 0;
                            self.refresh_curve_preset_delete_enabled();
                            self.status_text = format!("Save failed: {err}");
                        }
                    }
                }
                CurvePresetEvent::DeleteSelected => {
                    let Some(entry) = self.selected_user_curve_preset_entry().cloned() else {
                        self.status_text = String::from("Select a user preset to delete");
                        return;
                    };

                    match delete_user_preset(&entry) {
                        Ok(()) => {
                            let name = entry.preset.name;
                            self.curve_preset_entries.retain(|existing| {
                                existing.source != CurvePresetSource::User
                                    || existing.preset.name != name
                            });
                            self.curve_preset_options =
                                curve_preset_options(&self.curve_preset_entries);
                            self.selected_curve_preset_index = 0;
                            self.refresh_curve_preset_delete_enabled();
                            self.status_text = format!("Deleted preset: {name}");
                        }
                        Err(err) => {
                            self.status_text = format!("Delete failed: {err}");
                        }
                    }
                }
            }
        });

        // Keep export state in sync when parameters are changed from the UI/host.
        event.map(|param_event: &RawParamEvent, _meta| {
            if self.curve_learning && self.learning_configuration() != self.curve_configuration {
                self.finish_curve_learning(cx, false);
            }
            self.wait_for_frozen_snapshot(cx);
            // The host can apply this UI request after the current event pass.
            // Recheck once even if the parameter still reports its previous value.
            if matches!(param_event, RawParamEvent::SetParameterNormalized(param, _)
                if *param == self.params.global.compressor_freeze.as_ptr())
                && self.export_timer.is_none()
            {
                self.export_timer = Some(cx.schedule_emit(
                    FrozenSnapshotReady,
                    MatchInstant::now() + MatchDuration::from_millis(250),
                ));
            }
        });
    }
}

#[cfg(feature = "hot-reload")]
enum HotReloadEvent {
    CssChanged,
}

#[cfg(feature = "hot-reload")]
struct HotReloadModel {
    _watcher: Option<notify::RecommendedWatcher>,
}

#[cfg(feature = "hot-reload")]
impl HotReloadModel {
    fn build(cx: &mut Context, css_path: PathBuf) {
        use notify::Watcher;
        let mut proxy = cx.get_proxy();
        let file_name = css_path.file_name().unwrap().to_owned();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event {
                if !matches!(event.kind, notify::EventKind::Access(_))
                    && event
                        .paths
                        .iter()
                        .any(|path| path.file_name() == Some(file_name.as_os_str()))
                {
                    let _ = proxy.emit(HotReloadEvent::CssChanged);
                }
            }
        })
        .and_then(|mut watcher| {
            watcher.watch(
                css_path.parent().unwrap(),
                notify::RecursiveMode::NonRecursive,
            )?;
            Ok(watcher)
        });
        let watcher = match watcher {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                nih_error!("Could not watch theme.css: {error}");
                None
            }
        };
        Self { _watcher: watcher }.build(cx);
    }
}

#[cfg(feature = "hot-reload")]
impl Model for HotReloadModel {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(
            |hot_reload_event: &HotReloadEvent, _meta| match hot_reload_event {
                HotReloadEvent::CssChanged => {
                    if let Err(err) = cx.reload_styles() {
                        nih_error!("[hot-reload] Could not reload CSS: {err:?}");
                    } else {
                        nih_log!("[hot-reload] Reloaded CSS");
                    }
                }
            },
        );
    }
}

impl ExportUiModel {
    fn learning_configuration(&self) -> (f32, i32) {
        (
            self.params.threshold.mode.unmodulated_normalized_value(),
            self.params.global.window_size_order.value(),
        )
    }

    fn schedule_curve_tick(&mut self, cx: &mut EventContext) {
        self.curve_timer = Some(cx.schedule_emit(
            match_curve_button::MatchCurveEvent::Tick(self.curve_session),
            MatchInstant::now() + MatchDuration::from_millis(100),
        ));
    }

    fn curve_parameter_gestures(&self, begin: bool) {
        let setter = ParamSetter::new(self.gui_context.as_ref());
        let threshold = &self.params.threshold;
        macro_rules! gesture {
            ($p:expr) => {
                if begin {
                    setter.begin_set_parameter($p);
                } else {
                    setter.end_set_parameter($p);
                }
            };
        }
        gesture!(&threshold.threshold_db);
        gesture!(&threshold.curve_curve);
        for point in &threshold.curve_points {
            gesture!(&point.enabled);
            gesture!(&point.frequency);
            gesture!(&point.offset_db);
        }
    }

    fn update_learned_curve(&mut self, cx: &mut EventContext) {
        if let Some(snapshot) = self.match_curve_runtime.latest(self.curve_session) {
            if snapshot.revision <= self.curve_revision {
                return;
            }
            self.curve_revision = snapshot.revision;
            self.status_text = format!("Learning curve \u{b7} {:.1} s", snapshot.seconds);
            if let Some(fit) = snapshot.fit {
                self.apply_match_curve(fit);
                self.curve_has_fit = true;
                self.selected_curve_preset_index = 0;
                self.refresh_curve_preset_delete_enabled();
                cx.emit(RawParamEvent::ParametersChanged);
            }
        }
    }

    fn finish_curve_learning(&mut self, cx: &mut EventContext, take_latest: bool) {
        if !self.curve_learning {
            return;
        }
        // Freeze the producer before consuming its last complete snapshot. This
        // works even when the host is suspended and no audio callback follows.
        let was_active = self.match_curve_runtime.session() == self.curve_session;
        self.match_curve_runtime.stop(self.curve_session);
        if take_latest && was_active {
            self.update_learned_curve(cx);
        }
        if let Some(timer) = self.curve_timer.take() {
            cx.cancel_scheduled(timer);
        }
        self.curve_parameter_gestures(false);
        self.curve_learning = false;
        self.refresh_curve_preset_delete_enabled();
        self.status_text = if self.curve_has_fit {
            String::from("Curve matched")
        } else {
            String::from("Match curve failed: no valid signal.")
        };
        self.refresh_export_availability();
    }

    fn current_curve_preset(&self) -> CurvePreset {
        let threshold = &self.params.threshold;

        CurvePreset {
            name: String::new(),
            threshold_db: threshold.threshold_db.value(),
            center_frequency: threshold.center_frequency.value(),
            curve_slope: threshold.curve_slope.value(),
            curve_curve: threshold.curve_curve.value(),
            points: std::array::from_fn(|index| threshold.curve_points[index].curve_point()),
        }
    }

    fn selected_curve_preset_entry(&self) -> Option<&CurvePresetEntry> {
        self.selected_curve_preset_index
            .checked_sub(1)
            .and_then(|index| self.curve_preset_entries.get(index))
    }

    fn selected_user_curve_preset_entry(&self) -> Option<&CurvePresetEntry> {
        self.selected_curve_preset_entry()
            .filter(|entry| entry.source == CurvePresetSource::User)
    }

    fn selected_curve_preset_name(&self) -> Option<String> {
        self.selected_curve_preset_entry()
            .map(|entry| entry.preset.name.clone())
    }

    fn refresh_curve_preset_delete_enabled(&mut self) {
        self.can_delete_curve_preset = !self.curve_learning
            && self
                .selected_curve_preset_entry()
                .is_some_and(|entry| entry.source == CurvePresetSource::User);
    }

    fn upsert_user_preset(&mut self, entry: CurvePresetEntry) {
        let name = entry.preset.name.clone();
        self.curve_preset_entries.retain(|existing| {
            existing.source != CurvePresetSource::User || existing.preset.name != name
        });
        self.curve_preset_entries.push(entry);

        let built_in_count = self
            .curve_preset_entries
            .iter()
            .filter(|entry| entry.source == CurvePresetSource::BuiltIn)
            .count();
        self.curve_preset_entries[built_in_count..]
            .sort_by(|left, right| left.preset.name.cmp(&right.preset.name));

        self.selected_curve_preset_index = self
            .curve_preset_entries
            .iter()
            .position(|entry| entry.source == CurvePresetSource::User && entry.preset.name == name)
            .map(|index| index + 1)
            .unwrap_or(0);
    }

    fn apply_curve_preset(&self, preset: CurvePreset, source: CurvePresetSource) {
        let setter = ParamSetter::new(self.gui_context.as_ref());
        let threshold = &self.params.threshold;

        if source.applies_anchor_parameters() {
            setter.begin_set_parameter(&threshold.threshold_db);
            setter.set_parameter(&threshold.threshold_db, preset.threshold_db);
            setter.end_set_parameter(&threshold.threshold_db);

            setter.begin_set_parameter(&threshold.center_frequency);
            setter.set_parameter(&threshold.center_frequency, preset.center_frequency);
            setter.end_set_parameter(&threshold.center_frequency);

            setter.begin_set_parameter(&threshold.curve_slope);
            setter.set_parameter(&threshold.curve_slope, preset.curve_slope);
            setter.end_set_parameter(&threshold.curve_slope);
        }

        setter.begin_set_parameter(&threshold.curve_curve);
        setter.set_parameter(&threshold.curve_curve, preset.curve_curve);
        setter.end_set_parameter(&threshold.curve_curve);

        for (point_params, point) in threshold.curve_points.iter().zip(preset.points) {
            setter.begin_set_parameter(&point_params.enabled);
            setter.set_parameter(&point_params.enabled, point.enabled);
            setter.end_set_parameter(&point_params.enabled);

            setter.begin_set_parameter(&point_params.frequency);
            setter.set_parameter(&point_params.frequency, point.frequency);
            setter.end_set_parameter(&point_params.frequency);

            setter.begin_set_parameter(&point_params.offset_db);
            setter.set_parameter(&point_params.offset_db, point.offset_db);
            setter.end_set_parameter(&point_params.offset_db);
        }
    }

    fn apply_match_curve(&self, fit: MatchCurveFit) {
        let setter = ParamSetter::new(self.gui_context.as_ref());
        let threshold = &self.params.threshold;

        setter.set_parameter(&threshold.threshold_db, fit.intercept);

        setter.set_parameter(&threshold.curve_curve, fit.curve);

        for (point_params, point) in threshold.curve_points.iter().zip(fit.points) {
            setter.set_parameter(&point_params.enabled, point.enabled);

            setter.set_parameter(&point_params.frequency, point.frequency);

            setter.set_parameter(&point_params.offset_db, point.offset_db);
        }
    }

    fn clear_match_curve(&self) {
        let setter = ParamSetter::new(self.gui_context.as_ref());
        let threshold = &self.params.threshold;

        setter.begin_set_parameter(&threshold.threshold_db);
        setter.set_parameter(&threshold.threshold_db, -12.0);
        setter.end_set_parameter(&threshold.threshold_db);

        setter.begin_set_parameter(&threshold.center_frequency);
        setter.set_parameter(&threshold.center_frequency, 1_000.0);
        setter.end_set_parameter(&threshold.center_frequency);

        setter.begin_set_parameter(&threshold.curve_slope);
        setter.set_parameter(&threshold.curve_slope, 0.0);
        setter.end_set_parameter(&threshold.curve_slope);

        setter.begin_set_parameter(&threshold.curve_curve);
        setter.set_parameter(&threshold.curve_curve, 0.0);
        setter.end_set_parameter(&threshold.curve_curve);

        for point_params in &threshold.curve_points {
            setter.begin_set_parameter(&point_params.enabled);
            setter.set_parameter(&point_params.enabled, false);
            setter.end_set_parameter(&point_params.enabled);

            setter.begin_set_parameter(&point_params.frequency);
            setter.set_parameter(&point_params.frequency, 1_000.0);
            setter.end_set_parameter(&point_params.frequency);

            setter.begin_set_parameter(&point_params.offset_db);
            setter.set_parameter(&point_params.offset_db, 0.0);
            setter.end_set_parameter(&point_params.offset_db);
        }
    }
}

/// Creates the default persisted editor window state.
pub(crate) fn default_state() -> Arc<ViziaState> {
    ViziaState::new(move || (GUI_WIDTH, GUI_HEIGHT))
}

pub(crate) fn create(editor_state: Arc<ViziaState>, editor_data: Data) -> Option<Box<dyn Editor>> {
    create_vizia_editor(
        editor_state,
        ViziaTheming::Custom,
        move |cx, gui_context| {
            assets::register_noto_sans_light(cx);
            cx.add_font_mem(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"));
            cx.add_font_mem(include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf"));
            cx.set_default_font(&["JetBrains Mono"]);

            settings::Settings::build_model(cx);
            #[cfg(feature = "hot-reload")]
            HotReloadModel::build(
                cx,
                PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src/editor/theme.css")),
            );

            editor_data
                .params
                .readings
                .capture
                .store(false, std::sync::atomic::Ordering::Relaxed);
            editor_data
                .params
                .readings
                .clear_capture
                .store(true, std::sync::atomic::Ordering::Relaxed);
            editor_data.clone().build(cx);
            tempo_controls::TempoModel::new(cx, &editor_data, gui_context.clone());
            ExportUiModel::build(
                cx,
                editor_data.frozen_ir_data.clone(),
                editor_data.params.clone(),
                gui_context,
                editor_data.match_curve_runtime.clone(),
            );

            layout::build(cx);
        },
    )
}

fn open_plugin_url() {
    let url = SpectralCompressor::URL;
    if url.is_empty() {
        return;
    }
    // ShellExecuteW can block or reenter a host GUI thread; preserve the existing worker path.
    std::thread::spawn(move || {
        let result = open::that(url);
        if cfg!(debug_assertions) && result.is_err() {
            nih_debug_assert_failure!("Failed to open web browser: {:?}", result);
        }
    });
}

#[derive(Lens)]
struct CurveEditor {
    eq: bool,
    band: usize,
    capture: bool,
}
#[derive(Clone, Copy)]
struct EditEq(bool);
impl Model for CurveEditor {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|event: &bands::SelectBand, _| {
            self.band = event.0;
            cx.needs_redraw();
        });
        event.map(|_: &bands::Capture, _| {
            self.capture = !self.capture;
            Data::params
                .get(cx)
                .readings
                .capture
                .store(self.capture, std::sync::atomic::Ordering::Relaxed);
        });
        event.map(|event: &EditEq, _| {
            self.eq = event.0;
            cx.needs_redraw();
        });
    }
}

/// Shared analyzer and toolbar above the active deck.
fn analyzer_column(cx: &mut Context) {
    VStack::new(cx, |cx| {
        layout::analyzer_toolbar(cx);
        VStack::new(cx, |cx| {
            studio::legend(cx);
            Analyzer::new(cx, Data::analyzer_data, Data::sample_rate, Data::params);
        })
        .class("glass");
    })
    .class("analyzer-panel")
    .width(Stretch(1.0));
}

fn curve_editor_toolbar(cx: &mut Context) {
    layout::help(HStack::new(cx, |cx| {
        Button::new(
            cx,
            |cx| cx.emit(EditEq(false)),
            |cx| Label::new(cx, "Threshold"),
        )
        .class("header-btn")
        .class("curve-edit-tab")
        .width(Pixels(112.)).checked(CurveEditor::eq.map(|eq| !eq));
        Button::new(cx, |cx| cx.emit(EditEq(true)), |cx| Label::new(cx, "EQ"))
            .class("header-btn")
            .class("curve-edit-tab")
            .class("eq-tab").width(Pixels(64.)).checked(CurveEditor::eq);
    })
    .class("curve-editor-toolbar"), "Choose Threshold or EQ editing. Click the graph to add a node; right-click a node to remove it. In EQ mode, use the wheel over a node to adjust Q. Both layers stay audible.");
}

fn curve_preset_options(entries: &[CurvePresetEntry]) -> Vec<String> {
    let mut options = Vec::with_capacity(entries.len() + 1);
    options.push(String::from("Preset..."));
    options.extend(entries.iter().map(|entry| entry.preset.name.clone()));
    options
}

fn curve_preset_picklist(cx: &mut Context) {
    PickList::new(
        cx,
        ExportUiModel::curve_preset_options,
        ExportUiModel::selected_curve_preset_index,
        true,
    )
    .class("curve-preset-picklist")
    .disabled(ExportUiModel::curve_learning)
    .on_select(|cx, index| {
        if index == 0 {
            return;
        }

        cx.emit(CurvePresetEvent::Apply(index));
    });
}

fn prompt_for_curve_preset_path(dir: &Path) -> Option<PathBuf> {
    if let Err(err) = std::fs::create_dir_all(dir) {
        nih_log!(
            "Could not create curve preset folder {}: {err}",
            dir.display()
        );
        return None;
    }

    rfd::FileDialog::new()
        .add_filter("Curve Preset", &["json"])
        .set_directory(dir)
        .set_file_name("curve-preset.json")
        .save_file()
}

/// Direct mode selection, retaining the enum's host automation contract.
fn mode_picklist(cx: &mut Context) {
    HStack::new(cx, |cx| {
        for (index, label) in ["Pink Noise", "SC Matching", "SC Compression"]
            .into_iter()
            .enumerate()
        {
            let params = Data::params.get(cx);
            Button::new(
                cx,
                move |cx| {
                    if params.threshold.mode.value().to_index() == index {
                        return;
                    }
                    let param = params.threshold.mode.as_ptr();
                    let normalized = params
                        .threshold
                        .mode
                        .preview_normalized(ThresholdMode::from_index(index));
                    cx.emit(RawParamEvent::BeginSetParameter(param));
                    cx.emit(RawParamEvent::SetParameterNormalized(param, normalized));
                    cx.emit(RawParamEvent::EndSetParameter(param));
                },
                move |cx| Label::new(cx, label),
            )
            .class("mode-option")
            .name(Data::mode_options.map(move |options| options[index].clone()))
            .checked(Data::params.map(move |p| p.threshold.mode.value().to_index() == index));
        }
    })
    .class("mode-selector");
}

#[cfg(test)]
mod curve_learning_tests {
    use super::*;
    use crate::match_curve::MatchCurveSnapshot;
    use std::collections::HashSet;
    use std::sync::Mutex;

    #[derive(Default)]
    struct GestureLog {
        open: HashSet<ParamPtr>,
        begins: usize,
        ends: usize,
        values: Vec<(ParamPtr, f32)>,
    }

    #[derive(Default)]
    struct TestHost(Mutex<GestureLog>);

    impl GuiContext for TestHost {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Clap
        }
        fn request_resize(&self) -> bool {
            true
        }
        unsafe fn raw_begin_set_parameter(&self, param: ParamPtr) {
            let mut log = self.0.lock().unwrap();
            assert!(log.open.insert(param), "nested host gesture");
            log.begins += 1;
        }
        unsafe fn raw_set_parameter_normalized(&self, param: ParamPtr, normalized: f32) {
            let mut log = self.0.lock().unwrap();
            assert!(log.open.contains(&param), "value outside a host gesture");
            assert!((0.0..=1.0).contains(&normalized));
            log.values.push((param, normalized));
        }
        unsafe fn raw_end_set_parameter(&self, param: ParamPtr) {
            let mut log = self.0.lock().unwrap();
            assert!(log.open.remove(&param), "unbalanced host gesture");
            log.ends += 1;
        }
        fn get_state(&self) -> PluginState {
            unimplemented!()
        }
        fn set_state(&self, _state: PluginState) {
            unimplemented!()
        }
    }

    fn model(plugin: &SpectralCompressor, host: Arc<TestHost>) -> ExportUiModel {
        ExportUiModel {
            can_export: false,
            export_timer: None,
            status_text: String::new(),
            selected_curve_preset_index: 0,
            can_delete_curve_preset: false,
            curve_preset_options: vec![],
            curve_preset_entries: vec![],
            curve_learning: false,
            curve_session: 0,
            curve_revision: 0,
            curve_has_fit: false,
            curve_configuration: (0.0, 0),
            curve_timer: None,
            match_curve_runtime: plugin.match_curve_runtime.clone(),
            frozen_ir_data: plugin.frozen_ir_output_data.clone(),
            params: plugin.params.clone(),
            gui_context: host,
        }
    }

    fn send(
        model: &mut ExportUiModel,
        cx: &mut Context,
        action: match_curve_button::MatchCurveEvent,
    ) {
        model.event(&mut EventContext::new(cx), &mut Event::new(action));
    }

    #[test]
    fn export_rechecks_freeze_request_before_host_applies_parameter() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let plugin = SpectralCompressor::default();
                let mut model = model(&plugin, Arc::new(TestHost::default()));
                let mut cx = Context::default();
                assert!(!model.params.global.compressor_freeze.value());
                let request = RawParamEvent::SetParameterNormalized(
                    model.params.global.compressor_freeze.as_ptr(),
                    1.0,
                );
                model.event(&mut EventContext::new(&mut cx), &mut Event::new(request));
                model.event(
                    &mut EventContext::new(&mut cx),
                    &mut Event::new(RawParamEvent::EndSetParameter(
                        model.params.global.compressor_freeze.as_ptr(),
                    )),
                );
                assert!(model.export_timer.is_some());
                assert!(!model.can_export);

                let (mut input, output) =
                    triple_buffer::TripleBuffer::<FrozenIrData>::default().split();
                model.frozen_ir_data = Arc::new(AtomicRefCell::new(output));
                input.input_buffer().valid = true;
                input.publish();
                model.event(
                    &mut EventContext::new(&mut cx),
                    &mut Event::new(FrozenSnapshotReady),
                );
                assert!(model.can_export);
                assert!(model.export_timer.is_none());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn factory_presets_preserve_level_center_and_slope_but_user_presets_restore_them() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let plugin = SpectralCompressor::default();
                let threshold = &plugin.params.threshold;
                for source in [CurvePresetSource::BuiltIn, CurvePresetSource::User] {
                    let host = Arc::new(TestHost::default());
                    let model = model(&plugin, host.clone());
                    let preset = CurvePreset::built_in_entries().remove(0).preset;
                    model.apply_curve_preset(preset.clone(), source);
                    let log = host.0.lock().unwrap();
                    for (param, value) in [
                        (&threshold.threshold_db, preset.threshold_db),
                        (&threshold.center_frequency, preset.center_frequency),
                        (&threshold.curve_slope, preset.curve_slope),
                    ] {
                        let writes: Vec<_> = log
                            .values
                            .iter()
                            .filter(|(ptr, _)| *ptr == param.as_ptr())
                            .collect();
                        if source == CurvePresetSource::User {
                            assert_eq!(writes.len(), 1);
                            assert_eq!(writes[0].1, param.preview_normalized(value));
                        } else {
                            assert!(writes.is_empty());
                        }
                    }
                    assert!(log.values.iter().any(|(ptr, value)| {
                        *ptr == threshold.curve_curve.as_ptr()
                            && *value == threshold.curve_curve.preview_normalized(0.0)
                    }));
                    assert_eq!(
                        log.begins,
                        if source == CurvePresetSource::User {
                            28
                        } else {
                            25
                        }
                    );
                    assert_eq!(log.begins, log.ends);
                    assert!(log.open.is_empty());
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn live_updates_stop_clear_and_editor_close_balance_host_gestures() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                use match_curve_button::MatchCurveEvent::*;
                let plugin = SpectralCompressor::default();
                let runtime = plugin.match_curve_runtime.clone();
                let host = Arc::new(TestHost::default());
                let mut model = model(&plugin, host.clone());
                let mut cx = Context::default();
                send(&mut model, &mut cx, Toggle);
                let first = model.curve_session;
                assert!(model.curve_learning && model.curve_timer.is_some());
                assert_eq!(host.0.lock().unwrap().begins, 26);
                let fit = MatchCurveFit {
                    intercept: -30.0,
                    ..Default::default()
                };
                runtime.publish(MatchCurveSnapshot {
                    session: first,
                    revision: 1,
                    seconds: 1.0,
                    fit: Some(fit),
                });
                send(&mut model, &mut cx, Tick(first));
                assert!(model.curve_has_fit);
                assert_eq!(host.0.lock().unwrap().values.len(), 26);
                // No audio callback is needed for Stop to consume the next complete result.
                runtime.publish(MatchCurveSnapshot {
                    session: first,
                    revision: 2,
                    seconds: 1.1,
                    fit: Some(fit),
                });
                send(&mut model, &mut cx, Toggle);
                assert!(!model.curve_learning && model.curve_timer.is_none());
                assert_eq!(host.0.lock().unwrap().values.len(), 52);
                assert!(host.0.lock().unwrap().open.is_empty());
                assert_eq!(host.0.lock().unwrap().ends, 26);
                send(&mut model, &mut cx, Toggle);
                let second = model.curve_session;
                runtime.publish(MatchCurveSnapshot {
                    session: first,
                    revision: 3,
                    seconds: 1.2,
                    fit: Some(fit),
                });
                send(&mut model, &mut cx, Tick(first));
                assert_eq!(model.curve_revision, 0);
                assert_eq!(model.curve_session, second);
                send(&mut model, &mut cx, ClearRequested);
                assert!(!runtime.is_active());
                assert!(!model.curve_learning && model.curve_timer.is_none());
                assert_eq!(model.status_text, "Curve cleared");
                assert!(host.0.lock().unwrap().open.is_empty());
                let values_after_clear = host.0.lock().unwrap().values.len();
                send(&mut model, &mut cx, Tick(second));
                assert_eq!(host.0.lock().unwrap().values.len(), values_after_clear);
                send(&mut model, &mut cx, Toggle);
                drop(model);
                assert!(!runtime.is_active());
                let log = host.0.lock().unwrap();
                assert!(log.open.is_empty());
                assert_eq!(log.begins, log.ends);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn configuration_changes_end_learning_while_audio_is_suspended() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                use match_curve_button::MatchCurveEvent::*;
                let plugin = SpectralCompressor::default();
                let runtime = plugin.match_curve_runtime.clone();
                let host = Arc::new(TestHost::default());
                let mut model = model(&plugin, host.clone());
                drop(plugin);
                let mut cx = Context::default();
                send(&mut model, &mut cx, Toggle);
                // Replacing only the non-gestured mode simulates a host parameter change.
                Arc::get_mut(&mut Arc::get_mut(&mut model.params).unwrap().threshold)
                    .unwrap()
                    .mode = EnumParam::new("Mode", ThresholdMode::SidechainCompress);
                model.event(
                    &mut EventContext::new(&mut cx),
                    &mut Event::new(RawParamEvent::ParametersChanged),
                );
                assert!(!model.curve_learning && !runtime.is_active());
                send(&mut model, &mut cx, Toggle);
                let session = model.curve_session;
                Arc::get_mut(&mut Arc::get_mut(&mut model.params).unwrap().global)
                    .unwrap()
                    .window_size_order =
                    IntParam::new("FFT Size", 9, IntRange::Linear { min: 6, max: 15 });
                // The timer also catches host changes without an immediate GUI notification.
                send(&mut model, &mut cx, Tick(session));
                assert!(!model.curve_learning && !runtime.is_active());
                assert!(model.curve_timer.is_none());
                let log = host.0.lock().unwrap();
                assert!(log.open.is_empty() && log.values.is_empty());
                assert_eq!(log.begins, log.ends);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn silence_and_dsp_cancellation_preserve_parameters_and_legacy_bend_id() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                use match_curve_button::MatchCurveEvent::*;
                let plugin = SpectralCompressor::default();
                let runtime = plugin.match_curve_runtime.clone();
                let host = Arc::new(TestHost::default());
                let mut model = model(&plugin, host.clone());
                let mut cx = Context::default();
                for cancel in [false, true] {
                    send(&mut model, &mut cx, Toggle);
                    let session = model.curve_session;
                    runtime.publish(MatchCurveSnapshot {
                        session,
                        revision: 1,
                        seconds: 0.1,
                        fit: None,
                    });
                    send(&mut model, &mut cx, Tick(session));
                    if cancel {
                        runtime.cancel();
                        send(&mut model, &mut cx, Tick(session));
                    } else {
                        send(&mut model, &mut cx, Toggle);
                    }
                    assert!(!model.curve_learning && model.curve_timer.is_none());
                    assert!(model.status_text.contains("no valid signal"));
                    let log = host.0.lock().unwrap();
                    assert!(log.values.is_empty());
                    assert!(log.open.is_empty());
                    assert_eq!(log.begins, log.ends);
                }
                let parameters = plugin.params.param_map();
                let (_, bend, _) = parameters
                    .iter()
                    .find(|(id, _, _)| id == "thresh_curve_curve")
                    .unwrap();
                assert_eq!(*bend, plugin.params.threshold.curve_curve.as_ptr());
                assert!(!unsafe { bend.flags() }.contains(ParamFlags::HIDE_IN_GENERIC_UI));
                assert_eq!(plugin.params.threshold.curve_curve.value(), 0.0);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
