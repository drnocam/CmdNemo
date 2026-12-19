//! Komut ekleme/düzenleme penceresi.

use std::cell::Cell;

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    db::{self, SavedCommand},
    i18n::tr,
    library::Library,
    template,
};

pub struct CommandForm {
    library: Entity<Library>,
    /// Düzenlenen kayıt; kimliği 0 ise yeni.
    original: SavedCommand,
    title: Entity<InputState>,
    command: Entity<TextareaState>,
    category: Entity<InputState>,
    description: Entity<TextareaState>,
    missing: bool,
    _changes: Subscription,
}

/// Formu açar. `command` yeni kayıtlar için ön dolgu olarak kullanılır.
pub fn open(library: Entity<Library>, command: SavedCommand, window: &mut Window, cx: &mut App) {
    let heading = if command.id == 0 {
        tr!("form.new")
    } else {
        tr!("form.edit")
    };
    let form = cx.new(|cx| CommandForm::new(library, command, window, cx));
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            let state = form.read(cx);
            // Komut doluysa (geçmişten kayıt) sıradaki iş başlık vermektir.
            let target = if state.command.read(cx).value().is_empty() {
                state.command.focus_handle(cx)
            } else {
                state.title.focus_handle(cx)
            };
            target.focus(window, cx);
        }
        let on_ok = form.clone();
        let on_click = form.clone();
        dialog
            .title(heading.clone())
            .w(px(520.))
            // Dışarıya yanlışlıkla tıklamak yazılanları silmesin.
            .overlay_closable(false)
            .on_ok(move |_, _, cx| on_ok.update(cx, |form, cx| form.submit(cx)))
            .child(form.clone())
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
        original: SavedCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("form.title_hint"))
                .default_value(original.title.clone())
        });
        let command = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("journalctl -f")
                .default_value(original.command.clone())
        });
        let category = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("form.default_tag"))
                .default_value(original.category.clone())
        });
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(tr!("form.description_hint"))
                .default_value(original.description.clone())
        });
        let changes = cx.subscribe(&command, |this: &mut Self, _, event: &InputEvent, cx| {
            // Komut her değiştiğinde alan satırı yeniden çizilsin.
            if matches!(event, InputEvent::Change) {
                this.missing = false;
                cx.notify();
            }
        });
        Self {
            library,
            original,
            title,
            command,
            category,
            description,
            missing: false,
            _changes: changes,
        }
    }

    /// Kaydeder; komut boşsa uyarı gösterip `false` döner.
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let command = self.command.read(cx).value().trim().to_string();
        if command.is_empty() {
            self.missing = true;
            cx.notify();
            return false;
        }
        let or = |text: SharedString, fallback: &str| match text.trim() {
            "" => fallback.to_string(),
            text => text.to_string(),
        };
        let first_line = command.lines().next().unwrap_or_default().to_string();
        let saved = SavedCommand {
            title: or(self.title.read(cx).value(), &first_line),
            category: or(
                db::join_tags(&self.category.read(cx).value()).into(),
                &tr!("form.default_tag"),
            ),
            description: self.description.read(cx).value().trim().to_string(),
            command,
            ..self.original.clone()
        };
        self.library.update(cx, |library, cx| {
            library.save(saved, cx);
        });
        true
    }
}

impl Render for CommandForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let mono = cx.theme().mono_font_family.clone();
        let primary = cx.theme().primary;
        let current = self.category.read(cx).value();
        let categories = self.library.read(cx).categories();
        let command_text = self.command.read(cx).value();
        let fields = template::names(&command_text);
        // Komuta sık eklenen alan adları; düğmeleriyle tek tıkla eklenir.
        let field_names = tr!("form.field_names");
        let field = |label: SharedString| {
            v_flex()
                .gap_1()
                .child(div().text_sm().text_color(muted).child(label))
        };

        v_flex()
            .gap_4()
            .child(
                field(tr!("form.command"))
                    .child(Textarea::new(&self.command).font_family(mono))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr!("form.fields_hint")),
                    )
                    .child(
                        h_flex()
                            .pt_1()
                            .gap_1()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(tr!("form.add_field")),
                            )
                            .children(field_names.split(',').map(|name| {
                                let token = format!("{{{{{name}}}}}");
                                Button::new(SharedString::from(format!("field-{name}")))
                                    .label(name.to_string())
                                    .xsmall()
                                    .outline()
                                    // Odaktayken Enter düğmeyi değil formu onaylar.
                                    .tab_stop(false)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let token = token.clone();
                                        this.command.update(cx, |state, cx| {
                                            state.insert(token, window, cx);
                                            state.focus(window, cx);
                                        });
                                        cx.notify();
                                    }))
                            })),
                    )
                    .when(template::has_fields(&command_text), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(primary)
                                .child(tr!("form.fields", names = fields.join(", "))),
                        )
                    })
                    .when(self.missing, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(danger)
                                .child(tr!("form.missing")),
                        )
                    }),
            )
            .child(field(tr!("form.title")).child(Input::new(&self.title)))
            .child(
                field(tr!("form.tags"))
                    .child(Input::new(&self.category))
                    .child(h_flex().pt_1().gap_1().flex_wrap().children(
                        categories.into_iter().map(|(name, _)| {
                            let selected = db::tags(&current).contains(&name.as_str());
                            let tag = name.clone();
                            Button::new(SharedString::from(format!("category-{name}")))
                                .label(name)
                                .xsmall()
                                // Odaktayken Enter düğmeyi değil formu onaylar.
                                .tab_stop(false)
                                .map(|b| if selected { b.primary() } else { b.outline() })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.category.update(cx, |state, cx| {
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
                                    cx.notify();
                                }))
                        }),
                    )),
            )
            .child(field(tr!("form.description")).child(Textarea::new(&self.description)))
    }
}
