//! Host-aware rotary and compact number editor.
use super::*;
use nih_plug_vizia::vizia::vg;
use nih_plug_vizia::widgets::param_base::ParamWidgetBase;
use nih_plug_vizia::widgets::util::ModifiersExt;

#[derive(Lens)]
pub(super) struct Dial {
    param: ParamWidgetBase,
    dragging: bool,
    last_y: f32,
    drag_value: f32,
    scroll: f32,
    rotary: bool,
    editing: bool,
    moved: bool,
}

#[derive(Debug)]
struct EnterValue(String);
struct EditNumber;

impl Dial {
    pub fn new<L, T, F>(cx: &mut Context, params: L, project: F, rotary: bool) -> Handle<'_, Self>
    where
        L: Lens<Target = T> + Copy,
        T: 'static,
        F: Fn(&T) -> &FloatParam + Copy + 'static,
    {
        let param = ParamWidgetBase::new(cx, params, project);
        let name = param.name().to_owned();
        Self {
            param,
            rotary,
            editing: false,
            moved: false,
            dragging: false,
            last_y: 0.,
            drag_value: 0.,
            scroll: 0.,
        }
        .build(cx, |cx| {
            Binding::new(cx, Dial::editing, move |cx, editing| {
                let display = ParamWidgetBase::make_lens(params, project, |p| {
                    p.normalized_value_to_string(p.unmodulated_normalized_value(), true)
                });
                if editing.get(cx) {
                    Textbox::new(cx, display)
                        .class("dial-value")
                        .on_build(|cx| {
                            cx.emit(TextEvent::StartEdit);
                            cx.emit(TextEvent::SelectAll);
                        })
                        .on_submit(|cx, value, ok| {
                            cx.emit(EnterValue(if ok { value } else { String::new() }))
                        })
                        .on_cancel(|cx| cx.emit(EnterValue(String::new())));
                } else if rotary {
                    Label::new(cx, display)
                        .class("dial-value")
                        .on_press(|cx| cx.emit(EditNumber));
                } else {
                    Label::new(cx, display).class("dial-value").hoverable(false);
                }
            });
        })
        .bind(
            ParamWidgetBase::make_lens(params, project, |p| p.modulated_normalized_value()),
            |mut h, _| h.needs_redraw(),
        )
        .class(if rotary { "rotary" } else { "number" })
        .name(&name)
        .role(Role::Slider)
        .navigable(true)
    }

    fn finish(&mut self, cx: &mut EventContext) {
        if self.dragging {
            self.dragging = false;
            cx.release();
            cx.set_active(false);
            self.param.end_set_parameter(cx);
        }
    }

    fn set(&self, cx: &mut EventContext, value: f32) {
        if !value.is_finite() {
            return;
        }
        self.param.begin_set_parameter(cx);
        self.param.set_normalized_value(cx, value.clamp(0.0, 1.0));
        self.param.end_set_parameter(cx);
    }
}

impl View for Dial {
    fn element(&self) -> Option<&'static str> {
        Some("dial")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &EditNumber, meta| {
            self.editing = true;
            meta.consume();
        });
        if cx.is_disabled() {
            return;
        }
        event.map(|value: &EnterValue, meta| {
            self.editing = false;
            if !value.0.is_empty() {
                if let Some(normalized) = self.param.string_to_normalized_value(&value.0) {
                    self.set(cx, normalized);
                }
            }
            meta.consume();
        });
        event.map(|window, meta| match window {
            WindowEvent::MouseDown(MouseButton::Left)
            | WindowEvent::MouseTripleClick(MouseButton::Left)
                if meta.target == cx.current() =>
            {
                if self.dragging {
                    self.finish(cx);
                } else if cx.modifiers().command() {
                    self.set(cx, self.param.default_normalized_value());
                } else {
                    self.dragging = true;
                    self.moved = false;
                    self.last_y = cx.mouse().cursory;
                    self.drag_value = self.param.unmodulated_normalized_value();
                    cx.capture();
                    cx.focus();
                    cx.set_active(true);
                    self.param.begin_set_parameter(cx);
                }
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left)
            | WindowEvent::MouseDown(MouseButton::Right)
                if meta.target == cx.current() =>
            {
                self.finish(cx);
                self.set(cx, self.param.default_normalized_value());
                meta.consume();
            }
            WindowEvent::MouseMove(_, y) if self.dragging && y.is_finite() => {
                // Host parameter updates can lag multiple pointer events. Accumulate
                // locally so every movement contributes, including at small buffers.
                if !self.moved && (self.last_y - *y).abs() < cx.scale_factor() {
                    return;
                }
                self.moved = true;
                self.drag_value = drag_value(
                    self.drag_value,
                    (self.last_y - *y) / cx.scale_factor(),
                    cx.modifiers().shift(),
                );
                self.last_y = *y;
                self.param.set_normalized_value(cx, self.drag_value);
                meta.consume();
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.dragging => {
                if !self.moved && !self.rotary {
                    self.editing = true;
                }
                self.finish(cx);
                meta.consume();
            }
            WindowEvent::MouseScroll(_, y) if meta.target == cx.current() => {
                self.scroll += y;
                let steps = self.scroll.trunc();
                self.scroll -= steps;
                if steps != 0.0 {
                    let step = if cx.modifiers().shift() { 0.001 } else { 0.01 };
                    if self.dragging {
                        self.drag_value = (self.drag_value + steps * step).clamp(0.0, 1.0);
                        self.param.set_normalized_value(cx, self.drag_value);
                    } else {
                        self.set(cx, self.param.unmodulated_normalized_value() + steps * step);
                    }
                }
                meta.consume();
            }
            WindowEvent::KeyDown(Code::Escape, _) if self.dragging => {
                self.finish(cx);
                meta.consume();
            }
            WindowEvent::KeyDown(Code::ArrowUp, _) if meta.target == cx.current() => {
                self.set(cx, self.param.unmodulated_normalized_value() + 0.01);
                meta.consume();
            }
            WindowEvent::KeyDown(Code::ArrowDown, _) if meta.target == cx.current() => {
                self.set(cx, self.param.unmodulated_normalized_value() - 0.01);
                meta.consume();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        if !self.rotary {
            return;
        }
        let b = cx.bounds();
        let scale = cx.scale_factor();
        let (x, y, r) = (b.x + b.w / 2., b.y + 48. * scale, 39.0 * scale);
        let start = std::f32::consts::PI * 0.75;
        let sweep = std::f32::consts::PI * 1.5;
        let value = self.param.modulated_normalized_value().clamp(0.0, 1.0);
        let palette = settings::Settings::visible.get(cx);
        let color = |rgb: palette::Rgb| vg::Color::rgb(rgb.0, rgb.1, rgb.2);
        let stroke = |canvas: &mut Canvas, end: f32, rgb: palette::Rgb| {
            let mut path = vg::Path::new();
            // A short polyline avoids backend-specific arc direction conventions.
            for i in 0..=48 {
                let angle = start + end * i as f32 / 48.0;
                let (px, py) = (x + r * angle.cos(), y + r * angle.sin());
                if i == 0 {
                    path.move_to(px, py);
                } else {
                    path.line_to(px, py);
                }
            }
            canvas.stroke_path(
                &path,
                &vg::Paint::color(color(rgb))
                    .with_line_width(2.0 * scale)
                    .with_line_cap(vg::LineCap::Round),
            );
        };
        for i in 0..=24 {
            let a = start + sweep * i as f32 / 24.;
            let mut tick = vg::Path::new();
            tick.move_to(x + 42. * scale * a.cos(), y + 42. * scale * a.sin());
            let outer = if i % 6 == 0 { 47. } else { 44. };
            tick.line_to(x + outer * scale * a.cos(), y + outer * scale * a.sin());
            canvas.stroke_path(
                &tick,
                &vg::Paint::color(color(palette.muted_text)).with_line_width(scale),
            );
        }
        for (radius, light, dark) in [
            (36., 0.02, 0.),
            (33., 0.36, 0.06),
            (30., 0., 0.),
            (28., 0.24, 0.055),
        ] {
            let mut disk = vg::Path::new();
            disk.circle(x, y, radius * scale);
            let tint = |v| color(palette.surface.mix(palette.text, v));
            canvas.fill_path(
                &disk,
                &vg::Paint::linear_gradient(
                    x,
                    y - radius * scale,
                    x,
                    y + radius * scale,
                    tint(light),
                    tint(dark),
                ),
            );
        }
        stroke(canvas, sweep, palette.surface.mix(palette.text, 0.04));
        if value > 0.0 {
            stroke(canvas, sweep * value, palette.primary);
        }
        let angle = start + sweep * value;
        let mut pointer = vg::Path::new();
        pointer.move_to(
            x + 16.0 * scale * angle.cos(),
            y + 16.0 * scale * angle.sin(),
        );
        pointer.line_to(
            x + 27.0 * scale * angle.cos(),
            y + 27.0 * scale * angle.sin(),
        );
        canvas.stroke_path(
            &pointer,
            &vg::Paint::color(color(palette.text))
                .with_line_width(1.5 * scale)
                .with_line_cap(vg::LineCap::Round),
        );
    }
}

/// One full sweep takes 100 logical points; Shift retains tenfold precision.
fn drag_value(value: f32, delta: f32, fine: bool) -> f32 {
    (value + delta * if fine { 0.001 } else { 0.01 }).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::drag_value;

    #[test]
    fn drag_accumulates_without_waiting_for_host_updates() {
        let mut value = 1.0;
        for _ in 0..100 {
            value = drag_value(value, -1.0, false);
        }
        assert!(value < 0.00001);
        assert!((drag_value(1.0, -100.0, true) - 0.9).abs() < 0.00001);
        assert_eq!(drag_value(0.0, -20.0, false), 0.0);
        assert_eq!(drag_value(1.0, 20.0, false), 1.0);
        assert!((drag_value(0.0, 1.0, false) - 0.01).abs() < 0.00001);
    }
}
