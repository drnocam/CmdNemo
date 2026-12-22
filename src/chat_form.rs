//! Sohbetin adını ya da bir soruyu ve yanıtını düzenleme penceresi.

use std::cell::Cell;

use gpui_kit::{
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        input::{Input, InputState, Textarea, TextareaState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    chats::{Chat, Message},
    i18n::tr,
    library::Library,
    ui::label,
};

enum Fields {
    Name(Entity<InputState>),
    Message {
        asked: i64,
        question: Entity<TextareaState>,
        /// Yanıtsız soruda yoktur: pencere açıkken gelen yanıt ezilmesin.
        answer: Option<Entity<TextareaState>>,
    },
}

pub struct ChatForm {
    library: Entity<Library>,
    chat: i64,
    fields: Fields,
    missing: bool,
}

pub fn rename(library: Entity<Library>, chat: &Chat, window: &mut Window, cx: &mut App) {
    let name = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(tr!("ai.name_hint"))
            .default_value(chat.name().to_string())
    });
    let focus = name.focus_handle(cx);
    open(library, chat.id, Fields::Name(name), focus, window, cx);
}

pub fn edit(
    library: Entity<Library>,
    chat: i64,
    message: &Message,
    window: &mut Window,
    cx: &mut App,
) {
    let mut area = |text: &str, rows: usize| {
        let text = text.to_string();
        cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, rows)
                .default_value(text)
        })
    };
    let question = area(&message.question, 6);
    let answer = (!message.answer.is_empty()).then(|| area(&message.answer, 18));
    let focus = question.focus_handle(cx);
    let fields = Fields::Message {
        asked: message.asked,
        question,
        answer,
    };
    open(library, chat, fields, focus, window, cx);
}

fn open(
    library: Entity<Library>,
    chat: i64,
    fields: Fields,
    focus: FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, width) = match fields {
        Fields::Name(_) => (tr!("ai.rename"), px(420.)),
        Fields::Message { .. } => (tr!("ai.edit"), px(720.)),
    };
    let form = cx.new(|_| ChatForm {
        library,
        chat,
        fields,
        missing: false,
    });
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let on_ok = form.clone();
        let on_click = form.clone();
        let room = (window.viewport_size().height - px(260.)).max(px(120.));
        dialog
            .title(title.clone())
            .w(width.min(window.viewport_size().width - px(48.)))
            // Dışarıya yanlışlıkla tıklamak yazılanları silmesin.
            .overlay_closable(false)
            .on_ok(move |_, _, cx| on_ok.update(cx, |form, cx| form.submit(cx)))
            .child(
                div()
                    .id("chat-form-body")
                    .max_h(room)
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

impl ChatForm {
    /// Kaydeder; soru boşsa uyarıp `false` döner.
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        // Pencere açıkken yanıt gelmiş olabilir; güncel kayıt değiştirilir.
        let Some(mut chat) = self.library.read(cx).chat(self.chat).cloned() else {
            return true;
        };
        match &self.fields {
            Fields::Name(name) => {
                let name = name.read(cx).value().trim().to_string();
                // Ad değişmediyse ilk soruyu izlemeyi sürdürür.
                if name != chat.name() {
                    chat.title = name;
                }
            }
            Fields::Message {
                asked,
                question,
                answer,
            } => {
                let question = question.read(cx).value().trim().to_string();
                if question.is_empty() {
                    self.missing = true;
                    cx.notify();
                    return false;
                }
                let answer = answer
                    .as_ref()
                    .map(|answer| answer.read(cx).value().trim().to_string());
                let message = chat.messages.iter_mut().find(|m| m.asked == *asked);
                if let Some(message) = message {
                    message.question = question;
                    if let Some(answer) = answer {
                        message.answer = answer;
                    }
                }
            }
        }
        self.library
            .update(cx, |library, cx| library.save_chat(chat, cx));
        true
    }
}

impl Render for ChatForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        let form = v_flex().gap_4();
        match &self.fields {
            Fields::Name(name) => form.child(Input::new(name)),
            Fields::Message {
                question, answer, ..
            } => form
                .child(label(tr!("ai.question"), cx).child(Textarea::new(question)))
                .when_some(answer.as_ref(), |el, answer| {
                    el.child(
                        label(tr!("ai.answer"), cx)
                            .child(Textarea::new(answer))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(tr!("ai.answer_hint")),
                            ),
                    )
                })
                .when(self.missing, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(danger)
                            .child(tr!("ai.question_missing")),
                    )
                }),
        }
    }
}
