//! Sağ panelin notlar sekmesi: arama, oturum ve gecikme süzgeçleri ile not
//! kartları. Notlar bellekteki listeden süzülüp sıralanır; düzenleme formu
//! [`note_form`] içindedir. Arşiv sekmesinin kendi araması vardır; listesi
//! veritabanından sayfa sayfa gelir ve yalnız açık sayfa bellekte durur.

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use jiff::civil::Date;

use crate::{
    db::{ARCHIVE_PAGE, ArchivePage},
    i18n::{Language, tr},
    library::{Library, ago, now},
    note_form,
    notes::{self, Note, NoteKind, TodoItem},
    notice::{self, Notification},
};

/// Kartta görünen en çok metin satırı ve madde.
const CARD_LINES: usize = 4;
const CARD_ITEMS: usize = 5;

#[derive(Clone, Copy, PartialEq)]
enum View {
    All,
    Session,
    Archive,
}

pub struct NotesPanel {
    library: Entity<Library>,
    search: Entity<InputState>,
    archive_search: Entity<InputState>,
    /// Açık olan oturum; yoksa "Bu oturum" süzgeci kullanılamaz.
    session: Option<(i64, SharedString)>,
    /// Tüm oturumlar, not kartındaki ad ve formdaki seçim için.
    sessions: Vec<(i64, SharedString)>,
    view: View,
    /// Arşivin açık sayfası; yüklenene kadar ve öteki sekmelerde yok.
    archive: Option<ArchivePage>,
    _archive_load: Option<Task<()>>,
    only_overdue: bool,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl NotesPanel {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("note.search")));
        let archive_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr!("note.archive_search")));
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&archive_search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.load_archive(1, cx);
                }
            }),
            cx.observe(&library, |this, library, cx| {
                // Son geciken madde de bitince süzgeç boş listede takılı kalmasın.
                if this.only_overdue && library.read(cx).overdue_count() == 0 {
                    this.only_overdue = false;
                }
                if this.view == View::Archive {
                    let page = this.archive.as_ref().map_or(1, |archive| archive.page);
                    this.load_archive(page, cx);
                }
                cx.notify();
            }),
            // Yer tutucu, arama kutusunda saklanır; dil değişince yenilenir.
            cx.observe_global_in::<Language>(window, |this, window, cx| {
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(tr!("note.search"), window, cx)
                });
                this.archive_search.update(cx, |search, cx| {
                    search.set_placeholder(tr!("note.archive_search"), window, cx)
                });
            }),
        ];
        Self {
            library,
            search,
            archive_search,
            session: None,
            sessions: Vec::new(),
            view: View::All,
            archive: None,
            _archive_load: None,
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
        if current.is_none() && self.view == View::Session {
            self.view = View::All;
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
        self.only_overdue = true;
        self.set_view(View::All, cx);
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.view != view {
            self.view = view;
            self.archive = None;
            self._archive_load = None;
            self.scroll.set_offset(Point::default());
            if view == View::Archive {
                self.load_archive(1, cx);
            }
        }
        cx.notify();
    }

    /// Arşivin sayfasını arama metnine göre ister; gelene kadar eski sayfa görünür.
    fn load_archive(&mut self, page: usize, cx: &mut Context<Self>) {
        let query = self.archive_search.read(cx).value().to_string();
        let rx = self.library.read(cx).archived_notes(query, page);
        // Yeni görev eskisinin yerini alır; eski yanıt yenisinin üstüne yazamaz.
        self._archive_load = Some(cx.spawn(async move |this, cx| {
            if let Ok(archive) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if this.archive.as_ref().map(|old| old.page) != Some(archive.page) {
                        this.scroll.set_offset(Point::default());
                    }
                    this.archive = Some(archive);
                    cx.notify();
                });
            }
        }));
    }

    /// Bellekteki ya da arşivin açık sayfasındaki not.
    fn find(&self, id: i64, cx: &App) -> Option<Note> {
        let archived = self.archive.iter().flat_map(|archive| &archive.notes);
        self.library
            .read(cx)
            .notes()
            .iter()
            .chain(archived)
            .find(|note| note.id == id)
            .cloned()
    }

    fn session_id(&self) -> Option<i64> {
        self.session.as_ref().map(|(id, _)| *id)
    }

    /// Süzgeçlerden geçen notlar, sıralı; arşivde açık sayfa.
    fn visible(&self, cx: &App) -> Vec<Note> {
        if self.view == View::Archive {
            let archive = self.archive.as_ref();
            return archive.map_or_else(Vec::new, |archive| archive.notes.clone());
        }
        let today = notes::today();
        let query = self.search.read(cx).value();
        let library = self.library.read(cx);
        let session = self.session_id();
        notes::sorted(library.notes(), today)
            .into_iter()
            .filter(|note| match session {
                Some(id) if self.view == View::Session => note.session == Some(id),
                _ => true,
            })
            .filter(|note| !self.only_overdue || note.overdue(today) > 0)
            .filter(|note| note.matches(&query))
            .cloned()
            .collect()
    }

    /// Yeni not; "Bu oturum" süzgecindeyken bu oturuma bağlanır.
    fn add(&mut self, kind: NoteKind, window: &mut Window, cx: &mut Context<Self>) {
        // Yeni not arşivde görünmez.
        if self.view == View::Archive {
            self.set_view(View::All, cx);
        }
        let note = Note {
            kind,
            session: if self.view == View::Session {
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

    /// Notu okumak ve düzenlemek için büyük pencerede açar.
    fn open(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.find(id, cx);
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
        let note = self.find(id, cx);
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
        let Some(note) = self.find(id, cx) else {
            return;
        };
        self.library
            .update(cx, |library, cx| library.delete_note(id, cx));
        self.notify_undo(tr!("note.deleted"), note, window, cx);
    }

    /// Kartın yukarı ve aşağı düğmeleri. Komşu, görünen listedeki nottur; geciken
    /// notlar hep üstte durduğundan iki öbek arasında taşınmaz.
    fn render_moves(&self, notes: &[Note], ix: usize, cx: &mut Context<Self>) -> [Button; 2] {
        let today = notes::today();
        let id = notes[ix].id;
        let late = |note: &Note| note.overdue(today) > 0;
        [true, false].map(|up| {
            let near = if up { ix.checked_sub(1) } else { Some(ix + 1) };
            let target = near
                .and_then(|near| notes.get(near))
                .filter(|near| late(near) == late(&notes[ix]))
                .map(|near| near.id);
            let (name, icon, hint) = if up {
                ("up", IconName::ArrowUp, tr!("note.move_up"))
            } else {
                ("down", IconName::ArrowDown, tr!("note.move_down"))
            };
            Button::new(SharedString::from(format!("note-{name}-{id}")))
                .icon(icon)
                .ghost()
                .xsmall()
                .tooltip(hint)
                .disabled(target.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(target) = target {
                        this.library
                            .update(cx, |library, cx| library.move_note(id, target, up, cx));
                    }
                }))
        })
    }

    /// Arşive kaldırır; arşivdeyse çıkarır.
    fn toggle_archived(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.find(id, cx) else {
            return;
        };
        let (archived, text) = match note.archived {
            Some(_) => (None, tr!("note.unarchived")),
            None => (Some(now()), tr!("note.archived")),
        };
        let changed = Note {
            archived,
            ..note.clone()
        };
        self.library
            .update(cx, |library, cx| library.save_note(changed, cx));
        self.notify_undo(text, note, window, cx);
    }

    /// "Geri al" düğmesi notu önceki hâliyle yeniden kaydeder.
    fn notify_undo(
        &self,
        text: SharedString,
        previous: Note,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::rc::Rc::new(previous);
        let library = self.library.clone();
        notice::push(
            window,
            Notification::info(text).toast(|toast| {
                toast
                    .action(move |_, _, cx| {
                        let (library, previous) = (library.clone(), previous.clone());
                        Button::new("undo")
                            .label(tr!("command.undo"))
                            .small()
                            .outline()
                            .on_click(cx.listener(move |toast, _, window, cx| {
                                library.update(cx, |library, cx| {
                                    library.save_note((*previous).clone(), cx)
                                });
                                toast.dismiss(window, cx);
                            }))
                    })
                    .autohide(true)
            }),
            cx,
        );
    }

    fn render_empty(&self, cx: &App) -> impl IntoElement {
        let text = match self.view {
            View::Archive if self.archive.is_none() => SharedString::default(),
            View::Archive if self.archive_search.read(cx).value().trim().is_empty() => {
                tr!("note.archive_empty")
            }
            View::Archive => tr!("note.archive_no_match"),
            _ if self.library.read(cx).notes().is_empty() => tr!("note.none"),
            _ => tr!("note.no_match"),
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

    /// Arşiv tek sayfaya sığmıyorsa altındaki sayfa çubuğu.
    fn render_pages(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let archive = self.archive.as_ref()?;
        if archive.pages() < 2 {
            return None;
        }
        let first = (archive.page - 1) * ARCHIVE_PAGE + 1;
        let last = first + archive.notes.len().saturating_sub(1);
        let page = archive.page;
        let turn = |id: &'static str, icon: IconName, target: usize| {
            Button::new(id)
                .icon(icon)
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, _, cx| this.load_archive(target, cx)))
        };
        Some(
            h_flex()
                .flex_none()
                .justify_between()
                .items_center()
                .pl_3()
                .border_t_1()
                .border_color(cx.theme().sidebar_border)
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr!(
                            "note.archive_range",
                            first = first,
                            last = last,
                            count = archive.matching
                        )),
                )
                .child(
                    h_flex()
                        .p_2()
                        .gap_1()
                        .child(
                            turn("prev", IconName::ChevronLeft, page - 1)
                                .tooltip(tr!("note.previous_page"))
                                .disabled(page <= 1),
                        )
                        .child(
                            turn("next", IconName::ChevronRight, page + 1)
                                .tooltip(tr!("note.next_page"))
                                .disabled(page >= archive.pages()),
                        ),
                ),
        )
    }

    fn render_card(&self, notes: &[Note], ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let note = &notes[ix];
        let today = notes::today();
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        let id = note.id;
        // Arşivdeki maddeler gecikmiş sayılmaz.
        let archived = note.archived.is_some();
        let overdue = !archived && note.overdue(today) > 0;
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
                    .on_click(cx.listener(move |this, _, window, cx| this.open(id, window, cx))),
            )
            // Arşivin sırası arşivlenme zamanıdır.
            .when(!archived, |el| {
                el.children(self.render_moves(notes, ix, cx))
            })
            .child(
                Button::new(SharedString::from(format!("note-archive-{id}")))
                    .icon(if archived {
                        Lucide::ArchiveRestore
                    } else {
                        Lucide::Archive
                    })
                    .ghost()
                    .xsmall()
                    .tooltip(if archived {
                        tr!("note.unarchive")
                    } else {
                        tr!("note.archive")
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.toggle_archived(id, window, cx)
                        }),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("note-delete-{id}")))
                    .icon(Lucide::Trash)
                    .ghost()
                    .xsmall()
                    .tooltip(tr!("note.delete"))
                    .on_click(cx.listener(move |this, _, window, cx| this.delete(id, window, cx))),
            );

        // Uzun not kartı uzatmaz; tamamı not penceresindedir.
        let (body, hidden) = match note.kind {
            NoteKind::Text => {
                let (lines, hidden) = note.preview_lines(CARD_LINES);
                // Az satırlı notta uzun satırlar kalan yere sarılır.
                let clamp = CARD_LINES / lines.len().max(1);
                let body = v_flex().text_sm().children(lines.into_iter().map(|line| {
                    div()
                        .whitespace_normal()
                        .line_clamp(clamp)
                        .text_ellipsis()
                        .child(line.to_string())
                }));
                let more = (hidden > 0).then(|| tr!("note.more_lines", count = hidden));
                (body, more)
            }
            NoteKind::Todo => {
                let shown = note.preview_items(CARD_ITEMS, today);
                let hidden = note.items.len() - shown.len();
                let body = v_flex()
                    .gap_1()
                    .when(!note.items.is_empty(), |el| {
                        el.child(div().text_xs().text_color(muted).child(note.progress()))
                    })
                    .children(shown.into_iter().map(|ix| {
                        let toggle =
                            Checkbox::new(SharedString::from(format!("note-item-{id}-{ix}")))
                                .checked(note.items[ix].done)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    // Tıklama karta geçip notu açmasın.
                                    cx.stop_propagation();
                                    this.toggle_item(id, ix, cx)
                                }));
                        let today = (!archived).then_some(today);
                        item_row(&note.items[ix], toggle, today, cx)
                    }));
                let more = (hidden > 0).then(|| tr!("note.more_items", count = hidden));
                (body, more)
            }
        };
        let body = body
            .id(SharedString::from(format!("note-body-{id}")))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.open(id, window, cx)))
            .children(hidden.map(|text| {
                div()
                    .pt_1()
                    .text_xs()
                    .text_color(cx.theme().link)
                    .child(text)
            }));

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
        let view = self.view;
        let search = if view == View::Archive {
            &self.archive_search
        } else {
            &self.search
        };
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
                            Input::new(search)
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
                            .selected_index(view as usize)
                            .child(Tab::new().flex_1().label(tr!("note.all_sessions")))
                            .child(
                                Tab::new()
                                    .flex_1()
                                    .disabled(session.is_none())
                                    .label(tr!("note.this_session")),
                            )
                            .child(Tab::new().flex_1().label(tr!("note.archive_tab")))
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                let view = match *ix {
                                    1 if this.session_id().is_some() => View::Session,
                                    2 => View::Archive,
                                    _ => View::All,
                                };
                                this.set_view(view, cx);
                            })),
                    )
                    .when(overdue > 0 && view != View::Archive, |el| {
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
                            .children((0..notes.len()).map(|ix| self.render_card(&notes, ix, cx))),
                    )
                    .vertical_scrollbar(&self.scroll)
                    .into_any_element()
                }
            }))
            .children(self.render_pages(cx))
    }
}

/// Karttaki yapılacaklar listesinin bir satırı. `today` yoksa madde gecikmiş gösterilmez.
fn item_row(item: &TodoItem, toggle: Checkbox, today: Option<Date>, cx: &App) -> Div {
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
                .line_clamp(2)
                .text_ellipsis()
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
