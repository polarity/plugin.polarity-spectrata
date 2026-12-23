//! Header tempo and one-shot musical timing shortcuts.
use super::*;
use crate::tempo;
use std::sync::atomic::Ordering;

#[derive(Lens)]
pub(super) struct TempoModel {
    bpm: f32,
    host: bool,
    text: String,
    host_tempo: Arc<AtomicF32>,
    params: Arc<SpectralCompressorParams>,
    gui_context: Arc<dyn GuiContext>,
}

enum TempoEvent {
    Poll,
    Manual(String),
    Note { attack: bool, denominator: u32 },
}

impl TempoModel {
    pub fn new(cx: &mut Context, data: &Data, gui_context: Arc<dyn GuiContext>) {
        let host_bpm = Self::read_host_bpm(gui_context.as_ref(), &data.host_tempo);
        let bpm = if host_bpm > 0.0 {
            host_bpm
        } else {
            tempo::manual_bpm(data.params.manual_bpm.load(Ordering::Relaxed))
        };
        Self {
            bpm,
            host: host_bpm > 0.0,
            text: format!("{bpm:.2}"),
            host_tempo: data.host_tempo.clone(),
            params: data.params.clone(),
            gui_context,
        }
        .build(cx);
        cx.emit(TempoEvent::Poll);
    }

    fn read_host_bpm(context: &dyn GuiContext, host_tempo: &AtomicF32) -> f32 {
        // The standalone wrapper supplies a synthetic 120 BPM transport by default.
        // It is not project tempo and must not lock the manual BPM field.
        if context.plugin_api() == PluginApi::Standalone {
            0.0
        } else {
            host_tempo.load(Ordering::Relaxed)
        }
    }

    fn refresh(&mut self) {
        let host = Self::read_host_bpm(self.gui_context.as_ref(), &self.host_tempo);
        self.host = host > 0.0;
        let bpm = if self.host {
            host
        } else {
            tempo::manual_bpm(self.params.manual_bpm.load(Ordering::Relaxed))
        };
        if self.bpm != bpm {
            self.bpm = bpm;
            self.text = format!("{bpm:.2}");
        }
    }
}

impl Model for TempoModel {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|event: &TempoEvent, meta| {
            match event {
                TempoEvent::Poll => {
                    self.refresh();
                    cx.schedule_emit(
                        TempoEvent::Poll,
                        MatchInstant::now() + MatchDuration::from_millis(250),
                    );
                }
                TempoEvent::Manual(text) => {
                    self.refresh();
                    if !self.host {
                        if let Ok(bpm) = text.trim().parse::<f32>() {
                            if bpm.is_finite() && (20.0..=400.0).contains(&bpm) {
                                self.params.manual_bpm.store(bpm, Ordering::Relaxed);
                                self.refresh();
                            }
                        }
                    }
                    // Also restore the displayed value after invalid input.
                    self.text = format!("{:.2}", self.bpm);
                }
                TempoEvent::Note {
                    attack,
                    denominator,
                } => {
                    // Read the latest transport at click time, independently of display polling.
                    self.refresh();
                    if let Some(ms) = tempo::note_ms(self.bpm, *denominator) {
                        let param = if *attack {
                            &self.params.global.compressor_attack_ms
                        } else {
                            &self.params.global.compressor_release_ms
                        };
                        let setter = ParamSetter::new(self.gui_context.as_ref());
                        setter.begin_set_parameter(param);
                        setter.set_parameter(param, ms);
                        setter.end_set_parameter(param);
                        cx.emit(RawParamEvent::ParametersChanged);
                    }
                }
            }
            meta.consume();
        });
    }
}

pub(super) fn header(cx: &mut Context) {
    layout::help(HStack::new(cx, |cx| {
        Label::new(cx, "BPM").class("output-label");
        // Rebuild only when the source changes, so polling cannot interrupt manual entry.
        Binding::new(cx, TempoModel::host, |cx, host| {
            if host.get(cx) {
                Label::new(cx, TempoModel::text).class("tempo-value");
            } else {
                Textbox::new(cx, TempoModel::text)
                    .class("tempo-value").name("Manual BPM (20–400)")
                    .on_focus_in(|cx| cx.emit(TextEvent::SelectAll))
                    .on_submit(|cx, text, success| {
                        if success { cx.emit(TempoEvent::Manual(text)); }
                        cx.emit(TextEvent::EndEdit);
                    });
            }
        });
        Label::new(cx, TempoModel::host.map(|host| if *host { "HOST" } else { "MANUAL" }))
            .class("tempo-source");
    }).class("tempo-control"), "Note buttons use the current BPM to set Attack or Release in milliseconds once. HOST follows project tempo; without host tempo, enter 20–400 BPM manually. Manual BPM is saved with this instance. Later tempo changes do not retime existing values.");
}

pub(super) fn notes(cx: &mut Context, attack: bool) {
    let denominators = if attack {
        [128, 64, 32, 16]
    } else {
        [16, 8, 4, 2]
    };
    HStack::new(cx, |cx| {
        for denominator in denominators {
            Button::new(
                cx,
                move |cx| {
                    cx.emit(TempoEvent::Note {
                        attack,
                        denominator,
                    })
                },
                move |cx| Label::new(cx, &format!("1/{denominator}")),
            )
            .class("note-button")
            .name(&format!(
                "Set {} to 1/{denominator} note",
                if attack { "Attack" } else { "Release" }
            ))
            .disabled(TempoModel::bpm.map(move |bpm| tempo::note_ms(*bpm, denominator).is_none()));
        }
    })
    .class("note-buttons");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct HostLog {
        open: Option<ParamPtr>,
        values: Vec<(ParamPtr, f32)>,
        ends: usize,
    }

    #[derive(Default)]
    struct TestHost(Mutex<HostLog>, Option<PluginApi>);

    impl GuiContext for TestHost {
        fn plugin_api(&self) -> PluginApi {
            self.1.unwrap_or(PluginApi::Clap)
        }
        fn request_resize(&self) -> bool {
            true
        }
        unsafe fn raw_begin_set_parameter(&self, param: ParamPtr) {
            assert!(self.0.lock().unwrap().open.replace(param).is_none());
        }
        unsafe fn raw_set_parameter_normalized(&self, param: ParamPtr, value: f32) {
            let mut log = self.0.lock().unwrap();
            assert_eq!(log.open, Some(param));
            log.values.push((param, value));
        }
        unsafe fn raw_end_set_parameter(&self, param: ParamPtr) {
            let mut log = self.0.lock().unwrap();
            assert_eq!(log.open.take(), Some(param));
            log.ends += 1;
        }
        fn get_state(&self) -> PluginState {
            unimplemented!()
        }
        fn set_state(&self, _: PluginState) {
            unimplemented!()
        }
    }

    #[test]
    fn standalone_synthetic_tempo_does_not_lock_manual_bpm_or_shortcuts() {
        let plugin = SpectralCompressor::default();
        plugin.host_tempo.store(120.0, Ordering::Relaxed);
        let host = Arc::new(TestHost(Mutex::default(), Some(PluginApi::Standalone)));
        assert_eq!(
            TempoModel::read_host_bpm(host.as_ref(), &plugin.host_tempo),
            0.0
        );
        let mut model = TempoModel {
            bpm: 120.0,
            host: false,
            text: "120.00".into(),
            host_tempo: plugin.host_tempo.clone(),
            params: plugin.params.clone(),
            gui_context: host.clone(),
        };
        let mut cx = Context::default();
        for action in [
            TempoEvent::Manual("100".into()),
            TempoEvent::Note {
                attack: false,
                denominator: 8,
            },
        ] {
            let mut event = Event::new(action);
            cx.with_current(Entity::root(), |cx| {
                model.event(&mut EventContext::new(cx), &mut event)
            });
        }
        model.refresh();
        assert!(!model.host);
        assert_eq!(model.bpm, 100.0);
        assert_eq!(plugin.params.manual_bpm.load(Ordering::Relaxed), 100.0);
        let log = host.0.lock().unwrap();
        assert_eq!(log.ends, 1);
        assert!(log.open.is_none());
        let release = &plugin.params.global.compressor_release_ms;
        assert_eq!(log.values[0].0, release.as_ptr());
        assert!((release.preview_plain(log.values[0].1) - 300.0).abs() < 0.11);
        for api in [PluginApi::Clap, PluginApi::Vst3] {
            let daw = TestHost(Mutex::default(), Some(api));
            assert_eq!(TempoModel::read_host_bpm(&daw, &plugin.host_tempo), 120.0);
        }
    }

    #[test]
    fn host_fallback_shortcuts_and_saved_state_preserve_existing_parameters() {
        let plugin = SpectralCompressor::default();
        let host = Arc::new(TestHost::default());
        let mut model = TempoModel {
            bpm: 120.0,
            host: false,
            text: "120.00".into(),
            host_tempo: plugin.host_tempo.clone(),
            params: plugin.params.clone(),
            gui_context: host.clone(),
        };
        let mut cx = Context::default();
        let mut send = |model: &mut TempoModel, action| {
            let mut event = Event::new(action);
            cx.with_current(Entity::root(), |cx| {
                model.event(&mut EventContext::new(cx), &mut event);
            });
        };
        send(&mut model, TempoEvent::Manual("100".into()));
        assert_eq!(model.bpm, 100.0);
        for input in ["nan", "inf", "0", "401", "text"] {
            send(&mut model, TempoEvent::Manual(input.into()));
            assert_eq!(model.bpm, 100.0);
        }
        plugin.host_tempo.store(150.0, Ordering::Relaxed);
        send(&mut model, TempoEvent::Manual("90".into()));
        assert!(model.host);
        assert_eq!(model.bpm, 150.0);
        assert_eq!(plugin.params.manual_bpm.load(Ordering::Relaxed), 100.0);
        send(
            &mut model,
            TempoEvent::Note {
                attack: true,
                denominator: 32,
            },
        );
        plugin.host_tempo.store(0.0, Ordering::Relaxed);
        send(
            &mut model,
            TempoEvent::Note {
                attack: false,
                denominator: 8,
            },
        );
        assert!(!model.host);
        assert_eq!(model.bpm, 100.0);
        let log = host.0.lock().unwrap();
        assert_eq!(log.ends, 2);
        assert!(log.open.is_none());
        let attack = &plugin.params.global.compressor_attack_ms;
        let release = &plugin.params.global.compressor_release_ms;
        assert_eq!(log.values[0].0, attack.as_ptr());
        assert!((attack.preview_plain(log.values[0].1) - 50.0).abs() < 0.11);
        assert_eq!(log.values[1].0, release.as_ptr());
        assert!((release.preview_plain(log.values[1].1) - 300.0).abs() < 0.11);
        // Tempo changes alone never set Attack/Release.
        plugin.host_tempo.store(80.0, Ordering::Relaxed);
        model.refresh();
        assert_eq!(log.values.len(), 2);

        let fields = plugin.params.serialize_fields();
        let restored = SpectralCompressor::default();
        restored.params.deserialize_fields(&fields);
        assert_eq!(restored.params.manual_bpm.load(Ordering::Relaxed), 100.0);
        assert_eq!(restored.host_tempo.load(Ordering::Relaxed), 0.0);
        let legacy = SpectralCompressor::default();
        let mut old_fields = fields.clone();
        old_fields.remove("manual-bpm");
        legacy.params.deserialize_fields(&old_fields);
        assert_eq!(legacy.params.manual_bpm.load(Ordering::Relaxed), 120.0);
        assert!(!plugin
            .params
            .param_map()
            .iter()
            .any(|(id, _, _)| id.contains("bpm")));
        for param in [
            &plugin.params.compressors.upwards.ratio,
            &plugin.params.compressors.downwards.ratio,
        ] {
            let original = FloatRange::Skewed {
                min: 1.0,
                max: 500.0,
                factor: FloatRange::skew_factor(-2.0),
            };
            for normalized in [0.0, 0.1, 0.25, 0.5, 0.75, 1.0] {
                assert!(
                    (param.preview_plain(normalized) - original.unnormalize(normalized)).abs()
                        < 0.011
                );
            }
        }
    }
}
