//! Not penceresi: metin notu ya da yapılacaklar listesi. Yeni not küçük bir formda
//! yazılır; kayıtlı not büyük pencerede açılır, orada hem okunur hem düzenlenir.

use std::{cell::Cell, iter};

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        calendar::Date as Picked,
        checkbox::Checkbox,
        date_picker::{DatePicker, DatePickerState},
        dialog::DialogFooter,
        h_flex,
        input::{Enter, IndentInline, Input, InputState, OutdentInline, Textarea, TextareaState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use jiff::civil;

use crate::{
    i18n::tr,
    library::{Library, ago, now},
    notes::{Note, NoteKind, TodoItem},
    ui::label,
};

pub struct NoteForm {
    library: Entity<Library>,
    /// 0: yeni not.
    id: i64,
    kind: NoteKind,
    /// Düzenlenen notun listedeki yeri değişmez.
    order: i64,
    updated: i64,
    /// Arşivdeki not düzenlenince arşivde kalır.
    archived: Option<i64>,
    title: Entity<InputState>,
    /// Yalnız metin notunda.
    body: Option<Entity<TextareaState>>,
    /// Yalnız yapılacaklar listesinde; sırası ekran sırasıdır.
    rows: Vec<Row>,
    next_row: u64,
    session: Option<i64>,
    sessions: Vec<(i64, SharedString)>,
    /// Kayıtlı notun son hâli; maddeler işaretlenince yazılır.
    stored: Note,
    /// Son gönderimin uyarısı.
    missing: Option<SharedString>,
}

/// Yapılacaklar listesindeki bir madde. Kimlik, satır ekleme ve silmede
/// dizin değil bu sayı kullanılsın diye vardır.
struct Row {
    key: u64,
    /// Uzun madde alt satıra sarılır; Enter yeni madde açtığı için metin tek satırdır.
    text: Entity<TextareaState>,
    due: Entity<DatePickerState>,
    done: bool,
    /// Kayıtlı nottaki sırası; pencerede eklenen maddede yoktur.
    saved: Option<usize>,
}

pub fn open(
    library: Entity<Library>,
    note: Note,
    sessions: Vec<(i64, SharedString)>,
    window: &mut Window,
    cx: &mut App,
) {
    let is_new = note.id == 0;
    // Başlık, düğme ve pencere boşlukları dışında kalan yükseklik.
    let room = |window: &Window| (window.viewport_size().height - px(260.)).max(px(120.));
    let (min_rows, max_rows) = if is_new {
        (6, 16)
    } else {
        // Oturum ve metin başlığı da pencereye sığsın.
        let rows = ((room(window) - px(120.)) / window.line_height()) as usize;
        (6, rows.max(6))
    };
    let form =
        cx.new(|cx| NoteForm::new(library, note, sessions, (min_rows, max_rows), window, cx));
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            form.read(cx).title.focus_handle(cx).focus(window, cx);
        }
        let on_ok = form.clone();
        let on_click = form.clone();
        let heading = if is_new {
            tr!("note.new_title").into_any_element()
        } else {
            // Sağdaki kapatma düğmesine yer kalsın.
            div()
                .pr_6()
                .child(Input::new(&form.read(cx).title))
                .into_any_element()
        };
        let width = if is_new { px(560.) } else { px(860.) };
        dialog
            .title(heading)
            .w(width.min(window.viewport_size().width - px(48.)))
            // Dışarıya yanlışlıkla tıklamak yazılanları silmesin.
            .overlay_closable(false)
            .on_ok(move |_, _, cx| on_ok.update(cx, |form, cx| form.submit(cx)))
            // Yüksek pencerede içerik kaydırılır, düğmeler görünür kalır.
            .child(
                div()
                    .id("note-form-body")
                    .max_h(room(window))
                    .overflow_y_scroll()
                    .child(form.clone()),
            )
            .footer(
                DialogFooter::new()
                    .when(is_new, |footer| {
                        footer.child(
                            Button::new("cancel")
                                .outline()
                                .label(tr!("common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                    })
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

impl NoteForm {
    fn new(
        library: Entity<Library>,
        note: Note,
        sessions: Vec<(i64, SharedString)>,
        (min_rows, max_rows): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("note.title_hint"))
                .default_value(note.title.clone())
        });
        let body = (note.kind == NoteKind::Text).then(|| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(min_rows, max_rows)
                    .placeholder(tr!("note.body_hint"))
                    .default_value(note.body.clone())
            })
        });
        let mut this = Self {
            library,
            id: note.id,
            kind: note.kind,
            order: note.rank(),
            updated: note.updated,
            archived: note.archived,
            title,
            body,
            rows: Vec::new(),
            next_row: 0,
            session: note.session,
            sessions,
            stored: note.clone(),
            missing: None,
        };
        if note.kind == NoteKind::Todo {
            if note.items.is_empty() {
                this.insert_row(0, TodoItem::default(), None, window, cx);
            }
            for (ix, item) in note.items.into_iter().enumerate() {
                this.insert_row(ix, item, Some(ix), window, cx);
            }
        }
        this
    }

    /// Yeni madde satırı; kimliği döner.
    fn insert_row(
        &mut self,
        at: usize,
        item: TodoItem,
        saved: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let key = self.next_row;
        self.next_row += 1;
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .placeholder(tr!("note.item_hint"))
                .default_value(item.text.clone())
        });
        let due =
            cx.new(|cx| DatePickerState::new(window, cx).date_format(tr!("note.date_format")));
        if let Some(day) = item.due {
            due.update(cx, |state, cx| {
                state.set_date(Picked::Single(Some(day)), window, cx)
            });
        }
        let at = at.min(self.rows.len());
        self.rows.insert(
            at,
            Row {
                key,
                text,
                due,
                done: item.done,
                saved,
            },
        );
        key
    }

    fn focus_row(&self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.iter().find(|row| row.key == key) {
            row.text.focus_handle(cx).focus(window, cx);
        }
    }

    /// Madde kutusunda Enter: altına yeni madde açılır ve odak oraya geçer.
    /// Pencere onaylanmaz.
    fn on_enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .rows
            .iter()
            .position(|row| row.text.read(cx).focus_handle(cx).is_focused(window));
        let Some(ix) = focused else {
            return;
        };
        cx.stop_propagation();
        let key = self.insert_row(ix + 1, TodoItem::default(), None, window, cx);
        self.focus_row(key, window, cx);
        cx.notify();
    }

    /// Maddeyi işaretler. Kayıtlı madde, karttaki gibi hemen kaydedilir; penceredeki
    /// öteki değişiklikler Kaydet'i bekler.
    fn set_done(&mut self, key: u64, done: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter_mut().find(|row| row.key == key) else {
            return;
        };
        row.done = done;
        if let Some(item) = row.saved.and_then(|ix| self.stored.items.get_mut(ix)) {
            item.done = done;
            let note = self.stored.clone();
            self.library
                .update(cx, |library, cx| library.save_note(note, cx));
        }
        cx.notify();
    }

    /// Kaydeder; eksik bir şey varsa uyarıp `false` döner.
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let title = self.title.read(cx).value().trim().to_string();
        let body = match &self.body {
            Some(body) => body.read(cx).value().trim().to_string(),
            None => String::new(),
        };
        let items: Vec<TodoItem> = self
            .rows
            .iter()
            .filter_map(|row| {
                // Yapıştırılan metin çok satırlı olabilir.
                let text = row.text.read(cx).value();
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                (!text.is_empty()).then(|| TodoItem {
                    text,
                    done: row.done,
                    due: picked(row.due.read(cx).date()),
                })
            })
            .collect();
        if title.is_empty() && body.is_empty() && items.is_empty() {
            self.missing = Some(tr!("note.empty"));
            cx.notify();
            return false;
        }
        // Başlık yoksa gövdenin ya da ilk maddenin ilk satırı.
        let title = if title.is_empty() {
            body.lines()
                .find(|line| !line.trim().is_empty())
                .map(|line| line.trim().to_string())
                .or_else(|| items.first().map(|item| item.text.clone()))
                .unwrap_or_default()
        } else {
            title
        };
        let note = Note {
            id: self.id,
            kind: self.kind,
            title,
            body,
            items,
            session: self.session,
            updated: now(),
            // Yeni notta 0'dır; kayıt zamanı yerine geçer, not en üste gelir.
            order: self.order,
            archived: self.archived,
        };
        self.library
            .update(cx, |library, cx| library.save_note(note, cx));
        true
    }

    /// "Oturum" satırı: tüm oturumlar ya da bir oturum.
    fn session_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self
            .session
            .and_then(|id| {
                self.sessions
                    .iter()
                    .find(|(sid, _)| *sid == id)
                    .map(|(_, name)| name.clone())
            })
            .unwrap_or_else(|| tr!("note.all_sessions"));
        let choices: Vec<(Option<i64>, SharedString)> =
            iter::once((None, tr!("note.all_sessions")))
                .chain(
                    self.sessions
                        .iter()
                        .map(|(id, name)| (Some(*id), name.clone())),
                )
                .collect();
        let this = cx.entity().downgrade();
        label(tr!("note.session"), cx).items_start().child(
            Button::new("note-session")
                .outline()
                .small()
                .dropdown_caret(true)
                .label(current)
                .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                    choices.iter().fold(menu, |menu, (id, name)| {
                        let (target, id) = (this.clone(), *id);
                        menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                            let _ = target.update(cx, |form, cx| {
                                form.session = id;
                                cx.notify();
                            });
                        }))
                    })
                }),
        )
    }

    fn render_row(&self, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let key = row.key;
        h_flex()
            .gap_2()
            .items_start()
            .child(
                div().flex_none().pt(px(4.)).child(
                    Checkbox::new(SharedString::from(format!("note-row-done-{key}")))
                        .checked(row.done)
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            this.set_done(key, *checked, cx);
                        })),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Textarea::new(&row.text).small()),
            )
            .child(
                div().flex_none().w(px(140.)).child(
                    DatePicker::new(&row.due)
                        .small()
                        .cleanable(true)
                        .placeholder(tr!("note.due_hint")),
                ),
            )
            .child(
                Button::new(SharedString::from(format!("note-row-remove-{key}")))
                    .icon(Lucide::X)
                    .ghost()
                    .xsmall()
                    .tab_stop(false)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.rows.retain(|row| row.key != key);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

impl Render for NoteForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        let mut form = v_flex().gap_4();
        form = if self.id == 0 {
            form.child(label(tr!("note.title_label"), cx).child(Input::new(&self.title)))
                .child(self.session_picker(cx))
        } else {
            // Başlık kutusu pencerenin başlığındadır.
            form.child(
                h_flex()
                    .justify_between()
                    .items_end()
                    .child(self.session_picker(cx))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(ago(self.updated, now())),
                    ),
            )
        };
        match self.kind {
            NoteKind::Text => {
                if let Some(body) = &self.body {
                    form = form.child(label(tr!("note.body_label"), cx).child(Textarea::new(body)));
                }
            }
            NoteKind::Todo => {
                let rows = v_flex()
                    .gap_2()
                    .capture_action(cx.listener(Self::on_enter))
                    // Madde kutusunda Tab girinti değil, sıradaki alandır.
                    .capture_action(|_: &IndentInline, window, cx| {
                        cx.stop_propagation();
                        window.focus_next(cx);
                    })
                    .capture_action(|_: &OutdentInline, window, cx| {
                        cx.stop_propagation();
                        window.focus_prev(cx);
                    })
                    .children(self.rows.iter().map(|row| self.render_row(row, cx)));
                form = form
                    .child(label(tr!("note.items_label"), cx).child(rows))
                    .child(
                        h_flex().child(
                            Button::new("note-add-item")
                                .outline()
                                .small()
                                .icon(IconName::Plus)
                                .label(tr!("note.add_item"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let key = this.insert_row(
                                        this.rows.len(),
                                        TodoItem::default(),
                                        None,
                                        window,
                                        cx,
                                    );
                                    this.focus_row(key, window, cx);
                                    cx.notify();
                                })),
                        ),
                    );
            }
        }
        form.when_some(self.missing.clone(), |el, message| {
            el.child(div().text_xs().text_color(danger).child(message))
        })
    }
}

/// Seçilen tarih; aralık seçimi olmadığı için yalnız tek gün kullanılır.
fn picked(date: Picked) -> Option<civil::Date> {
    match date {
        Picked::Single(day) => day,
        Picked::Range(start, _) => start,
    }
}
