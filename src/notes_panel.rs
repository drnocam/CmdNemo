//! Sağ panelin notlar sekmesi: arama, oturum ve gecikme süzgeçleri ile not
//! kartları. Notlar bellekteki listeden süzülüp sıralanır; düzenleme formu
//! [`note_form`] içindedir.

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        notification::Notification,
        scroll::ScrollableElement as _,
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    i18n::{Language, tr},
    library::{Library, ago, now},
    note_form,
    notes::{self, Note, NoteKind},
};

pub struct NotesPanel {
    library: Entity<Library>,
    search: Entity<InputState>,
    /// Açık olan oturum; yoksa "Bu oturum" süzgeci kullanılamaz.
    session: Option<(i64, SharedString)>,
    /// Tüm oturumlar, not kartındaki ad ve formdaki seçim için.
    sessions: Vec<(i64, SharedString)>,
    only_session: bool,
    only_overdue: bool,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl NotesPanel {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("note.search")));
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe(&library, |this, library, cx| {
                // Son geciken madde de bitince süzgeç boş listede takılı kalmasın.
                if this.only_overdue && library.read(cx).overdue_count() == 0 {
                    this.only_overdue = false;
                }
                cx.notify();
            }),
            // Yer tutucu, arama kutusunda saklanır; dil değişince yenilenir.
            cx.observe_global_in::<Language>(window, |this, window, cx| {
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(tr!("note.search"), window, cx)
                });
            }),
        ];
        Self {
            library,
            search,
            session: None,
            sessions: Vec::new(),
            only_session: false,
            only_overdue: false,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Açık oturumu ve tüm oturumların adlarını alır; değişmemişse bir şey yapmaz.
    pub fn set_sessions(
        &mut self,
        current: Option<(i64, SharedString)>,
        sessions: Vec<(i64, SharedString)>,
        cx: &mut Context<Self>,
    ) {
        if self.session == current && self.sessions == sessions {
            return;
        }
        if current.is_none() {
            self.only_session = false;
        }
        self.session = current;
        self.sessions = sessions;
        cx.notify();
    }

    /// Gecikmiş maddeler süzgecine geçer; arama temizlenir ki liste boş kalmasın.
    pub fn show_overdue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search.read(cx).value().is_empty() {
            self.search
                .update(cx, |search, cx| search.set_value("", window, cx));
        }
        self.only_session = false;
        self.only_overdue = true;
        cx.notify();
    }

    fn session_id(&self) -> Option<i64> {
        self.session.as_ref().map(|(id, _)| *id)
    }

    /// Süzgeçlerden geçen notlar, sıralı.
    fn visible(&self, cx: &App) -> Vec<Note> {
        let today = notes::today();
        let query = self.search.read(cx).value();
        let library = self.library.read(cx);
        let session = self.session_id();
        notes::sorted(library.notes(), today)
            .into_iter()
            .filter(|note| match session {
                Some(id) if self.only_session => note.session == Some(id),
                _ => true,
            })
            .filter(|note| !self.only_overdue || note.overdue(today) > 0)
            .filter(|note| note.matches(&query))
            .cloned()
            .collect()
    }

    /// Yeni not; "Bu oturum" süzgecindeyken bu oturuma bağlanır.
    fn add(&mut self, kind: NoteKind, window: &mut Window, cx: &mut Context<Self>) {
        let note = Note {
            kind,
            session: if self.only_session {
                self.session_id()
            } else {
                None
            },
            ..Default::default()
        };
        note_form::open(
            self.library.clone(),
            note,
            self.sessions.clone(),
            window,
            cx,
        );
    }

    fn edit(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let note = self
            .library
            .read(cx)
            .notes()
            .iter()
            .find(|note| note.id == id)
            .cloned();
        if let Some(note) = note {
            note_form::open(
                self.library.clone(),
                note,
                self.sessions.clone(),
                window,
                cx,
            );
        }
    }

    /// Maddenin tamamlandı durumunu değiştirir ve hemen kaydeder. Not zamanı değişmez.
    fn toggle_item(&mut self, id: i64, ix: usize, cx: &mut Context<Self>) {
        let note = self
            .library
            .read(cx)
            .notes()
            .iter()
            .find(|note| note.id == id)
            .cloned();
        let Some(mut note) = note else {
            return;
        };
        if let Some(item) = note.items.get_mut(ix) {
            item.done = !item.done;
        }
        self.library
            .update(cx, |library, cx| library.save_note(note, cx));
    }

    /// Hemen siler; geri alma bildirimi notu aynı kimlikle geri koyar.
    fn delete(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let deleted = self
            .library
            .update(cx, |library, cx| library.delete_note(id, cx));
        let Some(deleted) = deleted else {
            return;
        };
        let deleted = std::rc::Rc::new(deleted);
        let library = self.library.clone();
        window.push_notification(
            Notification::info(tr!("note.deleted"))
                .action(move |_, _, cx| {
                    let (library, deleted) = (library.clone(), deleted.clone());
                    Button::new("undo")
                        .label(tr!("command.undo"))
                        .small()
                        .outline()
                        .on_click(cx.listener(move |toast, _, window, cx| {
                            library.update(cx, |library, cx| {
                                library.save_note((*deleted).clone(), cx)
                            });
                            toast.dismiss(window, cx);
                        }))
                })
                .autohide(true),
            cx,
        );
    }

    fn render_empty(&self, cx: &App) -> impl IntoElement {
        let text = if self.library.read(cx).notes().is_empty() {
            tr!("note.none")
        } else {
            tr!("note.no_match")
        };
        v_flex()
            .size_full()
            .p_6()
            .gap_3()
            .items_center()
            .text_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text)
    }

    fn render_card(&self, note: &Note, cx: &mut Context<Self>) -> AnyElement {
        let today = notes::today();
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        let id = note.id;
        let overdue = note.overdue(today) > 0;
        let kind_icon = match note.kind {
            NoteKind::Text => Lucide::StickyNote,
            NoteKind::Todo => Lucide::ListTodo,
        };
        let title_row = h_flex()
            .gap_1()
            .items_center()
            .child(Icon::new(kind_icon).small().text_color(muted))
            .child(
                div()
                    .id(SharedString::from(format!("note-title-{id}")))
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .cursor_pointer()
                    .child(note.title.clone())
                    .on_click(cx.listener(move |this, _, window, cx| this.edit(id, window, cx))),
            )
            .child(
                Button::new(SharedString::from(format!("note-edit-{id}")))
                    .icon(Lucide::Pencil)
                    .ghost()
                    .xsmall()
                    .tooltip(tr!("note.edit"))
                    .on_click(cx.listener(move |this, _, window, cx| this.edit(id, window, cx))),
            )
            .child(
                Button::new(SharedString::from(format!("note-delete-{id}")))
                    .icon(Lucide::Trash)
                    .ghost()
                    .xsmall()
                    .tooltip(tr!("note.delete"))
                    .on_click(cx.listener(move |this, _, window, cx| this.delete(id, window, cx))),
            );

        let body = match note.kind {
            NoteKind::Text => div()
                .text_sm()
                .line_clamp(4)
                .whitespace_normal()
                .child(note.body.clone())
                .into_any_element(),
            NoteKind::Todo => {
                let done = note.items.iter().filter(|item| item.done).count();
                let format = tr!("note.date_format");
                v_flex()
                    .gap_1()
                    .when(!note.items.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{done}/{}", note.items.len())),
                        )
                    })
                    .children(note.items.iter().enumerate().map(|(ix, item)| {
                        let item_overdue = item.is_overdue(today);
                        let due = item.due.map(|due| {
                            let text = due.strftime(format.as_ref()).to_string();
                            if item_overdue {
                                tr!("note.overdue_on", date = text)
                            } else {
                                text.into()
                            }
                        });
                        h_flex()
                            .gap_2()
                            .items_start()
                            // Kutu, metnin ilk satırıyla aynı hizada dursun.
                            .child(
                                div().flex_none().pt(px(3.)).child(
                                    Checkbox::new(SharedString::from(format!(
                                        "note-item-{id}-{ix}"
                                    )))
                                    .checked(item.done)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_item(id, ix, cx)
                                    })),
                                ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .whitespace_normal()
                                    .when(item.done, |el| el.line_through().text_color(muted))
                                    .when(item_overdue, |el| el.text_color(danger))
                                    .child(item.text.clone()),
                            )
                            .children(due.map(|due| {
                                div()
                                    .flex_none()
                                    .pt(px(2.))
                                    .text_xs()
                                    .text_color(if item_overdue { danger } else { muted })
                                    .child(due)
                            }))
                    }))
                    .into_any_element()
            }
        };

        let session = self
            .sessions
            .iter()
            .find(|(sid, _)| Some(*sid) == note.session)
            .map(|(_, name)| name.clone());
        let footer = h_flex()
            .justify_between()
            .gap_2()
            .text_xs()
            .text_color(muted)
            .child(div().min_w_0().truncate().children(session))
            .child(ago(note.updated, now()));

        v_flex()
            .gap_1()
            .p_2()
            .border_1()
            .rounded_md()
            .border_color(if overdue { danger } else { cx.theme().border })
            .child(title_row)
            .child(body)
            .child(footer)
            .into_any_element()
    }
}

impl Render for NotesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let overdue = self.library.read(cx).overdue_count();
        let session = self.session_id();
        let scope = usize::from(session.is_some() && self.only_session);
        let notes = self.visible(cx);
        let this = cx.entity().downgrade();
        let chip_active = self.only_overdue;

        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(
                        h_flex().justify_end().child(
                            Button::new("note-new")
                                .icon(IconName::Plus)
                                .label(tr!("note.new"))
                                .outline()
                                .small()
                                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                    let (text, todo) = (this.clone(), this.clone());
                                    menu.item(
                                        PopupMenuItem::new(tr!("note.text_kind"))
                                            .icon(Lucide::StickyNote)
                                            .on_click(move |_, window, cx| {
                                                let _ = text.update(cx, |this, cx| {
                                                    this.add(NoteKind::Text, window, cx)
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new(tr!("note.todo_kind"))
                                            .icon(Lucide::ListTodo)
                                            .on_click(move |_, window, cx| {
                                                let _ = todo.update(cx, |this, cx| {
                                                    this.add(NoteKind::Todo, window, cx)
                                                });
                                            }),
                                    )
                                }),
                        ),
                    )
                    .child(
                        div().w_full().min_w_0().child(
                            Input::new(&self.search)
                                .small()
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    )
                    .child(
                        TabBar::new("note-scope")
                            .segmented()
                            .small()
                            .w_full()
                            .selected_index(scope)
                            .child(Tab::new().flex_1().label(tr!("note.all_sessions")))
                            .child(
                                Tab::new()
                                    .flex_1()
                                    .disabled(session.is_none())
                                    .label(tr!("note.this_session")),
                            )
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                this.only_session = *ix == 1 && this.session_id().is_some();
                                cx.notify();
                            })),
                    )
                    .when(overdue > 0, |el| {
                        el.child(
                            h_flex().child(
                                Button::new("note-overdue")
                                    .xsmall()
                                    .label(tr!("note.overdue_chip", count = overdue))
                                    .map(|b| if chip_active { b.danger() } else { b.outline() })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.only_overdue = !this.only_overdue;
                                        cx.notify();
                                    })),
                            ),
                        )
                    }),
            )
            .child(div().relative().flex_1().min_h_0().map(|el| {
                if notes.is_empty() {
                    el.child(self.render_empty(cx)).into_any_element()
                } else {
                    el.child(
                        v_flex()
                            .id("notes-list")
                            .size_full()
                            .gap_2()
                            .p_2()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(notes.iter().map(|note| self.render_card(note, cx))),
                    )
                    .vertical_scrollbar(&self.scroll)
                    .into_any_element()
                }
            }))
    }
}
