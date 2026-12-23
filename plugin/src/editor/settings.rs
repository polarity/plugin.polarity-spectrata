//! Personal display settings. Parameter views stay mounted during live preview.
use super::display::{DisplayFile, DEFAULT_GAIN_RANGE, GAIN_RANGES};
use super::palette::{self, Palette, Rgb, Role as ColorRole, ThemeFile};
use super::theme_service::{BrowserEntry, Notice, Subscription, ThemeService};
use nih_plug_vizia::vizia::{prelude::*, util::IntoCssStr, vg};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

impl nih_plug_vizia::vizia::binding::Data for BrowserEntry {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Clone)]
struct LiveStyles(Rc<Cell<Palette>>);
impl IntoCssStr for LiveStyles {
    fn get_style(&self) -> Result<String, std::io::Error> {
        #[cfg(feature = "hot-reload")]
        let source =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/editor/theme.css"))?;
        #[cfg(not(feature = "hot-reload"))]
        let source = include_str!("theme.css");
        let mut css = palette::stylesheet(&source, self.0.get());
        css.push_str(&palette::stylesheet(
            include_str!("settings.css"),
            self.0.get(),
        ));
        css.push_str(&format!("param-slider .value-entry .selection, textbox .selection {{ background-color: {}40; }}",self.0.get().selection.hex()));
        Ok(css)
    }
}

#[derive(Lens)]
pub(super) struct Settings {
    pub gain_range_db: u8,
    display_message: String,
    pub open: bool,
    picker_open: bool,
    color_list: bool,
    file_open: bool,
    file_save: bool,
    file_path: String,
    file_directory: PathBuf,
    files: Vec<BrowserEntry>,
    file_revision: u64,
    file_replace: bool,
    pub visible: Palette,
    confirmed: ThemeFile,
    role: Option<ColorRole>,
    draft: Rgb,
    hue: f32,
    saturation: f32,
    value: f32,
    hex: String,
    valid: bool,
    pending: bool,
    message: String,
    styles: Rc<Cell<Palette>>,
    subscription: Subscription,
}

#[derive(Debug)]
pub(super) enum Action {
    GainRange(u8),
    Toggle,
    Close,
    Escape,
    Edit(ColorRole),
    Hue(f32),
    Sv(f32, f32),
    Hex(String),
    Accept,
    Cancel,
    Reset,
    Load,
    Save,
    EndDrag,
    FilePath(String),
    FileGo,
    FileUp,
    FileSelect(usize),
    FileSubmit,
    Notice(Notice),
}

impl Settings {
    pub fn build_model(cx: &mut Context) {
        let mut proxy = cx.get_proxy();
        let subscription =
            ThemeService::subscribe(move |notice| proxy.emit(Action::Notice(notice)).is_ok());
        let styles = Rc::new(Cell::new(Palette::default()));
        cx.add_stylesheet(LiveStyles(styles.clone()))
            .expect("Could not load plugin styles");
        Self {
            gain_range_db: DEFAULT_GAIN_RANGE,
            display_message: String::new(),
            open: false,
            picker_open: false,
            color_list: true,
            file_open: false,
            file_save: false,
            file_path: String::new(),
            file_directory: PathBuf::new(),
            files: Vec::new(),
            file_revision: 0,
            file_replace: false,
            visible: Palette::default(),
            confirmed: ThemeFile::new(Palette::default()),
            role: None,
            draft: Palette::default().primary,
            hue: 0.0,
            saturation: 0.0,
            value: 0.0,
            hex: String::new(),
            valid: true,
            pending: false,
            message: String::new(),
            styles,
            subscription,
        }
        .build(cx);

        // Handle dismissal before textbox/slider handlers can consume Escape.
        // The full-window shield intercepts pointer input; this listener also
        // consumes dismissal before controls underneath see a mouse-down.
        cx.add_global_listener(|cx, event| {
            if !Settings::open.get(cx) {
                return;
            }
            event.map(|window, meta| match window {
                WindowEvent::KeyDown(code, key)
                    if *code == Code::Escape || matches!(key, Some(Key::Escape)) =>
                {
                    cx.emit(Action::Escape);
                    meta.consume();
                }
                WindowEvent::MouseUp(MouseButton::Left) => cx.emit(Action::EndDrag),
                WindowEvent::MouseDown(_)
                | WindowEvent::MouseDoubleClick(_)
                | WindowEvent::MouseTripleClick(_) => {
                    let mouse = cx.mouse();
                    let (x, y) = (mouse.cursorx, mouse.cursory);
                    let inside = |cx: &mut EventContext, id: &str| {
                        cx.resolve_entity_identifier(id)
                            .map(|entity| {
                                cx.with_current(entity, |cx| {
                                    let b = cx.bounds();
                                    x >= b.x && x < b.right() && y >= b.y && y < b.bottom()
                                })
                            })
                            .unwrap_or(false)
                    };
                    if inside(cx, "theme-gear") {
                        cx.emit(Action::Toggle);
                        meta.consume();
                    } else if !inside(cx, "theme-panel") {
                        cx.emit(Action::Close);
                        meta.consume();
                    }
                }
                _ => {}
            });
        });
    }
    fn focus(cx: &mut EventContext, id: &str) {
        if let Some(entity) = cx.resolve_entity_identifier(id) {
            cx.with_current(entity, |cx| cx.focus());
        }
    }
    fn update(&mut self, cx: &mut EventContext) {
        self.visible = self.confirmed.colors;
        if let Some(role) = self.role {
            *role.color_mut(&mut self.visible) = self.draft;
        }
        self.styles.set(self.visible);
        if let Err(e) = cx.reload_styles() {
            self.message = format!("Could not apply colors: {e}");
        }
        cx.needs_redraw();
    }
    fn cancel(&mut self, cx: &mut EventContext) {
        self.end_drag(cx);
        self.role = None;
        self.picker_open = false;
        self.color_list = true;
        self.file_open = false;
        self.file_revision += 1;
        self.valid = true;
        self.update(cx);
        Self::focus(cx, "theme-close");
    }
    fn end_drag(&self, cx: &mut EventContext) {
        if let Some(plane) = cx.resolve_entity_identifier("theme-color-plane") {
            cx.with_current(plane, |cx| {
                cx.release();
                cx.modify::<ColorPlane>(|view| view.dragging = false);
            });
        }
        if let Some(hue) = cx.resolve_entity_identifier("theme-hue") {
            cx.with_current(hue, |cx| {
                cx.release();
                cx.modify::<HueBar>(|view| view.dragging = false);
            });
        }
    }
    fn set_draft(&mut self, color: Rgb) {
        self.draft = color;
        self.hex = color.hex();
        self.valid = true;
    }
    fn browse(&mut self, path: PathBuf) {
        self.file_revision += 1;
        self.files.clear();
        self.subscription
            .service
            .browse(self.subscription.id, self.file_revision, path);
    }
    fn open_file_browser(&mut self, save: bool, cx: &mut EventContext) {
        self.file_save = save;
        self.file_open = true;
        self.color_list = false;
        self.file_replace = false;
        self.message.clear();
        if self.file_directory.as_os_str().is_empty() {
            self.file_directory = super::theme_service::theme_path()
                .ok()
                .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                .unwrap_or_else(|| PathBuf::from("."));
        }
        self.file_path = self
            .file_directory
            .join(if save {
                "polarity-theme.json"
            } else {
                "theme.json"
            })
            .to_string_lossy()
            .into_owned();
        self.browse(self.file_directory.clone());
        Self::focus(cx, "theme-file-path");
    }
    fn begin_write(&mut self) {
        self.pending = true;
        self.message = "Saving colors…".into();
    }
}

impl Model for Settings {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|action: &Action, _| match action {
            Action::GainRange(range) if GAIN_RANGES.contains(range) => {
                self.gain_range_db = *range;
                self.display_message = "Saving gain range…".into();
                self.subscription.service.set_display(
                    self.subscription.id,
                    DisplayFile {
                        gain_range_db: *range,
                        ..DisplayFile::default()
                    },
                );
                cx.needs_redraw();
            }
            Action::EndDrag => self.end_drag(cx),
            Action::Toggle => {
                if self.open {
                    self.cancel(cx);
                    self.open = false;
                    Self::focus(cx, "theme-gear");
                } else {
                    self.open = true;
                    cx.emit(super::layout::ChromeEvent::CloseZoom);
                    cx.emit(super::layout::ChromeEvent::ClearAll);
                    Self::focus(cx, "theme-close");
                }
            }
            Action::Close => {
                self.cancel(cx);
                self.open = false;
                Self::focus(cx, "theme-gear");
            }
            Action::Escape => {
                if self.picker_open || self.file_open {
                    self.cancel(cx);
                } else {
                    self.open = false;
                    Self::focus(cx, "theme-gear");
                }
            }
            Action::Edit(role) if !self.pending => {
                self.role = Some(*role);
                self.picker_open = true;
                self.color_list = false;
                self.message.clear();
                self.set_draft(role.color(&self.confirmed.colors));
                (self.hue, self.saturation, self.value) = self.draft.hsv();
                Self::focus(cx, "theme-hex");
            }
            Action::Hue(h) if self.picker_open && !self.pending => {
                self.hue = h.clamp(0.0, 1.0);
                self.set_draft(Rgb::from_hsv(self.hue, self.saturation, self.value));
                self.update(cx);
            }
            Action::Sv(s, v) if self.picker_open && !self.pending => {
                self.saturation = s.clamp(0.0, 1.0);
                self.value = v.clamp(0.0, 1.0);
                self.set_draft(Rgb::from_hsv(self.hue, self.saturation, self.value));
                self.update(cx);
            }
            Action::Hex(hex) if self.picker_open && !self.pending => {
                self.hex = hex.clone();
                self.valid = false;
                if let Ok(color) = Rgb::parse(hex) {
                    self.draft = color;
                    (self.hue, self.saturation, self.value) = color.hsv();
                    self.valid = true;
                    self.update(cx);
                }
            }
            Action::Cancel => self.cancel(cx),
            Action::Accept if self.valid && !self.pending => {
                if let Some(role) = self.role {
                    self.begin_write();
                    self.subscription
                        .service
                        .patch(self.subscription.id, role, self.draft);
                }
            }
            Action::Reset if !self.pending => {
                self.begin_write();
                self.subscription
                    .service
                    .replace(self.subscription.id, ThemeFile::new(Palette::default()));
            }
            Action::Load if !self.pending => self.open_file_browser(false, cx),
            Action::Save if !self.pending => self.open_file_browser(true, cx),
            Action::FilePath(path) if self.file_open && !self.pending => {
                self.file_path = path.clone();
                self.file_replace = false;
            }
            Action::FileGo if self.file_open && !self.pending => {
                self.browse(PathBuf::from(&self.file_path))
            }
            Action::FileUp if self.file_open && !self.pending => {
                if let Some(parent) = self.file_directory.parent() {
                    self.file_directory = parent.to_path_buf();
                    self.file_path = self
                        .file_directory
                        .join(if self.file_save {
                            "polarity-theme.json"
                        } else {
                            "theme.json"
                        })
                        .to_string_lossy()
                        .into_owned();
                    self.browse(self.file_directory.clone());
                    self.file_replace = false;
                }
            }
            Action::FileSelect(index) if self.file_open && !self.pending => {
                if let Some(entry) = self.files.get(*index).cloned() {
                    self.file_replace = false;
                    if entry.directory {
                        self.file_directory = entry.path;
                        self.file_path = self
                            .file_directory
                            .join(if self.file_save {
                                "polarity-theme.json"
                            } else {
                                "theme.json"
                            })
                            .to_string_lossy()
                            .into_owned();
                        self.browse(self.file_directory.clone());
                    } else {
                        self.file_path = entry.path.to_string_lossy().into_owned();
                    }
                }
            }
            Action::FileSubmit if self.file_open && !self.pending => {
                if self.file_path.trim().is_empty() {
                    self.message = "Choose a JSON file path.".into();
                    return;
                }
                let mut path = PathBuf::from(&self.file_path);
                if self.file_save {
                    if path.extension().is_none() {
                        path.set_extension("json");
                    }
                    self.file_path = path.to_string_lossy().into_owned();
                    self.pending = true;
                    self.message = "Exporting theme…".into();
                    self.subscription.service.export(
                        self.subscription.id,
                        path,
                        self.confirmed.clone(),
                        self.file_replace,
                    );
                } else {
                    self.begin_write();
                    self.subscription.service.import(self.subscription.id, path);
                }
            }
            Action::Notice(notice) => match notice {
                Notice::DisplayLoaded(display) | Notice::DisplaySaved(display) => {
                    self.gain_range_db = display.gain_range_db;
                    self.display_message.clear();
                    cx.needs_redraw();
                }
                Notice::DisplayError(error) => self.display_message = error.clone(),
                Notice::Loaded(theme) => {
                    self.confirmed = theme.clone();
                    self.update(cx);
                }
                Notice::Saved(theme) => {
                    self.confirmed = theme.clone();
                    self.pending = false;
                    self.message = "Colors saved.".into();
                    self.role = None;
                    self.picker_open = false;
                    self.color_list = true;
                    self.file_open = false;
                    self.update(cx);
                    if self.open {
                        Self::focus(cx, "theme-close");
                    }
                }
                Notice::Directory(revision, path, entries) => {
                    if self.file_open && *revision == self.file_revision {
                        self.file_directory = path.clone();
                        self.files = entries.clone();
                    }
                }
                Notice::ExportExists(path) => {
                    self.pending = false;
                    if self.file_open && PathBuf::from(&self.file_path) == *path {
                        self.file_replace = true;
                        self.message = "File exists. Select Replace file to overwrite it.".into();
                    }
                }
                Notice::Exported => {
                    self.pending = false;
                    self.file_open = false;
                    self.color_list = true;
                    self.message = "Theme exported.".into();
                }
                Notice::Error(error) => {
                    self.pending = false;
                    self.message = error.clone();
                }
            },
            _ => {}
        });
    }
}

fn shown(value: &bool) -> Display {
    if *value {
        Display::Flex
    } else {
        Display::None
    }
}
fn rgb(color: Rgb) -> Color {
    Color::rgb(color.0, color.1, color.2)
}

pub(super) fn gear(cx: &mut Context) {
    Button::new(
        cx,
        |cx| {
            cx.release();
            cx.emit(Action::Toggle)
        },
        |cx| Gear.build(cx, |_| {}).size(Pixels(20.0)).hoverable(false),
    )
    .id("theme-gear")
    .class("settings-gear")
    .name("Settings")
    .checked(Settings::open)
    .on_over(|cx| cx.emit(super::layout::ChromeEvent::Help(cx.current(), "Settings")))
    .on_over_out(|cx| {
        if !cx.is_over() {
            cx.emit(super::layout::ChromeEvent::Clear(cx.current()));
        }
    });
}

pub(super) fn overlay(cx: &mut Context) {
    VStack::new(cx, |cx| {
        VStack::new(cx, |cx| {
            HStack::new(cx, |cx| {
                Label::new(cx, "Settings").class("settings-title");
                Button::new(
                    cx,
                    |cx| {
                        cx.release();
                        cx.emit(Action::Close)
                    },
                    |cx| Label::new(cx, "×").hoverable(false),
                )
                .id("theme-close")
                .name("Close settings")
                .class("settings-close");
            })
            .height(Pixels(28.0));
            ScrollView::new(cx, 0.0, 0.0, false, true, |cx| {
                VStack::new(cx, |cx| {
                    Label::new(cx, "Display / Analyzer").class("settings-section");
                    Label::new(cx, "Gain range").class("settings-note");
                    HStack::new(cx, |cx| {
                        for range in GAIN_RANGES {
                            Button::new(
                                cx,
                                move |cx| {
                                    cx.release();
                                    cx.emit(Action::GainRange(range));
                                },
                                move |cx| Label::new(cx, &format!("±{range} dB")).hoverable(false),
                            )
                            .class("gain-range-option")
                            .checked(
                                Settings::gain_range_db.map(move |selected| *selected == range),
                            );
                        }
                    })
                    .class("gain-range-options");
                    Label::new(cx, "Shared by all instances. Affects gain display only.")
                        .class("settings-note");
                    Label::new(cx, Settings::display_message).class("settings-message");
                    super::layout::processing_settings(cx);
                    Label::new(cx, "Display / Colors").class("settings-section");
                    Label::new(cx, "Shared by all instances of this plugin.")
                        .class("settings-note");
                    VStack::new(cx, |cx| {
                        for (role, label) in ColorRole::ALL {
                            HStack::new(cx, |cx| {
                                Label::new(cx, label).width(Stretch(1.0));
                                Button::new(
                                    cx,
                                    move |cx| {
                                        cx.release();
                                        cx.emit(Action::Edit(role))
                                    },
                                    move |cx| {
                                        Label::new(
                                            cx,
                                            Settings::visible.map(move |p| role.color(p).hex()),
                                        )
                                        .hoverable(false)
                                        .color(
                                            Settings::visible.map(move |p| {
                                                let c = role.color(p);
                                                if (c.0 as u32 * 299
                                                    + c.1 as u32 * 587
                                                    + c.2 as u32 * 114)
                                                    > 145000
                                                {
                                                    Color::black()
                                                } else {
                                                    Color::white()
                                                }
                                            }),
                                        )
                                    },
                                )
                                .class("color-swatch")
                                .name(label)
                                .background_color(
                                    Settings::visible.map(move |p| rgb(role.color(p))),
                                );
                            })
                            .class("color-row");
                        }
                        Button::new(
                            cx,
                            |cx| {
                                cx.release();
                                cx.emit(Action::Load)
                            },
                            |cx| Label::new(cx, "Load theme…").hoverable(false),
                        )
                        .class("theme-action");
                        Button::new(
                            cx,
                            |cx| {
                                cx.release();
                                cx.emit(Action::Save)
                            },
                            |cx| Label::new(cx, "Save theme as…").hoverable(false),
                        )
                        .class("theme-action");
                        Button::new(
                            cx,
                            |cx| {
                                cx.release();
                                cx.emit(Action::Reset)
                            },
                            |cx| Label::new(cx, "Reset colors").hoverable(false),
                        )
                        .class("theme-action");
                    })
                    .height(Auto)
                    .row_between(Pixels(8.0))
                    .disabled(Settings::pending)
                    .display(Settings::color_list.map(shown));
                    VStack::new(cx, |cx| {
                        Label::new(
                            cx,
                            Settings::role.map(|role| {
                                ColorRole::ALL
                                    .iter()
                                    .find(|(r, _)| Some(*r) == *role)
                                    .map(|(_, label)| *label)
                                    .unwrap_or("Color")
                            }),
                        )
                        .height(Pixels(24.0));
                        ColorPlane { dragging: false }
                            .build(cx, |_| {})
                            .id("theme-color-plane")
                            .class("color-plane")
                            .name("Saturation and brightness")
                            .navigable(true);
                        Label::new(cx, "Hue").height(Pixels(18.0));
                        HueBar { dragging: false }
                            .build(cx, |_| {})
                            .id("theme-hue")
                            .class("hue-slider")
                            .name("Hue")
                            .navigable(true);
                        HStack::new(cx, |cx| {
                            Element::new(cx)
                                .size(Pixels(28.0))
                                .background_color(Settings::visible.map(|p| rgb(p.primary)))
                                .class("draft-chip")
                                .background_color(Settings::draft.map(|color| rgb(*color)));
                            Textbox::new(cx, Settings::hex)
                                .id("theme-hex")
                                .name("Hex color")
                                .on_edit(|cx, hex| cx.emit(Action::Hex(hex)))
                                .class("theme-hex");
                        })
                        .height(Pixels(30.0))
                        .col_between(Pixels(8.0));
                        Label::new(cx, "Use #RRGGBB.")
                            .class("settings-note")
                            .display(Settings::valid.map(|v| shown(&!*v)));
                        HStack::new(cx, |cx| {
                            Button::new(
                                cx,
                                |cx| {
                                    cx.release();
                                    cx.emit(Action::Accept)
                                },
                                |cx| Label::new(cx, "OK").hoverable(false),
                            )
                            .class("picker-action")
                            .disabled(Settings::valid.map(|v| !*v));
                            Button::new(
                                cx,
                                |cx| {
                                    cx.release();
                                    cx.emit(Action::Cancel)
                                },
                                |cx| Label::new(cx, "Cancel").hoverable(false),
                            )
                            .class("picker-action");
                        })
                        .height(Pixels(28.0))
                        .col_between(Pixels(8.0));
                    })
                    .height(Auto)
                    .row_between(Pixels(8.0))
                    .display(Settings::picker_open.map(shown))
                    .disabled(Settings::pending);
                    file_browser(cx);
                    Label::new(cx, Settings::message).class("settings-message");
                })
                .height(Auto)
                .row_between(Pixels(8.0));
            })
            .class("settings-scroll");
        })
        .id("theme-panel")
        .class("settings-panel");
    })
    .class("settings-shield")
    .display(Settings::open.map(shown))
    .lock_focus_to_within()
    .role(Role::Dialog)
    .name("Settings");
}

fn file_browser(cx: &mut Context) {
    VStack::new(cx, |cx| {
        Label::new(
            cx,
            Settings::file_save.map(|save| if *save { "Save theme as" } else { "Load theme" }),
        )
        .class("settings-section");
        Label::new(cx, "Choose a folder or JSON file, or enter its full path.")
            .class("settings-note");
        Textbox::new(cx, Settings::file_path)
            .id("theme-file-path")
            .name("Theme file path")
            .on_edit(|cx, path| cx.emit(Action::FilePath(path)))
            .class("theme-file-path");
        HStack::new(cx, |cx| {
            Button::new(
                cx,
                |cx| {
                    cx.release();
                    cx.emit(Action::FileUp)
                },
                |cx| Label::new(cx, "Parent folder").hoverable(false),
            )
            .class("picker-action");
            Button::new(
                cx,
                |cx| {
                    cx.release();
                    cx.emit(Action::FileGo)
                },
                |cx| Label::new(cx, "Open folder").hoverable(false),
            )
            .class("picker-action");
        })
        .height(Pixels(28.0))
        .col_between(Pixels(8.0));
        ScrollView::new(cx, 0.0, 0.0, false, true, |cx| {
            VStack::new(cx, |cx| {
                Binding::new(cx, Settings::files, |cx, files| {
                    for (index, entry) in files.get(cx).iter().enumerate() {
                        let label = format!(
                            "{}{}",
                            if entry.directory { "> " } else { "" },
                            entry.path.file_name().unwrap_or_default().to_string_lossy()
                        );
                        Button::new(
                            cx,
                            move |cx| {
                                cx.release();
                                cx.emit(Action::FileSelect(index))
                            },
                            |cx| Label::new(cx, &label).hoverable(false),
                        )
                        .class("theme-file-row");
                    }
                });
            })
            .height(Auto)
            .row_between(Pixels(4.0));
        })
        .class("theme-file-list");
        HStack::new(cx, |cx| {
            Button::new(
                cx,
                |cx| {
                    cx.release();
                    cx.emit(Action::FileSubmit)
                },
                |cx| {
                    Label::new(
                        cx,
                        Settings::file_replace.map(|replace| {
                            if *replace {
                                "Replace file"
                            } else {
                                "Confirm"
                            }
                        }),
                    )
                    .hoverable(false)
                },
            )
            .class("picker-action");
            Button::new(
                cx,
                |cx| {
                    cx.release();
                    cx.emit(Action::Cancel)
                },
                |cx| Label::new(cx, "Cancel").hoverable(false),
            )
            .class("picker-action");
        })
        .height(Pixels(28.0))
        .col_between(Pixels(8.0));
    })
    .height(Auto)
    .row_between(Pixels(8.0))
    .display(Settings::file_open.map(shown))
    .disabled(Settings::pending);
}

struct Gear;
impl View for Gear {
    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        // Equivalent geometry to the shared settings-v1.svg, scaled from 20x20.
        let b = cx.bounds();
        let scale = b.w / 20.0;
        let mut path = vg::Path::new();
        path.circle(b.x + 10.0 * scale, b.y + 10.0 * scale, 5.5 * scale);
        path.circle(b.x + 10.0 * scale, b.y + 10.0 * scale, 2.0 * scale);
        for (x, y, ex, ey) in [
            (10.0, 2.0, 10.0, 4.5),
            (10.0, 15.5, 10.0, 18.0),
            (2.0, 10.0, 4.5, 10.0),
            (15.5, 10.0, 18.0, 10.0),
            (4.343, 4.343, 6.111, 6.111),
            (13.889, 13.889, 15.657, 15.657),
            (4.343, 15.657, 6.111, 13.889),
            (13.889, 6.111, 15.657, 4.343),
        ] {
            path.move_to(b.x + x * scale, b.y + y * scale);
            path.line_to(b.x + ex * scale, b.y + ey * scale);
        }
        let color: vg::Color = cx.font_color().into();
        canvas.stroke_path(
            &path,
            &vg::Paint::color(color)
                .with_line_width(1.5 * scale)
                .with_line_cap(vg::LineCap::Round),
        );
    }
}

struct HueBar {
    dragging: bool,
}
impl HueBar {
    fn change(cx: &mut EventContext, x: f32) {
        let b = cx.bounds();
        if b.w > 0.0 {
            cx.emit(Action::Hue(((x - b.x) / b.w).clamp(0.0, 1.0)));
        }
    }
}
impl View for HueBar {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window, meta| match window {
            WindowEvent::MouseDown(MouseButton::Left) if !cx.is_disabled() => {
                self.dragging = true;
                cx.capture();
                cx.focus();
                Self::change(cx, cx.mouse().cursorx);
                meta.consume();
            }
            WindowEvent::MouseMove(x, _) if self.dragging => {
                Self::change(cx, *x);
                meta.consume();
            }
            WindowEvent::MouseUp(MouseButton::Left) => {
                self.dragging = false;
                cx.release();
            }
            WindowEvent::KeyDown(Code::ArrowLeft | Code::ArrowDown, _) if !cx.is_disabled() => {
                cx.emit(Action::Hue(Settings::hue.get(cx) - 0.01));
                meta.consume();
            }
            WindowEvent::KeyDown(Code::ArrowRight | Code::ArrowUp, _) if !cx.is_disabled() => {
                cx.emit(Action::Hue(Settings::hue.get(cx) + 0.01));
                meta.consume();
            }
            _ => {}
        });
    }
    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        let b = cx.bounds();
        let h = cx.data::<Settings>().map(|s| s.hue).unwrap_or(0.0);
        let stops = (0..=6).map(|i| {
            let c = Rgb::from_hsv(i as f32 / 6.0, 1.0, 1.0);
            (i as f32 / 6.0, vg::Color::rgb(c.0, c.1, c.2))
        });
        let mut path = vg::Path::new();
        path.rect(b.x, b.y, b.w, b.h);
        canvas.fill_path(
            &path,
            &vg::Paint::linear_gradient_stops(b.x, b.y, b.right(), b.y, stops),
        );
        let x = (b.x + h * b.w).clamp(
            b.x + cx.scale_factor() * 2.0,
            b.right() - cx.scale_factor() * 2.0,
        );
        let mut marker = vg::Path::new();
        marker.rect(
            x - 2.0 * cx.scale_factor(),
            b.y,
            4.0 * cx.scale_factor(),
            b.h,
        );
        canvas.stroke_path(
            &marker,
            &vg::Paint::color(vg::Color::rgb(0, 0, 0)).with_line_width(3.0 * cx.scale_factor()),
        );
        canvas.stroke_path(
            &marker,
            &vg::Paint::color(vg::Color::rgb(255, 255, 255)).with_line_width(cx.scale_factor()),
        );
    }
}

struct ColorPlane {
    dragging: bool,
}
impl ColorPlane {
    fn change(cx: &mut EventContext, x: f32, y: f32) {
        let b = cx.bounds();
        if b.w > 0.0 && b.h > 0.0 {
            cx.emit(Action::Sv(
                ((x - b.x) / b.w).clamp(0.0, 1.0),
                (1.0 - (y - b.y) / b.h).clamp(0.0, 1.0),
            ));
        }
    }
}
impl View for ColorPlane {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window, meta| match window {
            WindowEvent::MouseDown(MouseButton::Left) if !cx.is_disabled() => {
                self.dragging = true;
                cx.capture();
                cx.focus();
                Self::change(cx, cx.mouse().cursorx, cx.mouse().cursory);
                meta.consume();
            }
            WindowEvent::MouseMove(x, y) if self.dragging => {
                Self::change(cx, *x, *y);
                meta.consume();
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.dragging => {
                self.dragging = false;
                cx.release();
                meta.consume();
            }
            WindowEvent::KeyDown(code, _) if !cx.is_disabled() => {
                let s = Settings::saturation.get(cx);
                let v = Settings::value.get(cx);
                let next = match code {
                    Code::ArrowLeft => Some((s - 0.01, v)),
                    Code::ArrowRight => Some((s + 0.01, v)),
                    Code::ArrowUp => Some((s, v + 0.01)),
                    Code::ArrowDown => Some((s, v - 0.01)),
                    _ => None,
                };
                if let Some((s, v)) = next {
                    cx.emit(Action::Sv(s, v));
                    meta.consume();
                }
            }
            _ => {}
        });
    }
    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        let b = cx.bounds();
        let Some(settings) = cx.data::<Settings>() else {
            return;
        };
        let hue = Rgb::from_hsv(settings.hue, 1.0, 1.0);
        let mut path = vg::Path::new();
        path.rect(b.x, b.y, b.w, b.h);
        canvas.fill_path(
            &path,
            &vg::Paint::linear_gradient(
                b.x,
                b.y,
                b.right(),
                b.y,
                vg::Color::rgb(255, 255, 255),
                vg::Color::rgb(hue.0, hue.1, hue.2),
            ),
        );
        canvas.fill_path(
            &path,
            &vg::Paint::linear_gradient(
                b.x,
                b.y,
                b.x,
                b.bottom(),
                vg::Color::rgba(0, 0, 0, 0),
                vg::Color::rgb(0, 0, 0),
            ),
        );
        let mut marker = vg::Path::new();
        marker.circle(
            b.x + settings.saturation * b.w,
            b.y + (1.0 - settings.value) * b.h,
            5.0 * cx.scale_factor(),
        );
        canvas.stroke_path(
            &marker,
            &vg::Paint::color(vg::Color::rgb(0, 0, 0)).with_line_width(3.0 * cx.scale_factor()),
        );
        canvas.stroke_path(
            &marker,
            &vg::Paint::color(vg::Color::rgb(255, 255, 255)).with_line_width(cx.scale_factor()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_preview_cancel_external_updates_and_invalid_hex() {
        use nih_plug_vizia::vizia::backend::BackendContext;
        fn dispatch(cx: &mut Context, action: Action) {
            let mut backend = BackendContext::new_with_event_manager(cx);
            backend.send_event(Event::new(action));
            backend.process_events();
        }
        let mut cx = Context::default();
        Settings::build_model(&mut cx);
        let initial = ThemeFile::new(Palette::default());
        dispatch(&mut cx, Action::Notice(Notice::Loaded(initial.clone())));
        dispatch(&mut cx, Action::Edit(ColorRole::Primary));
        dispatch(&mut cx, Action::Hex("#010203".into()));
        assert_eq!(cx.data::<Settings>().unwrap().visible.primary, Rgb(1, 2, 3));
        assert_eq!(cx.data::<Settings>().unwrap().confirmed, initial);
        let mut external = initial.clone();
        external.colors.primary = Rgb(7, 8, 9);
        external.colors.secondary = Rgb(4, 5, 6);
        dispatch(&mut cx, Action::Notice(Notice::Loaded(external.clone())));
        let settings = cx.data::<Settings>().unwrap();
        assert_eq!(settings.visible.primary, Rgb(1, 2, 3));
        assert_eq!(settings.visible.secondary, Rgb(4, 5, 6));
        dispatch(&mut cx, Action::Cancel);
        assert_eq!(cx.data::<Settings>().unwrap().visible, external.colors);
        dispatch(&mut cx, Action::Edit(ColorRole::Primary));
        dispatch(&mut cx, Action::Hex("#bad".into()));
        dispatch(&mut cx, Action::Accept);
        assert!(!cx.data::<Settings>().unwrap().pending);
        assert!(!cx.data::<Settings>().unwrap().valid);
        dispatch(&mut cx, Action::Close);
        assert_eq!(cx.data::<Settings>().unwrap().visible, external.colors);
        assert!(!cx.data::<Settings>().unwrap().open);
    }
}
