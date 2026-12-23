//! Prototype-style track and separate editable value, using NIH host gestures.
use super::*;
use nih_plug_vizia::widgets::param_base::ParamWidgetBase;
use nih_plug_vizia::widgets::util::ModifiersExt;

#[derive(Lens)]
pub(super) struct StripSlider {
    editing: bool,
    param: ParamWidgetBase,
}

#[derive(Debug)]
enum ValueEvent {
    Edit,
    Cancel,
    Submit(String),
}

impl StripSlider {
    pub fn new<L, Params, P, F>(cx: &mut Context, params: L, project: F) -> Handle<'_, Self>
    where
        L: Lens<Target = Params> + Copy,
        Params: 'static,
        P: Param<Plain = f32> + 'static,
        F: Fn(&Params) -> &P + Copy + 'static,
    {
        Self::with_curve(cx, params, project, false)
    }

    pub fn ratio<L, Params, P, F>(cx: &mut Context, params: L, project: F) -> Handle<'_, Self>
    where
        L: Lens<Target = Params> + Copy,
        Params: 'static,
        P: Param<Plain = f32> + 'static,
        F: Fn(&Params) -> &P + Copy + 'static,
    {
        Self::with_curve(cx, params, project, true)
    }

    fn with_curve<L, Params, P, F>(
        cx: &mut Context,
        params: L,
        project: F,
        ratio: bool,
    ) -> Handle<'_, Self>
    where
        L: Lens<Target = Params> + Copy,
        Params: 'static,
        P: Param<Plain = f32> + 'static,
        F: Fn(&Params) -> &P + Copy + 'static,
    {
        Self {
            editing: false,
            param: ParamWidgetBase::new(cx, params, project),
        }
        .build(cx, |cx| {
            HStack::new(cx, |cx| {
                ZStack::new(cx, |cx| {
                    if ratio {
                        RatioTrack::new(cx, params, project).class("strip-track");
                    } else {
                        ParamSlider::new(cx, params, project)
                            .with_label("")
                            .set_style(ParamSliderStyle::FromLeft)
                            .class("strip-track");
                    }
                    HStack::new(cx, |cx| {
                        let value = ParamWidgetBase::make_lens(params, project, move |p| {
                            if ratio {
                                ratio_position(p.unmodulated_plain_value())
                            } else {
                                p.unmodulated_normalized_value()
                            }
                        });
                        Element::new(cx)
                            .class("strip-thumb")
                            .left(value.map(|v| Stretch(*v)))
                            .right(value.map(|v| Stretch(1.0 - *v)))
                            .hoverable(false);
                    })
                    .class("strip-thumb-layer")
                    .hoverable(false);
                })
                .class("strip-track-area");
                Binding::new(cx, StripSlider::editing, move |cx, editing| {
                    let display = ParamWidgetBase::make_lens(params, project, |p| {
                        p.normalized_value_to_string(p.unmodulated_normalized_value(), true)
                    });
                    if editing.get(cx) {
                        Textbox::new(cx, display)
                            .class("strip-value")
                            .on_build(|cx| {
                                cx.emit(TextEvent::StartEdit);
                                cx.emit(TextEvent::SelectAll);
                            })
                            .on_submit(|cx, value, success| {
                                cx.emit(if success {
                                    ValueEvent::Submit(value)
                                } else {
                                    ValueEvent::Cancel
                                });
                            })
                            .on_cancel(|cx| cx.emit(ValueEvent::Cancel));
                    } else {
                        Label::new(cx, display)
                            .class("strip-value")
                            .role(Role::Button)
                            .navigable(true)
                            .on_press(|cx| cx.emit(ValueEvent::Edit));
                    }
                });
            })
            .class("strip-content");
        })
        .class("strip-slider")
    }
}

impl View for StripSlider {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|value: &ValueEvent, meta| {
            match value {
                ValueEvent::Edit if !cx.is_disabled() => self.editing = true,
                ValueEvent::Cancel => self.editing = false,
                ValueEvent::Submit(text) => {
                    if !cx.is_disabled() {
                        if let Some(normalized) = self.param.string_to_normalized_value(text) {
                            if normalized.is_finite() {
                                self.param.begin_set_parameter(cx);
                                self.param
                                    .set_normalized_value(cx, normalized.clamp(0.0, 1.0));
                                self.param.end_set_parameter(cx);
                            }
                        }
                    }
                    self.editing = false;
                }
                _ => {}
            }
            meta.consume();
        });
    }
}

/// Editor-only mapping: about 47% of the travel is available for 1:1–4:1.
/// The actual parameter's normalization is deliberately left untouched.
fn ratio_position(ratio: f32) -> f32 {
    (ratio.clamp(1.0, 500.0).ln() / 500.0_f32.ln()).sqrt()
}

fn position_ratio(position: f32) -> f32 {
    500.0_f32.powf(position.clamp(0.0, 1.0).powi(2))
}

struct RatioTrack {
    param: ParamWidgetBase,
    dragging: bool,
    last_x: f32,
    position: f32,
    scroll: f32,
}

impl RatioTrack {
    fn new<L, Params, P, F>(cx: &mut Context, params: L, project: F) -> Handle<'_, Self>
    where
        L: Lens<Target = Params> + Copy,
        Params: 'static,
        P: Param<Plain = f32> + 'static,
        F: Fn(&Params) -> &P + Copy + 'static,
    {
        Self {
            param: ParamWidgetBase::new(cx, params, project),
            dragging: false,
            last_x: 0.0,
            position: 0.0,
            scroll: 0.0,
        }
        .build(cx, |cx| {
            ZStack::new(cx, |cx| {
                Element::new(cx)
                    .class("fill")
                    .width(ParamWidgetBase::make_lens(params, project, |p| {
                        Percentage(100.0 * ratio_position(p.unmodulated_plain_value()))
                    }))
                    .height(Stretch(1.0))
                    .hoverable(false);
                let modulation = ParamWidgetBase::make_lens(params, project, |p| {
                    let start = ratio_position(p.unmodulated_plain_value());
                    let end = ratio_position(p.modulated_plain_value());
                    (start.min(end), (end - start).abs())
                });
                Element::new(cx)
                    .class("fill")
                    .class("fill--modulation")
                    .left(modulation.map(|(start, _)| Percentage(start * 100.0)))
                    .width(modulation.map(|(_, width)| Percentage(width * 100.0)))
                    .height(Stretch(1.0))
                    .hoverable(false);
            })
            .hoverable(false);
        })
        .role(Role::Slider)
        .navigable(true)
    }

    fn set_position(&self, cx: &mut EventContext, position: f32) {
        self.param
            .set_normalized_value(cx, self.param.preview_normalized(position_ratio(position)));
    }

    fn finish(&mut self, cx: &mut EventContext) {
        if self.dragging {
            self.dragging = false;
            cx.release();
            cx.set_active(false);
            self.param.end_set_parameter(cx);
        }
    }

    fn reset(&self, cx: &mut EventContext) {
        self.param.begin_set_parameter(cx);
        self.param
            .set_normalized_value(cx, self.param.default_normalized_value());
        self.param.end_set_parameter(cx);
    }
}

impl View for RatioTrack {
    fn element(&self) -> Option<&'static str> {
        Some("param-slider")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        if cx.is_disabled() {
            return;
        }
        event.map(|window, meta| match window {
            WindowEvent::MouseDown(MouseButton::Left)
            | WindowEvent::MouseTripleClick(MouseButton::Left) => {
                if self.dragging {
                    self.finish(cx);
                } else if cx.modifiers().alt() {
                    cx.emit(ValueEvent::Edit);
                } else if cx.modifiers().command() {
                    self.reset(cx);
                } else {
                    self.dragging = true;
                    self.last_x = cx.mouse().cursorx;
                    self.position = ratio_position(self.param.unmodulated_plain_value());
                    cx.capture();
                    cx.focus();
                    cx.set_active(true);
                    self.param.begin_set_parameter(cx);
                    if !cx.modifiers().shift() {
                        self.position = ((self.last_x - cx.bounds().x) / cx.bounds().w.max(1.0))
                            .clamp(0.0, 1.0);
                        self.set_position(cx, self.position);
                    }
                }
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left)
            | WindowEvent::MouseDown(MouseButton::Right) => {
                self.finish(cx);
                self.reset(cx);
                meta.consume();
            }
            WindowEvent::MouseMove(x, _) if self.dragging && x.is_finite() => {
                let width = cx.bounds().w.max(1.0);
                self.position = if cx.modifiers().shift() {
                    (self.position + (*x - self.last_x) * 0.1 / width).clamp(0.0, 1.0)
                } else {
                    ((*x - cx.bounds().x) / width).clamp(0.0, 1.0)
                };
                self.last_x = *x;
                self.set_position(cx, self.position);
                meta.consume();
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.dragging => {
                self.finish(cx);
                meta.consume();
            }
            WindowEvent::MouseScroll(_, y) => {
                self.scroll += y;
                let steps = self.scroll.trunc();
                self.scroll -= steps;
                if steps != 0.0 {
                    let position = if self.dragging {
                        self.position
                    } else {
                        ratio_position(self.param.unmodulated_plain_value())
                    };
                    self.position = (position
                        + steps * if cx.modifiers().shift() { 0.001 } else { 0.01 })
                    .clamp(0.0, 1.0);
                    if !self.dragging {
                        self.param.begin_set_parameter(cx);
                    }
                    self.set_position(cx, self.position);
                    if !self.dragging {
                        self.param.end_set_parameter(cx);
                    }
                }
                meta.consume();
            }
            WindowEvent::KeyDown(
                Code::ArrowLeft | Code::ArrowDown | Code::ArrowRight | Code::ArrowUp,
                _,
            ) => {
                let up = matches!(
                    window,
                    WindowEvent::KeyDown(Code::ArrowRight | Code::ArrowUp, _)
                );
                let step = if cx.modifiers().shift() { 0.001 } else { 0.01 };
                let position = ratio_position(self.param.unmodulated_plain_value())
                    + if up { step } else { -step };
                if !self.dragging {
                    self.param.begin_set_parameter(cx);
                }
                self.position = position.clamp(0.0, 1.0);
                self.set_position(cx, self.position);
                if !self.dragging {
                    self.param.end_set_parameter(cx);
                }
                meta.consume();
            }
            WindowEvent::KeyDown(Code::Escape, _) if self.dragging => {
                self.finish(cx);
                meta.consume();
            }
            _ => {}
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_travel_is_monotonic_invertible_and_favors_low_ratios() {
        let mut previous = 0.0;
        for i in 0..=1000 {
            let position = i as f32 / 1000.0;
            let ratio = position_ratio(position);
            assert!(ratio >= previous);
            assert!((ratio_position(ratio) - position).abs() < 0.0001);
            previous = ratio;
        }
        assert_eq!(position_ratio(0.0), 1.0);
        assert_eq!(position_ratio(1.0), 500.0);
        assert!((0.46..0.49).contains(&ratio_position(4.0)));
    }
}
