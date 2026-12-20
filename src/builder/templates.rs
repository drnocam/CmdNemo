//! Hazır kalıplar sekmesi: sıralama, kopyala, çalıştır, yapıştır, düzenle ve sil.

use std::{rc::Rc, time::Duration};

use cmd_builder_core::Source;
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputState},
        notification::Notification,
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{BuilderTab, BuilderView, param::command_text};
use crate::{
    cards::Template,
    form::{self, Target},
    i18n::tr,
    template,
};

/// Sürüklenen kalıp; bırakıldığı satırın yerine geçer.
#[derive(Clone)]
pub(super) struct DragTemplate {
    id: i64,
    title: SharedString,
}

impl Render for DragTemplate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().secondary)
            .child(self.title.clone())
    }
}

fn key(prefix: &str, id: i64) -> SharedString {
    SharedString::from(format!("{prefix}-{id}"))
}

impl BuilderView {
    pub(super) fn render_templates(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let add = self.add_template_button();
        let mut list = v_flex().w_full().gap_1();
        if self.templates.is_empty() {
            list = list.child(
                div()
                    .text_color(muted)
                    .child(tr!("builder.templates_empty")),
            );
        }
        let last = self.templates.len().saturating_sub(1);
        for (ix, template) in self.templates.iter().enumerate() {
            list = list.child(self.template_row(ix, last, template, cx));
        }
        v_flex()
            .w_full()
            .gap_3()
            .child(h_flex().justify_end().child(add))
            .child(list)
            .into_any_element()
    }

    /// "Şablon ekle": yeni kalıp, kartın kimliğiyle.
    pub(super) fn add_template_button(&self) -> Button {
        let library = self.library.clone();
        let card_id = self.card.id;
        Button::new("template-add")
            .small()
            .outline()
            .icon(Lucide::Plus)
            .label(tr!("builder.add_template"))
            .on_click(move |_, window, cx| {
                let template = Template {
                    card_id,
                    ..Default::default()
                };
                form::open(library.clone(), Target::Template(template), window, cx);
            })
    }

    fn template_row(
        &self,
        ix: usize,
        last: usize,
        template: &Template,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = template.id;
        let title = SharedString::from(template.title.clone());
        let command = template.command.clone();
        let source = template.source.clone();
        let description = template.description.clone();
        let has_fields = template::has_fields(&command);
        let highlighted = self.highlight == Some(id);
        let (accent, primary, muted, border) = {
            let theme = cx.theme();
            (
                theme.accent,
                theme.primary,
                theme.muted_foreground,
                theme.border,
            )
        };
        let drag = DragTemplate {
            id,
            title: title.clone(),
        };

        let (cmd, src) = (command.clone(), source.clone());
        let run = Button::new(key("tpl-run", id))
            .small()
            .ghost()
            .icon(Lucide::Play)
            .tooltip(if has_fields {
                tr!("command.paste_and_fill")
            } else {
                tr!("builder.run")
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.run(cmd.clone(), src.clone(), window, cx)
            }));

        let (cmd, src) = (command.clone(), source.clone());
        let copy = Button::new(key("tpl-copy", id))
            .small()
            .ghost()
            .icon(Lucide::Copy)
            .tooltip(tr!("command.copy"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.copy(cmd.clone(), src.clone(), window, cx)
            }));

        let (cmd, src) = (command.clone(), source.clone());
        let paste = Button::new(key("tpl-paste", id))
            .small()
            .ghost()
            .icon(Lucide::ClipboardPaste)
            .tooltip(tr!("builder.paste"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.load_source(&cmd, &src, Some(id), window, cx);
            }));

        let tpl = template.clone();
        let edit = Button::new(key("tpl-edit", id))
            .small()
            .ghost()
            .icon(Lucide::Pencil)
            .tooltip(tr!("builder.edit"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                form::open(
                    this.library.clone(),
                    Target::Template(tpl.clone()),
                    window,
                    cx,
                );
            }));

        let delete = Button::new(key("tpl-delete", id))
            .small()
            .ghost()
            .icon(Lucide::Trash)
            .tooltip(tr!("builder.delete"))
            .on_click(cx.listener(move |_, _: &ClickEvent, window, cx| {
                let me = cx.entity();
                BuilderView::confirm(
                    window,
                    cx,
                    tr!("builder.delete_title"),
                    tr!("builder.delete_body"),
                    move |_, cx| {
                        me.update(cx, |this, cx| this.delete_template(id, cx));
                    },
                );
            }));

        let up = Button::new(key("tpl-up", id))
            .small()
            .ghost()
            .icon(Lucide::ArrowUp)
            .tooltip(tr!("builder.move_up"))
            .disabled(ix == 0)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.reorder(ix, ix - 1, cx);
            }));

        let down = Button::new(key("tpl-down", id))
            .small()
            .ghost()
            .icon(Lucide::ArrowDown)
            .tooltip(tr!("builder.move_down"))
            .disabled(ix == last)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.reorder(ix, ix + 1, cx);
            }));

        // Sürükleme tutamacı; satırın kendisi bırakma hedefidir.
        let handle = div()
            .id(key("tpl-grip", id))
            .p_1()
            .cursor_pointer()
            .child(Icon::new(Lucide::GripVertical).text_color(muted))
            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()));

        let mut row = h_flex()
            .id(key("tpl-row", id))
            .w_full()
            .gap_2()
            .items_center()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(border)
            .when(highlighted, |el| el.bg(accent.opacity(0.5)))
            .drag_over::<DragTemplate>(move |style, _, _, _| style.border_color(primary))
            .on_drop(cx.listener(move |this, dragged: &DragTemplate, _, cx| {
                this.move_template(dragged.id, id, cx)
            }))
            .child(handle)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_sm().child(command_text(&command, cx))),
            )
            .child(run)
            .child(copy)
            .child(paste)
            .child(edit)
            .child(delete)
            .child(up)
            .child(down);
        if !description.is_empty() {
            let hint = SharedString::from(description);
            row = row.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx));
        }
        row.into_any_element()
    }

    pub(super) fn reorder(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let item = self.templates.remove(from);
        self.templates.insert(to, item);
        let ids = self.templates.iter().map(|t| t.id).collect();
        self.library
            .update(cx, |library, cx| library.order_templates(ids, cx));
        cx.notify();
    }

    pub(super) fn move_template(&mut self, dragged: i64, target: i64, cx: &mut Context<Self>) {
        let from = self.templates.iter().position(|t| t.id == dragged);
        let to = self.templates.iter().position(|t| t.id == target);
        if let (Some(from), Some(to)) = (from, to)
            && from != to
        {
            self.reorder(from, to, cx);
        }
    }

    pub(super) fn delete_template(&mut self, id: i64, cx: &mut Context<Self>) {
        self.templates.retain(|t| t.id != id);
        self.library
            .update(cx, |library, cx| library.delete_template(id, cx));
        cx.notify();
    }

    /// Kalıbı ~2 sn vurgular.
    fn show_template(&mut self, id: i64, cx: &mut Context<Self>) {
        self.tab = BuilderTab::Templates;
        self.highlight = Some(id);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                if this.highlight == Some(id) {
                    this.highlight = None;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Oluşturucuda açılan kalıbın komutunu değiştirir; adı ve sırası kalır.
    pub(super) fn update_template(
        &mut self,
        template: Template,
        command: String,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = template.id;
        let template = Template {
            command,
            source,
            ..template
        };
        if let Some(known) = self.templates.iter_mut().find(|known| known.id == id) {
            *known = template.clone();
        }
        self.library.update(cx, |library, cx| {
            let _ = library.put_template(template, cx);
        });
        window.push_notification(Notification::success(tr!("builder.saved")), cx);
        self.show_template(id, cx);
    }

    /// Kalıp olarak sakla. Aynı komut varsa yenisi eklenmez; var olan satır vurgulanır.
    pub(super) fn save_as_template(
        &mut self,
        title: String,
        command: String,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab = BuilderTab::Templates;
        if let Some(existing) = self
            .templates
            .iter()
            .find(|t| t.command == command)
            .map(|t| t.id)
        {
            self.show_template(existing, cx);
            return;
        }
        let template = Template {
            id: 0,
            card_id: self.card.id,
            title,
            description: String::new(),
            command,
            source,
        };
        let rx = self
            .library
            .update(cx, |library, cx| library.put_template(template.clone(), cx));
        window.push_notification(Notification::success(tr!("builder.saved")), cx);
        cx.spawn(async move |this, cx| {
            let Ok(id) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                // Kütüphane bildirimi kartı daha önce yenilemiş olabilir.
                if this.templates.iter().all(|known| known.id != id) {
                    this.templates.insert(0, Template { id, ..template });
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Ad sorulan küçük diyalog; onaylanınca `save_as_template` çağrılır.
    pub(super) fn open_save_dialog(
        &self,
        command: String,
        source: Source,
        suggested: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("builder.save_hint"))
                .default_value(suggested)
        });
        let me = cx.entity();
        let command = Rc::new(command);
        let source = Rc::new(source);
        window.open_dialog(cx, move |dialog, _, _| {
            let (input_ok, me, command, source) =
                (input.clone(), me.clone(), command.clone(), source.clone());
            dialog
                .title(tr!("builder.save_title"))
                .w(px(420.))
                .child(Input::new(&input))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("save-cancel")
                                .outline()
                                .label(tr!("common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("save-ok")
                                .primary()
                                .label(tr!("builder.save_ok"))
                                .on_click(move |_, window, cx| {
                                    let name = input_ok.read(cx).value().trim().to_string();
                                    if name.is_empty() {
                                        return;
                                    }
                                    let command = command.to_string();
                                    let source = source.as_ref().clone();
                                    me.update(cx, |this, cx| {
                                        this.save_as_template(name, command, source, window, cx)
                                    });
                                    window.close_dialog(cx);
                                }),
                        ),
                )
        });
    }
}
