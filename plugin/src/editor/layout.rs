//! First-test layout and shared, window-contained help.
use super::*;
use nih_plug_vizia::vizia::events::TimedEventHandle;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const HELP_DELAY: Duration = Duration::from_secs(2);

// Raw pointer activity is deliberately outside the reactive model. Moving across
// hidden help must not queue model events, rebuild timer heaps, or update bindings.
pub(super) struct HelpActivity {
    anchor: Cell<(f32, f32)>,
    last_motion: Cell<Instant>,
    visible: Cell<bool>,
}

impl HelpActivity {
    fn new() -> Self {
        Self {
            anchor: Cell::new((-1.0, -1.0)),
            last_motion: Cell::new(Instant::now()),
            visible: Cell::new(false),
        }
    }

    /// Returns true only when an already visible tooltip needs dismissal.
    fn motion(&self, x: f32, y: f32, scale: f32) -> bool {
        // VIZIA emits NaN/NaN to refresh hit testing after layout/style changes.
        // This is not pointer motion and must not restart help or enqueue input.
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let anchor = self.anchor.get();
        if (x - anchor.0).abs() <= 2.0 * scale && (y - anchor.1).abs() <= 2.0 * scale {
            return false;
        }
        self.anchor.set((x, y));
        self.last_motion.set(Instant::now());
        self.visible.replace(false)
    }
}

#[derive(Lens)]
pub(super) struct Chrome {
    help: String,
    help_owner: Option<Entity>,
    help_visible: bool,
    generation: u64,
    zoom_open: bool,
    zoom_label: String,
    menu_left: f32,
    help_timer: Option<TimedEventHandle>,
    help_left: f32,
    help_top: f32,
    help_height: f32,
    activity: Rc<HelpActivity>,
    advanced_open: bool,
    curve_menu_open: bool,
    delete_confirmation: bool,
    delete_name: String,
}

impl Chrome {
    fn hide_help(&mut self, cx: &mut EventContext) {
        self.help_visible = false;
        self.activity.visible.set(false);
        self.generation += 1;
        if let Some(timer) = self.help_timer.take() {
            cx.cancel_scheduled(timer);
        }
    }

    fn delay_help(&mut self, cx: &mut EventContext) {
        self.hide_help(cx);
        self.activity.last_motion.set(Instant::now());
        let mouse = cx.mouse();
        if self.help.is_empty()
            || self.zoom_open
            || [mouse.left.state, mouse.right.state, mouse.middle.state]
                .contains(&MouseButtonState::Pressed)
        {
            return;
        }
        self.help_timer = Some(cx.schedule_emit(
            ChromeEvent::Show(self.generation),
            self.activity.last_motion.get() + HELP_DELAY,
        ));
    }

    fn position_help(&mut self, cx: &mut EventContext) {
        let scale = cx.scale_factor();
        let bounds = cx.bounds();
        let mouse = cx.mouse();
        let (left, top) = help_position(
            (
                (mouse.cursorx - bounds.x) / scale,
                (mouse.cursory - bounds.y) / scale,
            ),
            (bounds.w / scale, bounds.h / scale),
            self.help_height,
        );
        self.help_left = left;
        self.help_top = top;
    }
}

// All geometry is in design points, including at fractional DPI/user zoom.
fn help_position(cursor: (f32, f32), window: (f32, f32), height: f32) -> (f32, f32) {
    let left = (cursor.0 + 16.0).clamp(8.0, (window.0 - 420.0 - 8.0).max(8.0));
    let below = cursor.1 + 20.0;
    let top = if below + height <= window.1 - 8.0 {
        below
    } else {
        cursor.1 - height - 16.0
    };
    (left, top.clamp(8.0, (window.1 - height - 8.0).max(8.0)))
}

#[cfg(test)]
mod help_tests {
    use super::*;

    fn model() -> Chrome {
        Chrome {
            help: String::new(),
            help_owner: None,
            help_visible: false,
            generation: 0,
            zoom_open: false,
            zoom_label: String::new(),
            menu_left: 0.0,
            help_timer: None,
            help_left: 8.0,
            help_top: 8.0,
            help_height: 120.0,
            activity: Rc::new(HelpActivity::new()),
            advanced_open: false,
            curve_menu_open: false,
            delete_confirmation: false,
            delete_name: String::new(),
        }
    }

    fn send(model: &mut Chrome, cx: &mut Context, action: ChromeEvent) {
        model.event(&mut EventContext::new(cx), &mut Event::new(action));
    }

    #[test]
    fn old_row_leave_cannot_clear_new_row_help() {
        let mut cx = Context::default();
        let mut help = model();
        let old = Entity::root();
        let new = Entity::null();
        send(&mut help, &mut cx, ChromeEvent::Help(old, "Old row"));
        let stale = help.generation;
        send(&mut help, &mut cx, ChromeEvent::Help(new, "New row"));
        send(&mut help, &mut cx, ChromeEvent::Clear(old));
        send(&mut help, &mut cx, ChromeEvent::Show(stale));
        assert_eq!(help.help, "New row");
        assert!(!help.help_visible);
        let current = help.generation;
        help.activity.last_motion.set(Instant::now() - HELP_DELAY);
        send(&mut help, &mut cx, ChromeEvent::Show(current));
        assert!(help.help_visible);
        send(
            &mut help,
            &mut cx,
            ChromeEvent::Input(WindowEvent::MouseDown(MouseButton::Left)),
        );
        send(&mut help, &mut cx, ChromeEvent::Show(current));
        assert!(!help.help_visible);
        assert!(help.help_timer.is_none());
    }

    #[test]
    fn pointer_stream_keeps_one_timer_and_only_dismisses_once() {
        let mut cx = Context::default();
        let mut help = model();
        send(
            &mut help,
            &mut cx,
            ChromeEvent::Help(Entity::root(), "Help"),
        );
        let timer = help.help_timer;
        let generation = help.generation;
        for i in 0..10_000 {
            assert!(!help.activity.motion(i as f32, 100.0, 1.0));
        }
        assert_eq!(help.help_timer, timer);
        assert_eq!(help.generation, generation);
        send(&mut help, &mut cx, ChromeEvent::Show(generation));
        assert!(!help.help_visible, "motion must defer tooltip display");
        assert!(help.help_timer.is_some());
        help.activity.last_motion.set(Instant::now() - HELP_DELAY);
        send(&mut help, &mut cx, ChromeEvent::Show(generation));
        assert!(help.help_visible);
        let settled = help.activity.last_motion.get();
        assert!(!help.activity.motion(f32::NAN, f32::NAN, 1.0));
        assert!(!help.activity.motion(f32::INFINITY, 100.0, 1.0));
        assert!(!help.activity.motion(9999.0, 100.0, 1.0));
        assert!(!help.activity.motion(10000.0, 100.0, 1.0));
        assert_eq!(help.activity.last_motion.get(), settled);
        assert!(help.activity.motion(10004.0, 100.0, 1.0));
        assert!(!help.activity.motion(10008.0, 100.0, 1.0));
    }

    #[test]
    fn help_flips_above_bottom_controls_and_stays_inside_right_edge() {
        assert_eq!(
            help_position((200.0, 100.0), (1360.0, 654.0), 80.0),
            (216.0, 120.0)
        );
        let (left, top) = help_position((1340.0, 630.0), (1360.0, 654.0), 120.0);
        assert_eq!(left, 932.0);
        assert_eq!(top, 494.0);
        assert!(left + 420.0 <= 1352.0 && top + 120.0 < 630.0);
    }
}

#[derive(Debug)]
pub(super) enum ChromeEvent {
    Help(Entity, &'static str),
    Clear(Entity),
    ClearAll,
    Show(u64),
    ToggleZoom(f32),
    CloseZoom,
    Zoom(f64),
    RefreshZoom,
    Input(WindowEvent),
    HelpHeight(f32),
    ToggleAdvanced,
    ToggleCurveMenu,
    CloseAdvanced,
    CloseMenus,
    ConfirmDelete,
    CancelDelete,
    DeletePreset,
}

impl Model for Chrome {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|action, _| match action {
            ChromeEvent::ConfirmDelete => {
                self.curve_menu_open = false;
                if let Some(model) = cx.data::<ExportUiModel>() {
                    if let Some(name) = model.selected_curve_preset_name() {
                        self.delete_name = name;
                        self.delete_confirmation = true;
                    }
                }
                self.hide_help(cx);
                if self.delete_confirmation {
                    if let Some(entity) = cx.resolve_entity_identifier("delete-cancel") {
                        cx.with_current(entity, |cx| cx.focus());
                    }
                }
            }
            ChromeEvent::CancelDelete => self.delete_confirmation = false,
            ChromeEvent::DeletePreset => {
                if self.delete_confirmation {
                    self.delete_confirmation = false;
                    cx.emit(CurvePresetEvent::DeleteSelected);
                }
            }
            ChromeEvent::ToggleAdvanced => {
                self.hide_help(cx);
                self.advanced_open = !self.advanced_open;
                self.curve_menu_open = false;
                self.zoom_open = false;
                if self.advanced_open {
                    if let Some(entity) = cx.resolve_entity_identifier("advanced-close") {
                        cx.with_current(entity, |cx| cx.focus());
                    }
                }
            }
            ChromeEvent::ToggleCurveMenu => {
                self.curve_menu_open = !self.curve_menu_open;
                self.hide_help(cx);
            }
            ChromeEvent::CloseAdvanced => {
                self.advanced_open = false;
                self.hide_help(cx);
                if let Some(entity) = cx.resolve_entity_identifier("advanced-open") {
                    cx.with_current(entity, |cx| cx.focus());
                }
            }
            ChromeEvent::CloseMenus => {
                self.curve_menu_open = false;
            }
            ChromeEvent::Help(owner, text) => {
                if self.help_owner == Some(*owner) {
                    return;
                }
                self.help_owner = Some(*owner);
                self.help = text.to_string();
                self.delay_help(cx);
            }
            ChromeEvent::Clear(owner) if self.help_owner == Some(*owner) => {
                self.help_owner = None;
                self.help.clear();
                self.hide_help(cx);
            }
            ChromeEvent::ClearAll => {
                self.help_owner = None;
                self.help.clear();
                self.hide_help(cx);
            }
            ChromeEvent::Show(generation) if *generation == self.generation => {
                self.help_timer = None;
                let deadline = self.activity.last_motion.get() + HELP_DELAY;
                if Instant::now() < deadline {
                    self.help_timer =
                        Some(cx.schedule_emit(ChromeEvent::Show(*generation), deadline));
                    return;
                }
                self.help_visible = !self.help.is_empty() && !self.zoom_open;
                self.activity.visible.set(self.help_visible);
                self.position_help(cx);
            }
            ChromeEvent::ToggleZoom(width) => {
                self.menu_left = *width - 76.0;
                self.zoom_open = !self.zoom_open;
                self.hide_help(cx);
            }
            ChromeEvent::CloseZoom => self.zoom_open = false,
            ChromeEvent::Zoom(scale) => {
                self.zoom_open = false;
                cx.set_user_scale_factor(*scale);
                // Notify the host before baseview resizes its embedded child.
                // Waiting for the child's geometry event leaves the standalone
                // parent at its old size on this pinned Win32 backend.
                cx.emit(WindowEvent::GeometryChanged(GeoChanged::all()));
                // WindowModel negotiates with the host and rolls back rejected requests.
                cx.schedule_emit(
                    ChromeEvent::RefreshZoom,
                    Instant::now() + Duration::from_millis(150),
                );
            }
            ChromeEvent::RefreshZoom => {
                self.zoom_label = format!("{:.0}%", cx.user_scale_factor() * 100.0)
            }
            ChromeEvent::HelpHeight(height) => {
                self.help_height = *height;
                self.position_help(cx);
            }
            ChromeEvent::Input(window) => match window {
                WindowEvent::MouseMove(_, _) => self.delay_help(cx),
                WindowEvent::MouseUp(_) | WindowEvent::MouseScroll(_, _) => self.delay_help(cx),
                WindowEvent::MouseDown(_)
                | WindowEvent::MouseDoubleClick(_)
                | WindowEvent::MouseTripleClick(_)
                | WindowEvent::KeyDown(_, _)
                | WindowEvent::CharInput(_) => self.hide_help(cx),
                WindowEvent::MouseLeave => {
                    self.help_owner = None;
                    self.help.clear();
                    self.hide_help(cx);
                }
                _ => {}
            },
            _ => {}
        });
        event.map(|window: &WindowEvent, _| match window {
            WindowEvent::KeyDown(Code::Escape, _) => {
                self.zoom_open = false;
                self.curve_menu_open = false;
                self.delete_confirmation = false;
            }
            _ => {}
        });
    }
}

pub(super) fn build(cx: &mut Context) {
    let activity = Rc::new(HelpActivity::new());
    Chrome {
        help: String::new(),
        help_owner: None,
        help_visible: false,
        generation: 0,
        zoom_open: false,
        zoom_label: format!("{:.0}%", cx.user_scale_factor() * 100.0),
        menu_left: -36.0,
        help_timer: None,
        help_left: 8.0,
        help_top: 8.0,
        help_height: 120.0,
        activity: activity.clone(),
        advanced_open: false,
        curve_menu_open: false,
        delete_confirmation: false,
        delete_name: String::new(),
    }
    .build(cx);
    cx.add_global_listener(|cx, event| {
        event.map(|window, _| {
            if matches!(window, WindowEvent::GeometryChanged(_)) {
                cx.emit(ChromeEvent::RefreshZoom);
            }
        });
        if Chrome::advanced_open.get(cx) {
            event.map(|window, meta| {
                if matches!(window, WindowEvent::KeyDown(Code::Escape, _)) {
                    cx.emit(ChromeEvent::CloseAdvanced);
                    meta.consume();
                }
            });
        }
        if Chrome::delete_confirmation.get(cx) {
            event.map(|window, meta| {
                if matches!(window, WindowEvent::KeyDown(Code::Escape, _)) {
                    cx.emit(ChromeEvent::CancelDelete);
                    meta.consume();
                }
            });
        }
    });
    // Observe before widgets consume drag/scroll events. Never consume input here.
    cx.add_global_listener(move |cx, event| {
        event.map(|window: &WindowEvent, meta| match window {
            WindowEvent::MouseMove(x, y) => {
                if activity.motion(*x, *y, cx.scale_factor()) {
                    cx.emit(ChromeEvent::Input(window.clone()));
                }
            }
            WindowEvent::MouseDown(_)
            | WindowEvent::MouseUp(_)
            | WindowEvent::MouseScroll(_, _)
            | WindowEvent::MouseDoubleClick(_)
            | WindowEvent::MouseTripleClick(_)
            | WindowEvent::KeyDown(_, _)
            | WindowEvent::CharInput(_) => {
                cx.emit(ChromeEvent::Input(window.clone()));
            }
            WindowEvent::MouseLeave
                if meta.origin == Entity::root() && meta.target == Entity::root() =>
            {
                cx.emit(ChromeEvent::Input(window.clone()));
            }
            _ => {}
        });
    });
    CurveEditor {
        eq: false,
        band: 0,
        capture: false,
    }
    .build(cx);
    VStack::new(cx, |cx| {
        studio::header(cx);
        analyzer_column(cx);
        HStack::new(cx, |cx| {
            VStack::new(cx, |cx| {
                Label::new(cx, "01 / BASE SHAPE").class("deck-title");
                threshold(cx);
            })
            .class("deck")
            .class("shape-deck");
            detection(cx);
            compression(cx);
        })
        .class("control-sections")
        .display(CurveEditor::eq.map(|eq| if *eq { Display::None } else { Display::Flex }));
        bands::deck(cx);
        footer(cx);
    });
    advanced_overlay(cx);
    settings::overlay(cx);
    delete_confirmation(cx);
    Label::new(cx, Chrome::help)
        .class("help-overlay")
        .left(Chrome::help_left.map(|left| Pixels(*left)))
        .top(Chrome::help_top.map(|top| Pixels(*top)))
        .on_geo_changed(|cx, _| {
            cx.emit(ChromeEvent::HelpHeight(cx.bounds().h / cx.scale_factor()));
        })
        .display(Chrome::help_visible.map(|v| if *v { Display::Flex } else { Display::None }))
        .hoverable(false);
}

/// All advanced sound controls remain mounted in a fixed, non-scrolling overlay.
fn advanced_overlay(cx: &mut Context) {
    VStack::new(cx, |cx| {
        Element::new(cx)
            .on_press(|cx| cx.emit(ChromeEvent::CloseAdvanced))
            .class("advanced-backdrop")
            .name("Close advanced dynamics");
        VStack::new(cx, |cx| {
            HStack::new(cx, |cx| {
                Label::new(cx, "Advanced dynamics").class("section-title");
                Button::new(
                    cx,
                    |cx| cx.emit(ChromeEvent::CloseAdvanced),
                    |cx| Label::new(cx, "Close"),
                )
                .id("advanced-close")
                .class("advanced-close");
            })
            .class("advanced-header");
            Label::new(
                cx,
                "Changes apply immediately and are saved with this instance.",
            )
            .class("advanced-note");
            HStack::new(cx, |cx| {
                Label::new(cx, "UPWARDS")
                    .class("compressor-heading")
                    .class("cyan");
                Label::new(cx, "DOWNWARDS")
                    .class("compressor-heading")
                    .class("yellow");
            })
            .class("compressor-headings");
            compressor_rows(cx, true);
            gate(cx);
            help(
                MatchButton::new(
                    cx,
                    Data::match_runtime,
                    Data::params.map(|p| p.global.clone()),
                    "Match wet gain once",
                )
                .disabled(Data::params.map(|p| p.global.automatic.value()))
                .width(Stretch(1.)),
                "Measure once and apply the result to wet gain. Turn off AUTO first.",
            );
        })
        .class("advanced-dialog")
        .class("advanced-controls")
        .class("compression-section");
    })
    .class("advanced-shield")
    .lock_focus_to_within()
    .role(Role::Dialog)
    .name("Advanced dynamics")
    .display(Chrome::advanced_open.map(|open| if *open { Display::Flex } else { Display::None }));
}

fn delete_confirmation(cx: &mut Context) {
    VStack::new(cx, |cx| {
        Button::new(
            cx,
            |cx| cx.emit(ChromeEvent::CancelDelete),
            |cx| Element::new(cx),
        )
        .class("delete-backdrop")
        .name("Cancel deletion");
        VStack::new(cx, |cx| {
            Label::new(cx, "Delete curve preset?").class("section-title");
            Label::new(
                cx,
                Chrome::delete_name.map(|name| {
                    format!(
                        "Delete the saved preset \"{name}\"? The current curve stays unchanged."
                    )
                }),
            )
            .class("delete-description");
            HStack::new(cx, |cx| {
                Button::new(
                    cx,
                    |cx| cx.emit(ChromeEvent::CancelDelete),
                    |cx| Label::new(cx, "Cancel"),
                )
                .id("delete-cancel")
                .class("delete-action");
                Button::new(
                    cx,
                    |cx| cx.emit(ChromeEvent::DeletePreset),
                    |cx| Label::new(cx, "Delete"),
                )
                .class("delete-action");
            })
            .class("delete-actions");
        })
        .class("delete-dialog");
    })
    .class("delete-shield")
    .lock_focus_to_within()
    .role(Role::Dialog)
    .name("Delete curve preset")
    .display(Chrome::delete_confirmation.map(|open| {
        if *open {
            Display::Flex
        } else {
            Display::None
        }
    }));
}

pub(super) fn row(
    cx: &mut Context,
    label: &str,
    help: &'static str,
    content: impl FnOnce(&mut Context),
) {
    HStack::new(cx, |cx| {
        Label::new(cx, label).class("control-label");
        content(cx);
    })
    .class("control-row")
    .on_over(move |cx| cx.emit(ChromeEvent::Help(cx.current(), help)))
    .on_over_out(|cx| {
        if !cx.is_over() {
            cx.emit(ChromeEvent::Clear(cx.current()));
        }
    });
}

fn pair<'a>(
    cx: &'a mut Context,
    label: &str,
    content: impl FnOnce(&mut Context),
) -> Handle<'a, VStack> {
    VStack::new(cx, |cx| {
        Label::new(cx, label).class("small-label");
        content(cx);
    })
    .class("paired-control")
}

pub(super) fn help<'a, V: View>(handle: Handle<'a, V>, text: &'static str) -> Handle<'a, V> {
    handle
        .on_over(move |cx| cx.emit(ChromeEvent::Help(cx.current(), text)))
        .on_over_out(|cx| {
            if !cx.is_over() {
                cx.emit(ChromeEvent::Clear(cx.current()));
            }
        })
}

fn threshold(cx: &mut Context) {
    let p = Data::params.map(|p| p.threshold.clone());
    mode_picklist(cx);
    HStack::new(cx, |cx| {
        for (name, project, tip) in [
            (
                "Slope",
                (|p: &crate::compressor_bank::ThresholdParams| &p.curve_slope)
                    as fn(&crate::compressor_bank::ThresholdParams) -> &FloatParam,
                "Tilt the threshold in dB per octave.",
            ),
            (
                "Center",
                |p| &p.center_frequency,
                "Anchor the threshold curve at this frequency.",
            ),
            (
                "Bend",
                |p| &p.curve_curve,
                "Adjust the threshold curvature below the editable nodes.",
            ),
        ] {
            help(
                VStack::new(cx, |cx| {
                    Label::new(cx, name).class("dial-label");
                    mix_knob::Dial::new(cx, p, move |params| project(params), true)
                        .disabled(ExportUiModel::curve_learning);
                })
                .class("knob-column"),
                tip,
            );
        }
    })
    .class("knob-bank");
}

fn detection(cx: &mut Context) {
    let p = Data::params.map(|p| p.threshold.clone());
    VStack::new(cx, |cx| {
        Label::new(cx, "02 / DETECTION").class("deck-title");
        HStack::new(cx, |cx| {
            help(pair(cx, "Signal Focus", |cx| {
                super::strip_slider::StripSlider::new(cx, p, |p| &p.signal_focus);
                focus_endpoints(cx, "Noise", "Tonal");
            }), "Focus on noise or tones, resonances and moving pitches. All preserves full processing. Selection follows Attack/Release. Sidechain Compression detects the linked sidechain; other modes detect the input. Freeze holds the captured curve.");
            help(pair(cx, "Transient Focus", |cx| {
                super::strip_slider::StripSlider::new(cx, p, |p| &p.transient_focus);
                focus_endpoints(cx, "Sustain", "Transients");
            }), "Select sustained/decaying energy or transient onsets per frequency. Attack/Release shape selection and compression. All preserves full processing. Freeze holds the captured curve.");
        }).class("parameter-pair").class("focus-pair");
        HStack::new(cx, |cx| {
            help(pair(cx, "SC Link", |cx| {
                super::strip_slider::StripSlider::new(cx, p, |p| &p.sc_channel_link);
            }), "Link sidechain detector levels between channels.");
            help(pair(cx, "Smoothing", |cx| {
                super::strip_slider::StripSlider::new(cx, p, |p| &p.gain_smoothing);
            }), "Smooth gain differences across neighboring frequency bins.");
        }).class("parameter-pair");
        Label::new(cx, Data::params.map(|p|match p.threshold.mode.value(){
            ThresholdMode::Internal=>"•   Internal reference / Pink Noise",
            ThresholdMode::SidechainMatch=>"•   External sidechain / Matching",
            ThresholdMode::SidechainCompress=>"•   External sidechain / Compression"
        })).class("source-note");
    }).class("deck").class("detect-deck");
}

fn focus_endpoints(cx: &mut Context, left: &str, right: &str) {
    HStack::new(cx, |cx| {
        Label::new(cx, left).class("focus-endpoint");
        Label::new(cx, right)
            .class("focus-endpoint")
            .class("endpoint-right");
    })
    .class("focus-endpoints")
    .hoverable(false);
}

fn compressor_rows(cx: &mut Context, advanced: bool) {
    let fields: &[(&str, &'static str, u8)] = if advanced {
        &[("Knee", "Soft-knee width around the compressor threshold. Larger values make the transition gentler.", 2),
          ("HF Rolloff", "Reduce compression strength at high frequencies.", 3)]
    } else {
        &[(
            "Ratio",
            "Compression strength below (Upwards) or above (Downwards) the threshold.",
            1,
        )]
    };
    for &(label, description, field) in fields {
        HStack::new(cx, |cx| {
            for upwards in [true, false] {
                let p = Data::params.map(move |p| {
                    if upwards {
                        p.compressors.upwards.clone()
                    } else {
                        p.compressors.downwards.clone()
                    }
                });
                help(
                    pair(
                        cx,
                        if advanced {
                            label
                        } else if upwards {
                            "UPWARDS / Ratio"
                        } else {
                            "DOWNWARDS / Ratio"
                        },
                        |cx| {
                            let slider = if field == 1 {
                                super::strip_slider::StripSlider::ratio(cx, p, |p| &p.ratio)
                            } else {
                                super::strip_slider::StripSlider::new(cx, p, move |p| match field {
                                    0 => &p.threshold_offset_db,
                                    2 => &p.knee_width_db,
                                    _ => &p.high_freq_ratio_rolloff,
                                })
                            };
                            slider.class(if upwards { "upwards" } else { "downwards" });
                        },
                    ),
                    description,
                );
            }
        })
        .class("parameter-pair")
        .class(if advanced {
            "advanced-pair"
        } else {
            "ratio-pair"
        });
    }
}

fn compression(cx: &mut Context) {
    let p = Data::params.map(|p| p.global.clone());
    VStack::new(cx, |cx| {
        HStack::new(cx, |cx| {
            Label::new(cx, "03 / DYNAMICS").width(Stretch(1.));
            tempo_controls::header(cx);
        })
        .class("deck-title");
        HStack::new(cx, |cx| {
            help(
                pair(cx, "Attack", |cx| {
                    super::tempo_controls::notes(cx, true);
                    super::strip_slider::StripSlider::new(cx, p, |p| &p.compressor_attack_ms);
                })
                .class("timing-control"),
                "Attack controls how quickly gain responds in both compressor banks.",
            );
            help(
                pair(cx, "Release", |cx| {
                    super::tempo_controls::notes(cx, false);
                    super::strip_slider::StripSlider::new(cx, p, |p| &p.compressor_release_ms);
                })
                .class("timing-control"),
                "Release controls how quickly gain recovers in both compressor banks.",
            );
        })
        .class("parameter-pair")
        .class("timing-pair");
        compressor_rows(cx, false);
        Button::new(
            cx,
            |cx| cx.emit(ChromeEvent::ToggleAdvanced),
            |cx| Label::new(cx, "Advanced dynamics   +"),
        )
        .id("advanced-open")
        .class("advanced-toggle")
        .checked(Chrome::advanced_open);
    })
    .class("deck")
    .class("dynamics-deck");
}

pub(super) fn processing_settings(cx: &mut Context) {
    let p = Data::params.map(|p| p.global.clone());
    Label::new(cx, "Processing").class("settings-section");
    row(
        cx,
        "FFT Size",
        "Larger FFT sizes improve frequency resolution but respond more slowly.",
        |cx| {
            ParamSlider::new(cx, p, |p| &p.window_size_order);
        },
    );
    row(
        cx,
        "Overlap",
        "More overlap is smoother but uses more CPU.",
        |cx| {
            ParamSlider::new(cx, p, |p| &p.overlap_times_order);
        },
    );
    Label::new(
        cx,
        "Saved with this instance. Affects resolution, latency and CPU use.",
    )
    .class("settings-note");
}

pub(super) fn analyzer_toolbar(cx: &mut Context) {
    let global = Data::params.map(|p| p.global.clone());
    HStack::new(cx, |cx| {
        curve_editor_toolbar(cx);
        Element::new(cx).class("toolbar-divider").hoverable(false);
        HStack::new(cx, |cx| {
            help(
                MatchCurveButton::new(cx, global, ExportUiModel::curve_learning.map(|active| if *active { "Stop" } else { "Match" }))
                    .class("toolbar-action").class("curve-match").checked(ExportUiModel::curve_learning),
                "Fit the threshold curve to the average input spectrum during playback. Sidechain Compression uses the sidechain instead. Click Stop to keep the curve.",
            );
            help(
                ClearCurveButton::new(cx, "Clear").class("toolbar-action"),
                "Stop learning and reset the threshold curve. EQ bands stay unchanged.",
            );
            Element::new(cx).class("toolbar-divider").hoverable(false);
            help(Label::new(cx,"Curve").class("curve-caption"), "Curve presets affect only the threshold curve.");
            help(VStack::new(cx, |cx| {
                Button::new(cx, |cx| cx.emit(ChromeEvent::ToggleCurveMenu), |cx| Label::new(cx, "…"))
                    .class("toolbar-square").checked(Chrome::curve_menu_open).name("Curve preset actions");
                Popup::new(cx, Chrome::curve_menu_open, false, |cx| {
                    VStack::new(cx, |cx| {
                        CurvePresetButton::new(cx, CurvePresetButtonAction::SaveRequested, "Save preset…")
                            .class("menu-action").disabled(ExportUiModel::curve_learning);
                        CurvePresetButton::new(cx, CurvePresetButtonAction::DeleteSelected, "Delete preset…")
                            .class("menu-action").disabled(ExportUiModel::can_delete_curve_preset.map(|v| !*v));
                    }).class("utility-menu-content");
                }).class("utility-menu").on_blur(|cx| cx.emit(ChromeEvent::CloseMenus));
            }).class("toolbar-menu-anchor"), "Save the current threshold curve or delete the selected user preset.");
        }).class("curve-tools").display(CurveEditor::eq.map(|eq|if *eq{Display::None}else{Display::Flex}));
        bands::tools(cx);
        Element::new(cx).width(Stretch(1.0));
        help(HStack::new(cx, |cx| {
            ParamButton::new(cx, global, |p| &p.compressor_freeze).with_label("Freeze").class("freeze-button");
            ExportIrButton::new(cx, Data::frozen_ir_data, "Export IR…")
                .disabled(ExportUiModel::can_export.map(|v| !*v)).class("export-ir-button");
        }).class("freeze-tools"), "Freeze holds the combined compressor and EQ response. Export IR saves a WAV impulse response once a frozen snapshot is ready.");
    }).class("analyzer-toolbar");
}

fn gate(cx: &mut Context) {
    VStack::new(cx, |cx| {
        Label::new(cx, "UPWARDS GATE").class("section-title").class("cyan");
        HStack::new(cx, |cx| {
            help(pair(cx, "Threshold", |cx| {
                super::strip_slider::StripSlider::new(cx, Data::params, |p| &p.compressors.upwards_gate_threshold_db).class("upwards");
            }), "Below this detector level, upwards compression adds no gain. The original signal still passes unchanged.");
            help(pair(cx, "Knee", |cx| {
                super::strip_slider::StripSlider::new(cx, Data::params, |p| &p.compressors.upwards_gate_knee_width_db).class("upwards");
            }), "Fade upwards gain in gradually around the gate threshold. Larger values soften the transition; the original signal is not gated.");
        }).class("parameter-pair");
    }).class("wide-section").class("gate-section");
}

fn footer(cx: &mut Context) {
    HStack::new(cx, |cx| {
        Label::new(
            cx,
            Data::params.map(|p| {
                format!(
                    "{}   /   {} FFT",
                    ThresholdMode::variants()[p.threshold.mode.value().to_index()],
                    1 << p.global.window_size_order.value()
                )
            }),
        )
        .class("footer-info");
        Label::new(cx, ExportUiModel::status_text).class("footer-status");
        Label::new(
            cx,
            &format!("POLARITY  /  SPECTRATA  /  {}", SpectralCompressor::VERSION),
        )
        .class("footer-brand");
        VStack::new(cx, |cx| {
            Label::new(cx, Chrome::zoom_label)
                .class("zoom-button")
                .role(Role::Button)
                .navigable(true)
                .on_press(|cx| {
                    let width = cx.bounds().w / cx.scale_factor();
                    cx.emit(ChromeEvent::ToggleZoom(width));
                })
                .checked(Chrome::zoom_open);
            Popup::new(cx, Chrome::zoom_open, false, |cx| {
                VStack::new(cx, |cx| {
                    for percent in [75, 100, 125, 150, 175, 200] {
                        Label::new(cx, &format!("{percent}%"))
                            .role(Role::Button)
                            .navigable(true)
                            .on_press(move |cx| cx.emit(ChromeEvent::Zoom(percent as f64 / 100.0)))
                            .class("zoom-option")
                            .checked(
                                Chrome::zoom_label
                                    .map(move |label| *label == format!("{percent}%")),
                            );
                    }
                })
                .height(Auto);
            })
            .class("zoom-menu")
            .left(Chrome::menu_left.map(|left| Pixels(*left)))
            .on_blur(|cx| cx.emit(ChromeEvent::CloseZoom));
        })
        .class("zoom-anchor");
    })
    .class("footer");
}
