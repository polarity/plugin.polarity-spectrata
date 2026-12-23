//! The graph and deck address the same eight host-backed band slots.
use super::*;
use crate::eq::{EqPointParams, Shape};
use mix_knob::Dial;
use std::sync::atomic::Ordering::Relaxed;

pub(super) struct SelectBand(pub usize);
pub(super) struct Capture;

struct Icon(Shape);
impl View for Icon {
    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        use nih_plug_vizia::vizia::vg;
        let b = cx.bounds();
        let mut path = vg::Path::new();
        for i in 0..=32 {
            let t = i as f32 / 32.;
            let x = t - 0.5;
            let step = 1. / (1. + (-20. * x).exp());
            let y = match self.0 {
                Shape::Bell => 0.8 - 0.65 * (-20. * x * x).exp(),
                Shape::Notch => 0.1 + 0.8 * (-130. * x * x).exp(),
                Shape::LowCut => 0.1 + 0.85 * (1. - 2. * t).max(0.).powi(2),
                Shape::HighCut => 0.1 + 0.85 * (2. * t - 1.).max(0.).powi(2),
                Shape::LowShelf => 0.2 + 0.6 * step,
                Shape::HighShelf => 0.8 - 0.6 * step,
            };
            if i == 0 {
                path.move_to(b.x, b.y + y * b.h);
            } else {
                path.line_to(b.x + t * b.w, b.y + y * b.h);
            }
        }
        let c = settings::Settings::visible.get(cx).muted_text;
        canvas.stroke_path(
            &path,
            &vg::Paint::color(vg::Color::rgb(c.0, c.1, c.2))
                .with_line_width(cx.scale_factor() * 1.25),
        );
    }
}

pub(super) fn set<P: Param>(cx: &mut EventContext, p: &P, value: P::Plain) {
    let ptr = p.as_ptr();
    cx.emit(RawParamEvent::BeginSetParameter(ptr));
    cx.emit(RawParamEvent::SetParameterNormalized(
        ptr,
        p.preview_normalized(value),
    ));
    cx.emit(RawParamEvent::EndSetParameter(ptr));
}
pub(super) fn reset(cx: &mut EventContext, b: &EqPointParams) {
    reset_with_q(cx, b, 1.);
}
pub(super) fn reset_with_q(cx: &mut EventContext, b: &EqPointParams, q: f32) {
    set(cx, &b.shape, Shape::Bell);
    set(cx, &b.muted, false);
    set(cx, &b.slope, 2);
    set(cx, &b.q, q);
}
pub(super) fn tools(cx: &mut Context) {
    HStack::new(cx, |cx| {
        layout::help(
            Button::new(cx, |cx| cx.emit(Capture), |cx| Label::new(cx, "Accumulate"))
                .checked(CurveEditor::capture)
                .width(Pixels(136.)),
            "Collect input peaks during playback. Click again to hold them. Hover over a peak and drag down to create a bell cut at its frequency.",
        );
        layout::help(
            Button::new(
                cx,
                |cx| {
                    Data::params
                        .get(cx)
                        .readings
                        .clear_capture
                        .store(true, Relaxed)
                },
                |cx| Label::new(cx, "Reset capture"),
            )
            .width(Pixels(136.)),
            "Clear the held peaks and reset the timer. If Accumulate is on, collection starts again immediately.",
        );
        Label::new(
            cx,
            Data::params.map(|p| {
                let sec = p.readings.seconds.load(Relaxed);
                let mode = if p.readings.capture.load(Relaxed) {
                    "COLLECTING"
                } else if sec > 0 {
                    "HOLD"
                } else {
                    return "Click to add or select a node".into();
                };
                format!("{mode}  /  {:02}:{:02}  Drag a peak down to cut", sec / 60, sec % 60)
            }),
        )
        .class("eq-hint");
    })
    .class("eq-tools")
    .display(CurveEditor::eq.map(|v| if *v { Display::Flex } else { Display::None }));
}
pub(super) fn deck(cx: &mut Context) {
    HStack::new(cx, |cx| {
        VStack::new(cx, |cx| {
            Label::new(cx, "01 / EQ BANDS").class("deck-title");
            for row in 0..2 {
                HStack::new(cx, |cx| {
                    for i in row * 4..row * 4 + 4 {
                        Button::new(
                            cx,
                            move |cx| {
                                let params = Data::params.get(cx);
                                let b = &params.threshold.eq_points[i];
                                if !b.enabled.value() {
                                    reset(cx, b);
                                    set(
                                        cx,
                                        &b.frequency,
                                        [80., 160., 320., 640., 1250., 2500., 5000., 10000.][i],
                                    );
                                    set(cx, &b.gain_db, 0.);
                                    set(cx, &b.enabled, true);
                                }
                                cx.emit(SelectBand(i));
                            },
                            move |cx| {
                                VStack::new(cx, |cx| {
                                    Label::new(
                                        cx,
                                        Data::params.map(move |p| {
                                            let b = &p.threshold.eq_points[i];
                                            format!(
                                                "{:02} / {}",
                                                i + 1,
                                                if b.enabled.value() {
                                                    b.shape.value().label()
                                                } else {
                                                    "Empty"
                                                }
                                            )
                                        }),
                                    )
                                    .class("slot-type");
                                    Label::new(
                                        cx,
                                        Data::params.map(move |p| {
                                            let b = &p.threshold.eq_points[i];
                                            let f = b.frequency.value();
                                            if !b.enabled.value() {
                                                "+ Add band".into()
                                            } else if b.muted.value() {
                                                "Bypassed".into()
                                            } else if f >= 1000. {
                                                format!("{:.2} kHz", f / 1000.)
                                            } else {
                                                format!("{f:.0} Hz")
                                            }
                                        }),
                                    )
                                    .class("slot-value");
                                })
                                .class("slot-content")
                                .hoverable(false)
                            },
                        )
                        .class("slot")
                        .checked(CurveEditor::band.map(move |j| *j == i));
                    }
                })
                .class("slots");
            }
            Label::new(
                cx,
                Data::params.map(|p| {
                    format!(
                        "{} / 8 bands used    /    Select a band to edit",
                        p.threshold
                            .eq_points
                            .iter()
                            .filter(|b| b.enabled.value())
                            .count()
                    )
                }),
            )
            .class("source-note");
        })
        .class("deck")
        .class("shape-deck");
        VStack::new(cx, |cx| {
            Label::new(cx, "02 / FILTER TYPE").class("deck-title");
            Binding::new(cx, CurveEditor::band, |cx, index| {
                let i = index.get(cx);
                for row in 0..3 {
                    HStack::new(cx, |cx| {
                        for col in 0..2 {
                            let shape = Shape::from_index(row * 2 + col);
                            Button::new(
                                cx,
                                move |cx| {
                                    let params = Data::params.get(cx);
                                    let b = &params.threshold.eq_points[i];
                                    set(cx, &b.shape, shape);
                                    if !b.enabled.value() {
                                        set(cx, &b.muted, false);
                                        set(cx, &b.enabled, true);
                                    }
                                },
                                move |cx| {
                                    HStack::new(cx, |cx| {
                                        Icon(shape)
                                            .build(cx, |_| {})
                                            .width(Pixels(28.))
                                            .height(Pixels(18.));
                                        Label::new(cx, shape.label()).left(Pixels(10.));
                                    })
                                    .height(Pixels(18.))
                                    .width(Pixels(148.))
                                    .hoverable(false)
                                },
                            )
                            .class("filter-type")
                            .checked(
                                Data::params
                                    .map(move |p| p.threshold.eq_points[i].shape.value() == shape),
                            );
                        }
                    })
                    .class("filters");
                }
            });
            Label::new(cx, "Low cut = high-pass    /    High cut = low-pass").class("source-note");
        })
        .class("deck")
        .class("detect-deck");
        VStack::new(cx, |cx| {
            Binding::new(cx, CurveEditor::band, |cx, index| {
                let i = index.get(cx);
                Label::new(
                    cx,
                    &format!("03 / BAND PARAMETERS                    {:02}", i + 1),
                )
                .class("deck-title");
                let t = Data::params.map(|p| p.threshold.clone());
                Binding::new(
                    cx,
                    t.map(move |t| t.eq_points[i].shape.value().to_index()),
                    move |cx, shape| {
                        let shape = Shape::from_index(shape.get(cx));
                        HStack::new(cx, |cx| {
                            VStack::new(cx, |cx| {
                                Label::new(cx, "Frequency").class("small-label");
                                Dial::new(cx, t, move |p| &p.eq_points[i].frequency, false);
                            })
                            .class("field");
                            if shape.gain() {
                                VStack::new(cx, |cx| {
                                    Label::new(cx, "Gain").class("small-label");
                                    Dial::new(cx, t, move |p| &p.eq_points[i].gain_db, false);
                                })
                                .class("field");
                            }
                        })
                        .class("band-row");
                        if shape.cut() {
                            VStack::new(cx, |cx| {
                                Label::new(cx, "Slope / dB per octave").class("small-label");
                                HStack::new(cx, |cx| {
                                    for k in 1..=4 {
                                        Button::new(
                                            cx,
                                            move |cx| set(cx, &t.get(cx).eq_points[i].slope, k),
                                            move |cx| Label::new(cx, &format!("{} dB/oct", k * 12)),
                                        )
                                        .class("slope")
                                        .checked(t.map(move |p| p.eq_points[i].slope.value() == k));
                                    }
                                })
                                .class("slope-row");
                            })
                            .class("band-row");
                        } else {
                            HStack::new(cx, |cx| {
                                VStack::new(cx, |cx| {
                                    Label::new(cx, "Q / Bandwidth").class("small-label");
                                    Dial::new(cx, t, move |p| &p.eq_points[i].q, false);
                                })
                                .class("field");
                                Label::new(cx, "Wheel over node changes Q").class("band-tip");
                            })
                            .class("band-row");
                        }
                    },
                );
                HStack::new(cx, |cx| {
                    Button::new(
                        cx,
                        move |cx| {
                            let params = t.get(cx);
                            let b = &params.eq_points[i];
                            if !b.enabled.value() {
                                set(cx, &b.enabled, true);
                                set(cx, &b.muted, false);
                            } else {
                                set(cx, &b.muted, !b.muted.value());
                            }
                        },
                        move |cx| {
                            Label::new(
                                cx,
                                t.map(move |p| {
                                    if p.eq_points[i].point().enabled {
                                        "Band enabled"
                                    } else {
                                        "Enable band"
                                    }
                                }),
                            )
                        },
                    )
                    .checked(t.map(move |p| p.eq_points[i].point().enabled))
                    .class("band-action");
                    Button::new(
                        cx,
                        move |cx| {
                            let params = t.get(cx);
                            let b = &params.eq_points[i];
                            set(cx, &b.enabled, false);
                            reset(cx, b);
                            set(cx, &b.frequency, 1000.);
                            set(cx, &b.gain_db, 0.);
                        },
                        move |cx| Label::new(cx, &format!("Delete band {:02}", i + 1)),
                    )
                    .class("band-action")
                    .disabled(t.map(move |p| !p.eq_points[i].enabled.value()));
                })
                .class("band-actions");
            });
        })
        .class("deck")
        .class("dynamics-deck");
    })
    .class("control-sections")
    .class("eq-deck")
    .display(CurveEditor::eq.map(|v| if *v { Display::Flex } else { Display::None }));
}
