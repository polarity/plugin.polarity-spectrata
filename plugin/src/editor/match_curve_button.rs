use std::sync::Arc;

use nih_plug_vizia::vizia::prelude::*;
use nih_plug_vizia::widgets::param_base::ParamWidgetBase;

use crate::GlobalParams;

#[derive(Debug)]
pub enum MatchCurveEvent {
    Toggle,
    Tick(u64),
    ClearRequested,
}

pub struct MatchCurveButton {
    delta_param: ParamWidgetBase,
    bypass_param: ParamWidgetBase,
}

pub struct ClearCurveButton;

impl ClearCurveButton {
    pub fn new<T>(cx: &mut Context, label: impl Res<T> + Clone) -> Handle<'_, Self>
    where
        T: ToString,
    {
        Self.build(cx, |cx| {
            Label::new(cx, label).hoverable(false);
        })
        .class("editor-mode")
    }
}

impl View for ClearCurveButton {
    fn element(&self) -> Option<&'static str> {
        Some("param-button")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event, meta| match window_event {
            WindowEvent::MouseDown(MouseButton::Left)
            | WindowEvent::MouseDoubleClick(MouseButton::Left)
            | WindowEvent::MouseTripleClick(MouseButton::Left) => {
                meta.consume();
                cx.emit(MatchCurveEvent::ClearRequested);
            }
            _ => {}
        });
    }
}

impl MatchCurveButton {
    pub fn new<LGlobal, T>(
        cx: &mut Context,
        global_params: LGlobal,
        label: impl Res<T> + Clone,
    ) -> Handle<'_, Self>
    where
        LGlobal: Lens<Target = Arc<GlobalParams>> + Clone,
        T: ToString,
    {
        Self {
            delta_param: ParamWidgetBase::new(cx, global_params.clone(), |params| {
                &params.delta_active
            }),
            bypass_param: ParamWidgetBase::new(cx, global_params, |params| &params.bypass),
        }
        .build(cx, |cx| {
            Label::new(cx, label).hoverable(false);
        })
        .class("editor-mode")
    }
}

impl View for MatchCurveButton {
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
                if !super::ExportUiModel::curve_learning.get(cx)
                    && self.delta_param.unmodulated_normalized_value() >= 0.5
                {
                    self.delta_param.begin_set_parameter(cx);
                    self.delta_param.set_normalized_value(cx, 0.0);
                    self.delta_param.end_set_parameter(cx);
                }
                if !super::ExportUiModel::curve_learning.get(cx)
                    && self.bypass_param.unmodulated_normalized_value() >= 0.5
                {
                    self.bypass_param.begin_set_parameter(cx);
                    self.bypass_param.set_normalized_value(cx, 0.0);
                    self.bypass_param.end_set_parameter(cx);
                }
                cx.emit(MatchCurveEvent::Toggle);
            }
            _ => {}
        });
    }
}
