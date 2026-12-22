//! Notu okuma penceresi. Kartlarda yalnız baş tarafı görünen uzun notların tamamı
//! burada açılır; metin seçilip kopyalanabilir, maddeler işaretlenebilir.

use gpui_kit::{
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dialog::DialogFooter,
        h_flex,
        input::{Textarea, TextareaState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use jiff::civil::Date;

use crate::{
    i18n::tr,
    library::{Library, ago, now},
    note_form,
    notes::{self, Note, NoteKind, TodoItem},
};

struct NoteView {
    library: Entity<Library>,
    note: Note,
    /// Yalnız metin notunda; salt okunur.
    body: Option<Entity<TextareaState>>,
    session: Option<SharedString>,
    _library_changed: Subscription,
}

pub fn open(
    library: Entity<Library>,
    note: Note,
    sessions: Vec<(i64, SharedString)>,
    window: &mut Window,
    cx: &mut App,
) {
    // Başlık, düğmeler ve pencere boşlukları dışında kalan yükseklik.
    let room = |window: &Window| (window.viewport_size().height - px(300.)).max(px(120.));
    let rows = (room(window) / window.line_height()) as usize;
    let session = sessions
        .iter()
        .find(|(id, _)| Some(*id) == note.session)
        .map(|(_, name)| name.clone());
    let view = cx.new(|cx| {
        let body = (note.kind == NoteKind::Text).then(|| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(3, rows.max(3))
                    .default_value(note.body.clone())
            })
        });
        // Bildirimdeki "Geri al" notu pencere açıkken de değiştirebilir.
        let changed = cx.observe(&library, |this: &mut NoteView, library, cx| {
            let notes = library.read(cx).notes();
            if let Some(note) = notes.iter().find(|note| note.id == this.note.id) {
                this.note = note.clone();
                cx.notify();
            }
        });
        NoteView {
            library: library.clone(),
            note,
            body,
            session,
            _library_changed: changed,
        }
    });
    window.open_dialog(cx, move |dialog, window, cx| {
        let (edited, library, sessions) = (view.clone(), library.clone(), sessions.clone());
        dialog
            .title(
                // Sağdaki kapatma düğmesine yer kalsın.
                div()
                    .pr_6()
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(view.read(cx).note.title.clone()),
            )
            .w(px(860.).min(window.viewport_size().width - px(48.)))
            .child(
                div()
                    .id("note-view-body")
                    .max_h(room(window) + px(40.))
                    .overflow_y_scroll()
                    .child(view.clone()),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("note-view-edit")
                            .outline()
                            .label(tr!("note.edit"))
                            .on_click(move |_, window, cx| {
                                let note = edited.read(cx).note.clone();
                                window.close_dialog(cx);
                                note_form::open(
                                    library.clone(),
                                    note,
                                    sessions.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("note-view-close")
                            .primary()
                            .label(tr!("note.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    });
}

impl NoteView {
    fn toggle_item(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.note.items.get_mut(ix) {
            item.done = !item.done;
        }
        let note = self.note.clone();
        self.library
            .update(cx, |library, cx| library.save_note(note, cx));
        cx.notify();
    }
}

impl Render for NoteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let note = &self.note;
        let progress = (note.kind == NoteKind::Todo).then(|| note.progress());
        // Arşivdeki maddeler gecikmiş sayılmaz.
        let today = note.archived.is_none().then(notes::today);
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .text_xs()
                    .text_color(muted)
                    .children(progress)
                    .children(self.session.clone())
                    .child(ago(note.updated, now())),
            )
            .children(
                self.body
                    .as_ref()
                    .map(|body| Textarea::new(body).readonly(true)),
            )
            .children(note.items.iter().enumerate().map(|(ix, item)| {
                let toggle = Checkbox::new(("note-view-item", ix))
                    .checked(item.done)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_item(ix, cx)));
                item_row(item, toggle, today, None, cx)
            }))
    }
}

/// Yapılacaklar listesinin bir satırı; kartta ve okuma penceresinde aynıdır.
/// `today` yoksa madde gecikmiş gösterilmez, `lines` metni o kadar satırda keser.
pub fn item_row(
    item: &TodoItem,
    toggle: Checkbox,
    today: Option<Date>,
    lines: Option<usize>,
    cx: &App,
) -> Div {
    let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
    let overdue = today.is_some_and(|today| item.is_overdue(today));
    let due = item.due.map(|due| {
        let text = due.strftime(tr!("note.date_format").as_ref()).to_string();
        if overdue {
            tr!("note.overdue_on", date = text)
        } else {
            text.into()
        }
    });
    h_flex()
        .gap_2()
        .items_start()
        // Kutu, metnin ilk satırıyla aynı hizada dursun.
        .child(div().flex_none().pt(px(3.)).child(toggle))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .whitespace_normal()
                .when_some(lines, |el, lines| el.line_clamp(lines).text_ellipsis())
                .when(item.done, |el| el.line_through().text_color(muted))
                .when(overdue, |el| el.text_color(danger))
                .child(item.text.clone()),
        )
        .children(due.map(|due| {
            div()
                .flex_none()
                .pt(px(2.))
                .text_xs()
                .text_color(if overdue { danger } else { muted })
                .child(due)
        }))
}
