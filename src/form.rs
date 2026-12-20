//! Komut, kart ve şablon ekleme/düzenleme penceresi.

use std::cell::Cell;

use cmd_builder_core::{Source, State};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    cards::Template,
    db::{self, SavedCommand},
    i18n::{self, tr},
    library::Library,
    seed,
    source_editor::{SourceChanged, SourceEditor},
    ui::label,
};

pub struct CommandForm {
    library: Entity<Library>,
    mode: Mode,
    title: Entity<InputState>,
    /// Etiketler; yalnız kart ve yeni kartta var.
    category: Option<Entity<InputState>>,
    description: Entity<TextareaState>,
    /// Komutun kendisi; kartın yalnız başlığı düzenlenirken yoktur.
    source: Option<Entity<SourceEditor>>,
    /// Son gönderimin uyarısı; komut değişince silinir.
    missing: Option<SharedString>,
    _source: Option<Subscription>,
}

/// Formun neyi düzenlediği.
#[derive(Clone, Debug)]
pub enum Target {
    /// Yeni kart; komut ön dolgudur, boş olabilir.
    NewCard { command: String, category: String },
    /// Kartın başlığı, açıklaması ve etiketleri.
    Card(SavedCommand),
    /// Kartın şablonu; kimliği 0 ise yeni.
    Template(Template),
}

/// Düzenlenen kaydın kendisi; kaydederken alanlarını korumak için tutulur.
enum Mode {
    Card(SavedCommand),
    NewCard(SavedCommand),
    Template(Template),
}

/// Zincir düğümleri rahat sığsın.
pub const WIDTH: f32 = 860.;

pub fn open(library: Entity<Library>, target: Target, window: &mut Window, cx: &mut App) {
    let (mode, heading, width) = match target {
        Target::NewCard { command, category } => (
            Mode::NewCard(SavedCommand {
                command,
                category,
                ..Default::default()
            }),
            tr!("form.new"),
            WIDTH,
        ),
        Target::Card(card) => {
            let heading = if card.id == 0 {
                tr!("form.new")
            } else {
                tr!("form.edit")
            };
            (Mode::Card(card), heading, 520.)
        }
        Target::Template(template) => {
            let heading = if template.id == 0 {
                tr!("form.new_template")
            } else {
                tr!("form.edit_template")
            };
            (Mode::Template(template), heading, WIDTH)
        }
    };
    let form = cx.new(|cx| CommandForm::new(library, mode, window, cx));
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            let state = form.read(cx);
            // Düz komut boşsa ilk iş komut yazmaktır; doluysa başlık.
            let empty = state
                .source
                .as_ref()
                .and_then(|source| source.read(cx).empty_field(cx));
            let target = empty.unwrap_or_else(|| state.title.focus_handle(cx));
            target.focus(window, cx);
        }
        // Yüksek pencerede içerik kaydırılır, düğmeler görünür kalır.
        let max_h = window.viewport_size().height - px(260.);
        let on_ok = form.clone();
        let on_click = form.clone();
        dialog
            .title(heading.clone())
            .w(px(width).min(window.viewport_size().width - px(48.)))
            // Dışarıya yanlışlıkla tıklamak yazılanları silmesin.
            .overlay_closable(false)
            .on_ok(move |_, _, cx| on_ok.update(cx, |form, cx| form.submit(cx)))
            .child(
                div()
                    .id("form-body")
                    .max_h(max_h)
                    .overflow_y_scroll()
                    .child(form.clone()),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel")
                            .outline()
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("save")
                            .primary()
                            .label(tr!("form.save"))
                            .on_click(move |_, window, cx| {
                                if on_click.update(cx, |form, cx| form.submit(cx)) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
}

impl CommandForm {
    fn new(
        library: Entity<Library>,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (title_text, description_text) = match &mode {
            Mode::Card(card) | Mode::NewCard(card) => {
                (card.title.clone(), card.description.clone())
            }
            Mode::Template(template) => (template.title.clone(), template.description.clone()),
        };
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("form.title_hint"))
                .default_value(title_text)
        });
        let category = match &mode {
            Mode::Template(_) => None,
            Mode::Card(card) | Mode::NewCard(card) => Some(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr!("form.default_tag"))
                    .default_value(card.category.clone())
            })),
        };
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(tr!("form.description_hint"))
                .default_value(description_text)
        });
        let source = match &mode {
            Mode::Card(_) => None,
            Mode::NewCard(card) => Some((card.command.clone(), Source::Plain)),
            Mode::Template(template) => Some((template.command.clone(), template.source.clone())),
        }
        .map(|(command, source)| {
            let library = library.clone();
            cx.new(|cx| SourceEditor::new(library, &command, &source, true, window, cx))
        });
        let _source = source.as_ref().map(|source| {
            cx.subscribe(source, |this: &mut Self, _, _: &SourceChanged, cx| {
                // Komut her değiştiğinde uyarı silinsin.
                this.missing = None;
                cx.notify();
            })
        });
        Self {
            library,
            mode,
            title,
            category,
            description,
            source,
            missing: None,
            _source,
        }
    }

    /// Kaydeder; eksik bir şey varsa uyarıp `false` döner.
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let built = match &self.source {
            Some(source) => source.read(cx).build(cx),
            None => Ok((String::new(), Source::Plain, None)),
        };
        let (command, source, spec) = match built {
            Ok(built) => built,
            Err(message) => {
                self.missing = Some(message);
                cx.notify();
                return false;
            }
        };
        let lang = i18n::current(cx);
        let title = self.title.read(cx).value().trim().to_string();
        let tags = match &self.category {
            Some(field) => db::join_tags(&field.read(cx).value()),
            None => String::new(),
        };
        let description = self.description.read(cx).value().trim().to_string();
        let library = self.library.clone();
        match &self.mode {
            Mode::Card(card) => {
                let saved = SavedCommand {
                    title: or_text(&title, &first_line(&card.command)),
                    category: or_text(&tags, &tr!("form.default_tag")),
                    description,
                    ..card.clone()
                };
                library.update(cx, |library, cx| {
                    let _ = library.save_card(saved, Vec::new(), cx);
                });
            }
            Mode::NewCard(card) => {
                let (saved, templates) = match spec {
                    Some(def) => {
                        let state = match &source {
                            Source::Param { state, .. } => state.clone(),
                            _ => State::default(),
                        };
                        let title = or_text(&title, def.name.get(lang));
                        let fallback =
                            or_text(&seed::tag(&def.category, lang), &tr!("form.default_tag"));
                        let saved = SavedCommand {
                            title,
                            category: or_text(&tags, &fallback),
                            description: description.clone(),
                            command: command.clone(),
                            spec: def.id.clone(),
                            ..card.clone()
                        };
                        let mut templates = vec![Template {
                            id: 0,
                            card_id: 0,
                            title: def.suggest_name(&state, lang),
                            description: description.clone(),
                            command: command.clone(),
                            source: source.clone(),
                        }];
                        // Tanımın hazır şablonları; aynı komut iki kez eklenmez.
                        for preset in &def.templates {
                            let preset_state = def.template_state(preset);
                            let text = def.build(&preset_state);
                            if templates.iter().any(|known| known.command == text) {
                                continue;
                            }
                            templates.push(Template {
                                id: 0,
                                card_id: 0,
                                title: preset.name.get(lang).to_string(),
                                description: preset.help.get(lang).to_string(),
                                command: text,
                                source: Source::Param {
                                    spec: def.id.clone(),
                                    state: preset_state,
                                },
                            });
                        }
                        (saved, templates)
                    }
                    None => {
                        let saved = SavedCommand {
                            title: or_text(&title, &first_line(&command)),
                            category: or_text(&tags, &tr!("form.default_tag")),
                            description: description.clone(),
                            command: command.clone(),
                            ..card.clone()
                        };
                        let template = Template {
                            id: 0,
                            card_id: 0,
                            title: saved.title.clone(),
                            description,
                            command,
                            source,
                        };
                        (saved, vec![template])
                    }
                };
                library.update(cx, |library, cx| {
                    let _ = library.save_card(saved, templates, cx);
                });
            }
            Mode::Template(original) => {
                let template = Template {
                    title: or_text(&title, &first_line(&command)),
                    description,
                    command,
                    source,
                    ..original.clone()
                };
                library.update(cx, |library, cx| {
                    let _ = library.put_template(template, cx);
                });
            }
        }
        true
    }

    /// Etiket alanı ve mevcut kategori düğmeleri.
    fn tags(&self, category: &Entity<InputState>, cx: &mut Context<Self>) -> Div {
        let current = category.read(cx).value();
        let categories = self.tag_names(cx);
        label(tr!("form.tags"), cx)
            .child(Input::new(category))
            .child(
                h_flex()
                    .pt_1()
                    .gap_1()
                    .flex_wrap()
                    .children(categories.into_iter().map(|name| {
                        let selected = db::tags(&current).contains(&name.as_str());
                        let tag = name.clone();
                        Button::new(SharedString::from(format!("category-{name}")))
                            .label(name)
                            .xsmall()
                            // Odaktayken Enter düğmeyi değil formu onaylar.
                            .tab_stop(false)
                            .map(|b| if selected { b.primary() } else { b.outline() })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(field) = this.category.clone() {
                                    field.update(cx, |state, cx| {
                                        // Düğme etiketi ekler, ekliyse çıkarır.
                                        let text = state.value();
                                        let mut tags = db::tags(&text);
                                        if tags.contains(&tag.as_str()) {
                                            tags.retain(|known| *known != tag);
                                        } else {
                                            tags.push(&tag);
                                        }
                                        state.set_value(tags.join(", "), window, cx)
                                    });
                                }
                                cx.notify();
                            }))
                    })),
            )
    }

    /// Kullanıcının kategorileri ve kayıtlı etiketler, yinelenmeden.
    fn tag_names(&self, cx: &App) -> Vec<String> {
        let library = self.library.read(cx);
        let mut names: Vec<String> = library
            .categories()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        for name in library.category_names() {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }
}

impl Render for CommandForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let mut form = v_flex()
            .gap_4()
            .child(label(tr!("form.title"), cx).child(Input::new(&self.title)));
        if let Some(source) = &self.source {
            form = form.child(source.clone());
            if let Some(message) = &self.missing {
                form = form.child(div().text_xs().text_color(danger).child(message.clone()));
            }
        }
        if let Some(category) = &self.category {
            form = form.child(self.tags(category, cx));
        }
        form.child(label(tr!("form.description"), cx).child(Textarea::new(&self.description)))
    }
}

/// Boşsa yedek metni kullanır.
fn or_text(text: &str, fallback: &str) -> String {
    match text.trim() {
        "" => fallback.to_string(),
        text => text.to_string(),
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}
