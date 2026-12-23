//! Spectrata header and output telemetry.
use super::*;
use crate::output::lufs;
use mix_knob::Dial;
use nih_plug::util;
use nih_plug_vizia::vizia::vg;
use std::cell::Cell;
use std::sync::atomic::Ordering::Relaxed;

pub(super) struct Normalize;
pub(super) fn normalize(p: &SpectralCompressorParams) -> Result<f32, &'static str> {
    let g = &p.global;
    if g.delta_active.value() || g.bypass.value() {
        return Err("Turn off Delta and Bypass before normalizing.");
    }
    if g.dry_wet_ratio.value() < 1. {
        return Err("Normalize needs 100% wet. A wet gain change cannot scale the dry signal.");
    }
    if p.readings.learning.load(Relaxed) {
        return Err("Wait for AUTO to finish learning.");
    }
    let max = lufs(p.readings.max.load(Relaxed));
    if !max.is_finite() || max < -90. {
        return Err("Play at least three seconds of audio before normalizing.");
    }
    if g.clip.value() && p.readings.ceiling.load(Relaxed) > 1. {
        return Err("Clipped signal. Reduce gain and reset the meter first.");
    }
    let delta = g.target.value() - max;
    let gain = util::gain_to_db(g.output_gain.value()) + delta;
    if !(crate::match_level::OUTPUT_GAIN_MIN_DB..=crate::match_level::OUTPUT_GAIN_MAX_DB)
        .contains(&gain)
        || p.readings.ceiling.load(Relaxed) * util::db_to_gain(delta) > 1.
    {
        return Err("Target exceeds gain range or available peak headroom.");
    }
    Ok(util::db_to_gain(gain))
}

struct Mark;
impl View for Mark {
    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        let b = cx.bounds();
        let p = settings::Settings::visible.get(cx);
        let mut polygon = |points: &[(f32, f32)], color: palette::Rgb| {
            let mut path = vg::Path::new();
            for (i, &(x, y)) in points.iter().enumerate() {
                let (x, y) = (b.x + x * b.w / 48., b.y + y * b.h / 48.);
                if i == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
            path.close();
            canvas.fill_path(
                &path,
                &vg::Paint::color(vg::Color::rgb(color.0, color.1, color.2)),
            );
        };
        polygon(
            &[
                (2., 13.),
                (24., 1.),
                (46., 13.),
                (38., 17.5),
                (24., 10.),
                (12., 16.2),
            ],
            p.primary,
        );
        polygon(
            &[(2., 13.), (46., 27.), (46., 35.), (2., 21.)],
            p.primary.mix(p.surface, 0.25),
        );
        polygon(
            &[
                (2., 35.),
                (10., 30.5),
                (24., 38.),
                (36., 31.8),
                (46., 35.),
                (24., 47.),
            ],
            p.primary,
        );
    }
}
struct Meters {
    params: Arc<SpectralCompressorParams>,
    font: Cell<Option<vg::FontId>>,
    level: Cell<[f32; 2]>,
    held: Cell<[(f32, MatchInstant); 3]>,
    last: Cell<MatchInstant>,
}
impl View for Meters {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|e, meta| {
            if let WindowEvent::MouseDown(MouseButton::Right) = e {
                self.params.readings.reset.store(true, Relaxed);
                self.held.set([(0., MatchInstant::now()); 3]);
                self.level.set([0.; 2]);
                cx.needs_redraw();
                meta.consume();
            }
        });
    }
    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        let Some(font) = self.font.get().or_else(|| {
            canvas
                .add_font_mem(include_bytes!(
                    "../../assets/fonts/JetBrainsMono-Regular.ttf"
                ))
                .ok()
                .inspect(|f| self.font.set(Some(*f)))
        }) else {
            return;
        };
        let b = cx.bounds();
        let s = cx.scale_factor();
        let p = settings::Settings::visible.get(cx);
        let color = |rgb: palette::Rgb| vg::Color::rgb(rgb.0, rgb.1, rgb.2);
        let text = |canvas: &mut Canvas, x: f32, y: f32, t: &str, size: f32, c| {
            let paint = vg::Paint::color(color(c))
                .with_font(&[font])
                .with_font_size(size * s)
                .with_text_baseline(vg::Baseline::Middle)
                .with_text_align(vg::Align::Center);
            let _ = canvas.fill_text(b.x + x * s, b.y + y * s, t, &paint);
        };
        let r = &self.params.readings;
        let g = &self.params.global;
        let now = MatchInstant::now();
        let release = 10f32.powf(-1.25 * now.duration_since(self.last.replace(now)).as_secs_f32());
        let mut level = self.level.get();
        let mut held = self.held.get();
        let mut bed = vg::Path::new();
        bed.rounded_rect(b.x, b.y, b.w, b.h, 4. * s);
        canvas.fill_path(&bed, &vg::Paint::color(theme::analyzer(cx).background));
        canvas.stroke_path(
            &bed,
            &vg::Paint::color(color(p.surface.mix(p.text, 0.18))).with_line_width(s),
        );
        text(canvas, 16., 11., "OUT", 10., p.muted_text);
        for (x, t) in [
            (42., "-48"),
            (104., "-24"),
            (168., "-12"),
            (224., "-6"),
            (280., "0"),
        ] {
            text(canvas, x, 11., t, 10., p.muted_text);
        }
        let mut paths: [vg::Path; 5] = std::array::from_fn(|_| vg::Path::new());
        for i in 0..3 {
            let peak = f32::from_bits(if i == 2 {
                r.clipped.swap(0, Relaxed)
            } else {
                r.peaks[i].swap(0, Relaxed)
            });
            if peak > held[i].0 || now.duration_since(held[i].1).as_secs_f32() >= 1. {
                held[i] = (peak, now);
            }
            if i == 2 {
                break;
            }
            level[i] = (level[i] * release).max(peak);
            let db = util::gain_to_db(level[i]);
            let hold = util::gain_to_db(held[i].0);
            text(
                canvas,
                12.,
                28. + 16. * i as f32,
                if i == 0 { "L" } else { "R" },
                11.,
                p.text,
            );
            let mut prev = -60.;
            for k in 0..32 {
                let threshold = match k {
                    0..=9 => -51. + k as f32 * 3.,
                    10..=17 => -24. + (k - 9) as f32 * 1.5,
                    _ => -12. + (k - 17) as f32 * 6. / 7.,
                };
                let active = db >= threshold || (hold > prev && (hold <= threshold || k == 31));
                let idx = if !active {
                    0
                } else if k >= 31 {
                    4
                } else if k >= 24 {
                    3
                } else if k >= 16 {
                    2
                } else {
                    1
                };
                paths[idx].rect(
                    b.x + (32. + 8. * k as f32) * s,
                    b.y + (24. + 16. * i as f32) * s,
                    6. * s,
                    8. * s,
                );
                prev = threshold;
            }
        }
        paths[0].rect(b.x + 296. * s, b.y + 8. * s, s, 48. * s);
        for (path, c) in paths.iter().zip([
            p.surface.mix(p.text, 0.08),
            p.primary.mix(p.surface, 0.25),
            p.primary,
            p.secondary,
            palette::Rgb(255, 131, 110),
        ]) {
            canvas.fill_path(path, &vg::Paint::color(color(c)));
        }
        self.level.set(level);
        self.held.set(held);
        let current = lufs(r.short.load(Relaxed));
        text(
            canvas,
            348.,
            11.,
            if g.bypass.value() {
                "BYPASSED"
            } else if g.delta_active.value() {
                "DELTA"
            } else {
                "LUFS-S"
            },
            10.,
            p.muted_text,
        );
        let value = if current.is_finite() && current > -100. {
            format!("{current:.1}")
        } else {
            "—".into()
        };
        text(canvas, 348., 29., &value, 19., p.selection);
        let clip = if !g.clip.value() || g.bypass.value() || g.delta_active.value() {
            "CLIP OFF".into()
        } else {
            format!("CLIP {:.1} dB", util::gain_to_db(held[2].0.max(1.)))
        };
        text(
            canvas,
            348.,
            50.,
            &clip,
            10.,
            if held[2].0 > 1. {
                p.secondary
            } else {
                p.muted_text
            },
        );
    }
}
pub(super) fn header(cx: &mut Context) {
    let global = Data::params.map(|p| p.global.clone());
    HStack::new(cx,|cx|{
        Mark.build(cx, |_|{}).size(Pixels(48.)).on_press(|_|open_plugin_url());
        VStack::new(cx,|cx|{
            Label::new(cx,"SPECTRATA").class("wordmark");
            Label::new(cx,"POLARITY  /  SPECTRAL DYNAMICS").class("signature");
        }).class("brand").on_press(|_|open_plugin_url());
        VStack::new(cx,|cx|{
            Label::new(cx,"CURVE PRESET").class("caption");
            HStack::new(cx,|cx|{
                curve_preset_picklist(cx);
                for (dir,t) in [(-1,"<"),(1,">")]{
                    Button::new(cx,move |cx|{
                        let n=ExportUiModel::curve_preset_options.get(cx).len()-1;
                        if n>0{
                            let i=ExportUiModel::selected_curve_preset_index.get(cx);
                            let next=if dir==1{i%n+1}else if i<=1{n}else{i-1};
                            cx.emit(CurvePresetEvent::Apply(next));
                        }
                    },move |cx|Label::new(cx,t)).class("step").disabled(ExportUiModel::curve_learning);
                }
            }).class("preset-row");
        }).class("presets");
        VStack::new(cx,settings::gear).class("gear-slot");
        let now=MatchInstant::now();
        layout::help(Meters{params:Data::params.get(cx),font:Cell::new(None),level:Cell::new([0.;2]),held:Cell::new([(0.,now);3]),last:Cell::new(now)}
            .build(cx,|_|{}).class("meters"),"Output sample peaks and three-second LUFS-S. Right-click to reset MAX-S, clip and peak hold.");
        VStack::new(cx,|cx|{
            Label::new(cx,"WET GAIN").class("caption");
            Dial::new(cx,global,|p|&p.output_gain,false);
        }).class("out-value");
        VStack::new(cx,|cx|{
            Label::new(cx,"MIX").class("caption");
            Dial::new(cx,global,|p|&p.dry_wet_ratio,false);
        }).class("out-value");
        VStack::new(cx,|cx|{
            HStack::new(cx,|cx|{
                layout::help(ParamButton::new(cx,global,|p|&p.automatic).with_label("AUTO").width(Pixels(48.)),
                    "Learn wet compensation over five seconds. Relearn after sound changes or right-click. Manual wet gain remains independent.")
                    .on_mouse_down(|cx,b|if b==MouseButton::Right{Data::params.get(cx).readings.relearn.store(true,Relaxed);});
                layout::help(ParamButton::new(cx,global,|p|&p.delta_active).with_label("Δ").width(Pixels(32.)).name("Delta audition"),"Audition the original dry-minus-processed difference.");
                layout::help(ParamButton::new(cx,global,|p|&p.clip).with_label("CLIP").width(Pixels(48.)),"Hard clip the mixed signal at 0 dBFS. Inactive during Delta and Bypass.");
                layout::help(ParamButton::new(cx,global,|p|&p.bypass).with_label("⏻").class("power").width(Pixels(28.)).name("Bypass"),"Bypass processing.");
            }).class("actions");
            HStack::new(cx,|cx|{
                Dial::new(cx,global,|p|&p.target,false).width(Pixels(80.));
                layout::help(Button::new(cx,|cx|cx.emit(Normalize),|cx|Label::new(cx,"NORM MAX-S")).width(Pixels(84.))
                .disabled(Data::params.map(|p|normalize(p).is_err())),
                "Set wet gain once from the maximum three-second loudness. Requires 100% wet, available peak headroom and three seconds of audio. Right-click the meter to reset.");
            }).class("actions");
        }).class("out-actions");
    }).class("header-bar");
}
pub(super) fn legend(cx: &mut Context) {
    HStack::new(cx, |cx| {
        Label::new(
            cx,
            CurveEditor::eq.map(|eq| {
                if *eq {
                    "STATIC EQ   /   ALL BANDS"
                } else {
                    "LIVE   /   SPECTRAL COMPRESSION"
                }
            }),
        )
        .class("legend-title");
        Label::new(cx, "━━  INPUT").class("legend-input");
        Label::new(
            cx,
            CurveEditor::eq.map(|eq| {
                if *eq {
                    "━━  EQ RESPONSE"
                } else {
                    "━━  THRESHOLD"
                }
            }),
        )
        .class("legend-curve");
        Element::new(cx).width(Stretch(1.));
        Binding::new(cx, CurveEditor::eq, |cx, eq| {
            if eq.get(cx) {
                Binding::new(cx, CurveEditor::band, |cx, i| {
                    let i = i.get(cx);
                    Label::new(
                        cx,
                        Data::params.map(move |p| {
                            let band = &p.threshold.eq_points[i];
                            if !band.enabled.value() {
                                return String::new();
                            }
                            let b = band.point();
                            let value = if !b.enabled {
                                "BYPASS".into()
                            } else if b.shape.cut() {
                                format!("{} dB/oct", b.slope * 12)
                            } else if b.shape.gain() {
                                format!("{:+.1} dB", b.gain_db)
                            } else {
                                format!("Q {:.2}", b.q)
                            };
                            format!(
                                "{:02} / {}   {:.0} Hz   {}    ",
                                i + 1,
                                b.shape.label().to_uppercase(),
                                b.frequency,
                                value
                            )
                        }),
                    )
                    .class("legend-title")
                    .width(Auto);
                });
            } else {
                Label::new(
                    cx,
                    Data::params.map(|p| {
                        format!(
                            "UP {:+.1} dB   DOWN {:+.1} dB    ",
                            p.readings.up.load(Relaxed),
                            p.readings.down.load(Relaxed)
                        )
                    }),
                )
                .width(Auto);
            }
        });
        Label::new(
            cx,
            Data::params.map(|p| {
                let r = &p.readings;
                let peak = lufs(r.max.load(Relaxed));
                let mut status = if p.global.automatic.value() {
                    if r.learning.load(Relaxed) {
                        "AUTO LEARNING    ".into()
                    } else {
                        format!("AUTO {:+.1} dB    ", r.compensation.load(Relaxed))
                    }
                } else {
                    String::new()
                };
                if peak.is_finite() {
                    status.push_str(&format!("MAX-S  {peak:.1} LUFS"));
                }
                status
            }),
        )
        .class("meter-state");
    })
    .class("legend")
    .toggle_class("eq", CurveEditor::eq);
}

#[test]
fn normalize_checks_measurement_and_headroom() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let p = crate::SpectralCompressor::default().params;
            assert!(normalize(&p).is_err());
            p.readings
                .max
                .store(10f32.powf((-18. + 0.691) / 10.), Relaxed);
            p.readings.ceiling.store(0.1, Relaxed);
            assert!((util::gain_to_db(normalize(&p).unwrap()) - 4.).abs() < 0.001);
            p.readings.ceiling.store(0.9, Relaxed);
            assert!(normalize(&p).is_err());
        })
        .unwrap()
        .join()
        .unwrap();
}
