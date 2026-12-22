//! Sağ panel: kayıtlı komutlar ve geçmiş üzerinde veritabanı aramaları,
//! süzgeçler ve satır düğmeleri. Kayıtlı komut oluşturucuda (builder) açılır,
//! geçmiş komutu yalnız konsola yapıştırılır ya da çalıştırılır.
//! Liste bellekte tutulmaz; her arama veritabanına sorgu olarak gider.

use std::{cell::Cell, ops::Range, rc::Rc};

use cmd_builder_core::Source;

use async_channel::Receiver;
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariant, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
        scroll::ScrollableElement as _,
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    builder::{self, SendCommand},
    cards::{CardDetail, CardRun},
    db::{self, DeletedHistory, Hit, SavedCommand, Scope, Search, SearchResult},
    form, fuzzy,
    i18n::{Language, tr},
    library::{Library, ago, now},
    notice::{self, Notification},
    shell, template,
    vault::Vault,
    vault_view::SecretsPanel,
};

actions!(panel, [SelectNext, SelectPrevious, Dismiss]);

const CONTEXT: &str = "CommandSearch";
const ROW_HEIGHT: Pixels = px(54.);
/// Geçmiş kapsamının kaydedildiği ayar anahtarı: "all" ya da "session".
const HISTORY_SCOPE_KEY: &str = "history_scope";
/// Geçmiş sırasının kaydedildiği ayar anahtarı: "used" ya da "recent".
const HISTORY_SORT_KEY: &str = "history_sort";

pub fn init(cx: &mut App) {
    // Arama kutusu odaktayken liste klavyeyle gezilir.
    let context = Some("CommandSearch > Input");
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("escape", Dismiss, context),
    ]);
}

pub enum PanelEvent {
    /// Komutu etkin konsola gönder; `run` ise çalıştır.
    Send {
        command: String,
        run: bool,
    },
    FocusTerminal,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Saved,
    /// İçeriğini [`SecretsPanel`] çizer; komut listesi boştur.
    Secrets,
    History,
}

#[derive(Clone, Copy, PartialEq)]
enum HistoryFilter {
    All,
    Today,
    Week,
    Frequent,
}

/// Geçmiş kapsamı: tüm oturumlar ya da yalnız açık oturum.
#[derive(Clone, Copy, PartialEq)]
enum Reach {
    All,
    Session,
}

#[derive(Clone, Debug, PartialEq)]
enum Key {
    Saved(i64),
    History(String),
}

/// Silinen kaydı geri koymak için.
enum Undo {
    Card(Receiver<CardDetail>),
    History(Receiver<DeletedHistory>),
}

pub struct CommandPanel {
    library: Entity<Library>,
    search: Entity<InputState>,
    secrets: Entity<SecretsPanel>,
    mode: Mode,
    saved_filter: db::SavedFilter,
    history_filter: HistoryFilter,
    reach: Reach,
    /// Geçmişte en son kullanılan önce; değilse en çok kullanılan önce.
    recent: bool,
    /// Açık oturum kimliği ve adı.
    session: Option<(i64, SharedString)>,
    /// İlk yanıt gelene dek `None`; o zamana kadar boş durum gösterilmez.
    saved: Option<SearchResult>,
    history: Option<SearchResult>,
    /// [kayıtlı, geçmiş] aramaları. Yeni arama eskisini düşürür.
    searches: [Option<Task<()>>; 2],
    selected: usize,
    scroll: UniformListScrollHandle,
    list_bounds: Rc<Cell<Bounds<Pixels>>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for CommandPanel {}

impl CommandPanel {
    pub fn new(
        library: Entity<Library>,
        vault: Entity<Vault>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let reach = if library.read(cx).setting(HISTORY_SCOPE_KEY) == Some("session") {
            Reach::Session
        } else {
            Reach::All
        };
        let recent = library.read(cx).setting(HISTORY_SORT_KEY) == Some("recent");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("command.search")));
        let secrets = cx.new(|cx| SecretsPanel::new(vault.clone(), search.clone(), window, cx));
        let subscriptions = vec![
            // Kasa açılıp kilitlenince üstteki düğmeler değişir.
            cx.observe(&vault, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        this.refresh(cx);
                        this.select(0, cx);
                    }
                    InputEvent::PressEnter { secondary, .. } => {
                        let Some(key) = this.key_at(this.selected) else {
                            return;
                        };
                        match key {
                            // Enter: hazır kalıplar; Ctrl+Enter: son komut varsa onu çalıştır.
                            Key::Saved(id) if *secondary && this.last_run_of(id).is_some() => {
                                this.run_last(id, cx)
                            }
                            Key::Saved(id) => this.open_builder(id, window, cx),
                            Key::History(_) => this.send(&key, *secondary, cx),
                        }
                    }
                    _ => {}
                },
            ),
            cx.observe(&library, |this, _, cx| this.refresh(cx)),
            // Yer tutucu, arama kutusunda saklanır; dil değişince yenilenir.
            cx.observe_global_in::<Language>(window, |this, window, cx| {
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(tr!("command.search"), window, cx)
                });
            }),
        ];
        let mut this = Self {
            library,
            search,
            secrets,
            mode: Mode::Saved,
            saved_filter: db::SavedFilter::All,
            history_filter: HistoryFilter::All,
            reach,
            recent,
            session: None,
            saved: None,
            history: None,
            searches: [None, None],
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            list_bounds: Rc::default(),
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    pub fn secrets(&self) -> &Entity<SecretsPanel> {
        &self.secrets
    }

    /// Açık oturumu bildirir. Aynı kimlik ve ad ise hiçbir şey yapılmaz.
    pub fn set_session(&mut self, session: Option<(i64, SharedString)>, cx: &mut Context<Self>) {
        if self.session == session {
            return;
        }
        let id_changed = self.session.as_ref().map(|s| s.0) != session.as_ref().map(|s| s.0);
        self.session = session;
        if id_changed && self.reach == Reach::Session {
            self.refresh(cx);
        }
        cx.notify();
    }

    /// Geçmişte etkin oturum: kapsam "Bu oturum" ve bir oturum açıksa.
    fn session_id(&self) -> Option<i64> {
        match (self.reach, &self.session) {
            (Reach::Session, Some((id, _))) => Some(*id),
            _ => None,
        }
    }

    fn set_reach(&mut self, reach: Reach, cx: &mut Context<Self>) {
        if self.reach == reach {
            return;
        }
        self.reach = reach;
        let value = match reach {
            Reach::All => "all",
            Reach::Session => "session",
        };
        self.library.update(cx, |library, _| {
            library.set_setting(HISTORY_SCOPE_KEY, value)
        });
        self.refresh(cx);
        self.select(0, cx);
    }

    fn set_recent(&mut self, recent: bool, cx: &mut Context<Self>) {
        if self.recent == recent {
            return;
        }
        self.recent = recent;
        let value = if recent { "recent" } else { "used" };
        self.library.update(cx, |library, _| {
            library.set_setting(HISTORY_SORT_KEY, value)
        });
        self.refresh(cx);
        self.select(0, cx);
    }

    // ---- Liste ----

    /// Arama ve süzgeçleri veritabanına iki kapsam için de gönderir.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        let now = now();
        let midnight = chrono::Local::now()
            .with_time(chrono::NaiveTime::MIN)
            .earliest()
            .map_or(now, |time| time.timestamp_millis());
        let (since, min_uses) = match self.history_filter {
            HistoryFilter::All => (0, 0),
            HistoryFilter::Today => (midnight, 0),
            HistoryFilter::Week => (now - 7 * 86_400_000, 0),
            HistoryFilter::Frequent => (0, 3),
        };
        let session = self.session_id();

        let library = self.library.read(cx);
        // Süzgeçteki etiketi taşıyan son komut silinmiş ya da değişmiş olabilir.
        if let db::SavedFilter::Category(name) = &self.saved_filter
            && !library
                .categories()
                .iter()
                .any(|(category, count)| category == name && *count > 0)
        {
            self.saved_filter = db::SavedFilter::All;
        }
        let saved_rx = library.search(Search {
            query: query.clone(),
            scope: Scope::Saved(self.saved_filter.clone()),
        });
        let history_rx = library.search(Search {
            query,
            scope: Scope::History {
                session,
                since,
                min_uses,
                recent: self.recent,
            },
        });

        // Yeni görev eskisinin yerini alır; eski yanıt yenisinin üstüne yazamaz.
        self.searches[0] = Some(cx.spawn(async move |this, cx| {
            if let Ok(result) = saved_rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.saved = Some(result);
                    this.settle(cx);
                });
            }
        }));
        self.searches[1] = Some(cx.spawn(async move |this, cx| {
            if let Ok(result) = history_rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.history = Some(result);
                    this.settle(cx);
                });
            }
        }));
    }

    /// Yeni sonuç geldiğinde seçimi ve kartı listeye uydurur.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let count = self.hits().len();
        self.selected = self.selected.min(count.saturating_sub(1));
        cx.notify();
    }

    fn result(&self) -> Option<&SearchResult> {
        match self.mode {
            Mode::Saved => self.saved.as_ref(),
            Mode::Secrets => None,
            Mode::History => self.history.as_ref(),
        }
    }

    fn hits(&self) -> &[Hit] {
        match self.result() {
            Some(result) => &result.hits,
            None => &[],
        }
    }

    fn key_of(&self, hit: &Hit) -> Key {
        match self.mode {
            Mode::Saved => Key::Saved(hit.id.unwrap_or_default()),
            Mode::Secrets | Mode::History => Key::History(hit.command.clone()),
        }
    }

    fn key_at(&self, ix: usize) -> Option<Key> {
        self.hits().get(ix).map(|hit| self.key_of(hit))
    }

    fn item(&self, key: &Key) -> Option<Hit> {
        self.hits()
            .iter()
            .find(|hit| self.key_of(hit) == *key)
            .cloned()
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.hits().len();
        if count == 0 {
            return;
        }
        let ix = if forward {
            (self.selected + 1) % count
        } else {
            (self.selected + count - 1) % count
        };
        self.select(ix, cx);
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search.read(cx).value().is_empty() {
            self.search
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.refresh(cx);
        } else {
            cx.emit(PanelEvent::FocusTerminal);
        }
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.select(0, cx);
    }

    // ---- Eylemler ----

    fn send(&mut self, key: &Key, run: bool, cx: &mut Context<Self>) {
        let Some(hit) = self.item(key) else {
            return;
        };
        if let Key::Saved(id) = key {
            self.library
                .update(cx, |library, cx| library.mark_used(*id, cx));
        }
        // Alanı olan komut çalıştırılmaz; kullanıcı doldurup Enter'a basar.
        let run = run && !template::has_fields(&hit.command);
        cx.emit(PanelEvent::Send {
            command: hit.command,
            run,
        });
    }

    /// Çalıştırmadan konsola yapıştırır; panoya dokunmaz.
    fn copy(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(hit) = self.item(key) {
            notice::push(window, Notification::success(tr!("command.copied")), cx);
            if let Key::Saved(id) = key {
                self.record_card_run(*id, hit.command.clone(), true, cx);
            }
            cx.emit(PanelEvent::Send {
                command: hit.command,
                run: false,
            });
        }
    }

    /// Yeni komut formu; `command` doluysa komut alanı onunla açılır.
    pub fn add(&mut self, command: String, window: &mut Window, cx: &mut Context<Self>) {
        let category = match &self.saved_filter {
            db::SavedFilter::Category(name) if self.mode == Mode::Saved => name.clone(),
            _ => String::new(),
        };
        let draft = form::Target::NewCard { command, category };
        form::open(self.library.clone(), draft, window, cx);
    }

    fn edit(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(hit) = self.item(&Key::Saved(id)) {
            form::open(
                self.library.clone(),
                form::Target::Card(to_saved(&hit)),
                window,
                cx,
            );
        }
    }

    /// Hemen siler, bildirimden geri alınabilir.
    fn delete(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        if self.item(key).is_none() {
            return;
        }
        let (undo, text) = match key {
            Key::Saved(id) => {
                let rx = self
                    .library
                    .update(cx, |library, cx| library.delete_card(*id, cx));
                (Undo::Card(rx), tr!("command.deleted"))
            }
            Key::History(command) => {
                let rx = self
                    .library
                    .update(cx, |library, cx| library.delete_history(command, cx));
                (Undo::History(rx), tr!("command.deleted_history"))
            }
        };
        let undo = Rc::new(undo);
        let library = self.library.clone();
        notice::push(
            window,
            Notification::info(text).toast(|toast| {
                toast
                    .action(move |_, _, cx| {
                        let (library, undo) = (library.clone(), undo.clone());
                        Button::new("undo")
                            .label(tr!("command.undo"))
                            .small()
                            .outline()
                            .on_click(cx.listener(move |note, _, window, cx| {
                                match &*undo {
                                    Undo::Card(rx) => {
                                        let (rx, library) = (rx.clone(), library.clone());
                                        cx.spawn(async move |_, cx| {
                                            if let Ok(detail) = rx.recv().await {
                                                library.update(cx, |library, cx| {
                                                    library.restore_card(detail, cx)
                                                });
                                            }
                                        })
                                        .detach();
                                    }
                                    Undo::History(rx) => {
                                        let (rx, library) = (rx.clone(), library.clone());
                                        cx.spawn(async move |_, cx| {
                                            if let Ok(deleted) = rx.recv().await {
                                                library.update(cx, |library, cx| {
                                                    library.restore_history(deleted, cx)
                                                });
                                            }
                                        })
                                        .detach();
                                    }
                                }
                                note.dismiss(window, cx);
                            }))
                    })
                    .autohide(true)
            }),
            cx,
        );
    }

    fn import_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match shell::read_shell_history() {
            Ok(lines) => {
                let rx = self
                    .library
                    .update(cx, |library, cx| library.import(lines, cx));
                cx.spawn_in(window, async move |_, cx| {
                    if let Ok(count) = rx.recv().await {
                        let _ = cx.update(|window, cx| {
                            notice::push(
                                window,
                                Notification::success(tr!("command.imported", count = count)),
                                cx,
                            );
                        });
                    }
                })
                .detach();
            }
            Err(err) => {
                notice::push(
                    window,
                    Notification::error(tr!("command.import_failed", error = format!("{err:#}"))),
                    cx,
                );
            }
        }
    }

    /// Temizleme, bakılan kapsamı temizler.
    fn confirm_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session_id();
        let library = self.library.clone();
        let (title, description) = match session {
            Some(_) => (
                tr!("command.clear_session_title"),
                tr!("command.clear_session_text"),
            ),
            None => (
                tr!("command.clear_all_title"),
                tr!("command.clear_all_text"),
            ),
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let library = library.clone();
            dialog
                .title(title.clone())
                .description(description.clone())
                .confirm()
                .ok_text(tr!("command.clear"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(tr!("common.cancel"))
                .on_ok(move |_, _, cx| {
                    library.update(cx, |library, cx| library.clear_history(session, cx));
                    true
                })
        });
    }

    // ---- Kart ----

    /// Builder'ı hazır kalıplar sekmesiyle açar; komutlar bu panelin konsoluna gider.
    fn open_builder(&self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.weak_entity();
        let send: SendCommand = Rc::new(
            move |command: String, run: bool, _: &mut Window, cx: &mut App| {
                // Yer tutuculu komut hiçbir zaman çalıştırılmaz.
                let run = run && !template::has_fields(&command);
                let _ = panel.update(cx, |_, cx| cx.emit(PanelEvent::Send { command, run }));
            },
        );
        builder::open(self.library.clone(), id, send, window, cx);
    }

    /// Kayıtlı komutun son çalıştırılan komutu.
    fn last_run_of(&self, id: i64) -> Option<String> {
        self.item(&Key::Saved(id)).and_then(|hit| hit.last_run)
    }

    /// Son komutu konsola yollar; yer tutuculu komut yalnız yapıştırılır.
    fn run_last(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(command) = self.last_run_of(id) else {
            return;
        };
        self.record_card_run(id, command.clone(), false, cx);
        self.library
            .update(cx, |library, cx| library.mark_used(id, cx));
        let run = !template::has_fields(&command);
        cx.emit(PanelEvent::Send { command, run });
    }

    /// Kartın son komutlarına yazar. Komutun kaynağı kartta aranır; bulunamazsa düz sayılır.
    fn record_card_run(&self, id: i64, command: String, copied: bool, cx: &mut Context<Self>) {
        let rx = self.library.read(cx).load_card(id);
        let library = self.library.clone();
        cx.spawn(async move |_, cx| {
            let source = match rx.recv().await {
                Ok(Some(detail)) => source_of(&detail, &command),
                _ => Source::Plain,
            };
            let run = CardRun {
                command,
                source,
                last_used: now(),
                copied,
            };
            library.update(cx, |library, cx| library.record_run(id, run, cx));
        })
        .detach();
    }

    /// Kayıtlı satırda builder'ın hazır kalıpları açılır; geçmiş satırı yalnız seçilir.
    fn on_row_click(&mut self, ix: usize, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = ix;
        cx.notify();
        if let Key::Saved(id) = key {
            self.open_builder(id, window, cx);
        }
    }

    /// Sağ tık menüsü ve satır düğmelerinin ortak eylemleri.
    fn act(&mut self, key: &Key, action: RowAction, window: &mut Window, cx: &mut Context<Self>) {
        match (action, key) {
            (RowAction::ChooseRun, Key::Saved(id)) => self.open_builder(*id, window, cx),
            (RowAction::RunLast, Key::Saved(id)) => self.run_last(*id, cx),
            (RowAction::Paste, _) => self.send(key, false, cx),
            (RowAction::Run, _) => self.send(key, true, cx),
            (RowAction::Favorite, Key::Saved(id)) => {
                let id = *id;
                self.library
                    .update(cx, |library, cx| library.toggle_favorite(id, cx));
            }
            (RowAction::Keep, Key::History(command)) => self.add(command.clone(), window, cx),
            (RowAction::Edit, Key::Saved(id)) => self.edit(*id, window, cx),
            (RowAction::Delete, _) => self.delete(key, window, cx),
            _ => {}
        }
    }

    // ---- Çizim ----

    /// Geçmiş satırlarındaki yapıştır/çalıştır düğmeleri.
    fn send_button(&self, id: &'static str, key: &Key, run: bool, cx: &Context<Self>) -> Button {
        let key = key.clone();
        Button::new(id)
            .icon(if run {
                Icon::new(Lucide::Play).text_color(cx.theme().success)
            } else {
                Icon::new(Lucide::ClipboardPaste)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.send(&key, run, cx);
            }))
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hit = self.hits().get(ix)?.clone();
        let key = self.key_of(&hit);
        let theme = cx.theme();
        let accent = HighlightStyle {
            color: Some(theme.primary),
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        let field = field_style(cx);
        // Arama eşleşmesi ve doldurulacak alanlar aynı metinde birlikte vurgulanır.
        let marked = |text: &str, field_ix: usize, fields: bool| {
            let end = text.find('\n').unwrap_or(text.len());
            let shown = &text[..end];
            let positions: &[u32] = hit
                .positions
                .get(field_ix)
                .map_or(&[][..], |p| p.as_slice());
            let matched: Vec<(Range<usize>, HighlightStyle)> = fuzzy::byte_ranges(shown, positions)
                .into_iter()
                .filter(|range| range.end <= end)
                .map(|range| (range, accent))
                .collect();
            let fields: Vec<(Range<usize>, HighlightStyle)> = if fields {
                template::fields(shown)
                    .into_iter()
                    .map(|range| (range, field))
                    .collect()
            } else {
                Vec::new()
            };
            StyledText::new(shown.to_string()).with_highlights(combine_highlights(matched, fields))
        };
        let mono = theme.mono_font_family.clone();
        let (primary, secondary) = match self.mode {
            Mode::Saved => (
                h_flex()
                    .gap_1()
                    .text_sm()
                    .when(hit.favorite, |el| {
                        el.child(
                            Icon::new(IconName::StarFill)
                                .size_3()
                                .flex_none()
                                .text_color(theme.warning),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(marked(&hit.title, 0, false)),
                    ),
                div()
                    .font_family(mono)
                    .truncate()
                    .child(marked(&hit.command, 1, true)),
            ),
            Mode::Secrets | Mode::History => (
                h_flex().text_sm().font_family(mono).child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(marked(&hit.command, 0, true)),
                ),
                div().truncate().child(usage(&hit)),
            ),
        };
        let selected = ix == self.selected;
        let row_actions = self.row_actions(&hit, &key, cx);
        let click_key = key.clone();
        let panel = cx.entity();

        Some(
            h_flex()
                .id(("command", ix))
                .test_support()
                .w_full()
                .h(ROW_HEIGHT)
                .px_3()
                .gap_2()
                .border_l_2()
                .border_color(transparent_black())
                .when(selected, |el| {
                    el.bg(theme.list_active).border_color(theme.primary)
                })
                .hover(|el| el.bg(theme.list_hover))
                .cursor_pointer()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(primary)
                        .child(secondary.text_xs().text_color(cx.theme().muted_foreground)),
                )
                .child(row_actions)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.on_row_click(ix, click_key.clone(), window, cx)
                }))
                .context_menu(move |menu, _, _| row_menu(menu, &panel, &key, &hit))
                .into_any_element(),
        )
    }

    /// Satırın sağındaki düğmeler. Kayıtlı: kopyala, en sağda son komutu çalıştır.
    /// Geçmiş: kaydedilmemişse kaydet; yapıştır ve çalıştır.
    fn row_actions(&self, hit: &Hit, key: &Key, cx: &Context<Self>) -> AnyElement {
        let fields = template::has_fields(&hit.command);
        let row = h_flex().flex_none().gap_0p5();
        match key {
            Key::Saved(id) => {
                let (id, key) = (*id, key.clone());
                let last = hit.last_run.is_some();
                row.child(
                    Button::new("copy")
                        .icon(IconName::Copy)
                        .ghost()
                        .small()
                        .tooltip(tr!("command.copy"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.copy(&key, window, cx);
                        })),
                )
                .child(
                    Button::new("run-last")
                        .icon(if last {
                            Icon::new(Lucide::Play).text_color(cx.theme().success)
                        } else {
                            Icon::new(Lucide::Play)
                        })
                        .ghost()
                        .small()
                        .disabled(!last)
                        .tooltip(if last {
                            tr!("command.run_last")
                        } else {
                            tr!("command.run_last_none")
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.run_last(id, cx);
                        })),
                )
                .into_any_element()
            }
            Key::History(command) => {
                let (command, key) = (command.clone(), key.clone());
                row.when(hit.id.is_none(), |el| {
                    el.child(
                        Button::new("keep")
                            .icon(Lucide::BookmarkPlus)
                            .ghost()
                            .small()
                            .tooltip(tr!("command.keep"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.add(command.clone(), window, cx);
                            })),
                    )
                })
                .child(
                    self.send_button("paste", &key, false, cx)
                        .ghost()
                        .small()
                        .tooltip(if fields {
                            tr!("command.paste_fields")
                        } else {
                            tr!("command.paste_hint")
                        }),
                )
                .when(!fields, |el| {
                    el.child(
                        self.send_button("run", &key, true, cx)
                            .ghost()
                            .small()
                            .tooltip(tr!("command.run_hint")),
                    )
                })
                .into_any_element()
            }
        }
    }

    fn chip(
        &self,
        label: impl Into<SharedString>,
        active: bool,
        apply: impl Fn(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        let label = label.into();
        Button::new(SharedString::from(format!("chip-{label}")))
            .label(label)
            .xsmall()
            .map(|b| if active { b.primary() } else { b.outline() })
            .on_click(cx.listener(move |this, _, _, cx| {
                apply(this);
                this.refresh(cx);
                this.select(0, cx);
            }))
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chips: Vec<Button> = match self.mode {
            Mode::Saved => {
                let mut filters = vec![
                    (tr!("command.all").to_string(), db::SavedFilter::All),
                    (
                        tr!("command.favorites").to_string(),
                        db::SavedFilter::Favorites,
                    ),
                ];
                filters.extend(self.library.read(cx).categories().into_iter().map(
                    |(name, count)| (format!("{name} {count}"), db::SavedFilter::Category(name)),
                ));
                filters
                    .into_iter()
                    .map(|(label, filter)| {
                        let active = self.saved_filter == filter;
                        self.chip(
                            label,
                            active,
                            move |this| this.saved_filter = filter.clone(),
                            cx,
                        )
                    })
                    .collect()
            }
            Mode::Secrets => Vec::new(),
            Mode::History => [
                (tr!("command.all"), HistoryFilter::All),
                (tr!("command.today"), HistoryFilter::Today),
                (tr!("command.week"), HistoryFilter::Week),
                (tr!("command.frequent"), HistoryFilter::Frequent),
            ]
            .into_iter()
            .map(|(label, filter)| {
                let active = self.history_filter == filter;
                self.chip(label, active, move |this| this.history_filter = filter, cx)
            })
            .collect(),
        };
        h_flex()
            .id("filters")
            .flex_wrap()
            .gap_1()
            .max_h(px(78.))
            .overflow_y_scroll()
            .children(chips)
    }

    /// Geçmişin sırası: en çok ya da en son kullanılan önce.
    fn render_sort(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let name = |recent| {
            if recent {
                tr!("command.sort_recent")
            } else {
                tr!("command.sort_used")
            }
        };
        let (this, current) = (cx.entity().downgrade(), self.recent);
        Button::new("history-sort")
            .ghost()
            .xsmall()
            .icon(IconName::SortDescending)
            .label(name(current))
            .tooltip(tr!("command.sort_hint"))
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                [false, true].into_iter().fold(menu, |menu, recent| {
                    let this = this.clone();
                    menu.item(
                        PopupMenuItem::new(name(recent))
                            .checked(recent == current)
                            .on_click(move |_, _, cx| {
                                let _ = this.update(cx, |this, cx| this.set_recent(recent, cx));
                            }),
                    )
                })
            })
    }

    /// Geçmişte "Tüm oturumlar" | "Bu oturum" seçici.
    fn render_scope(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_session = self.session.is_some();
        let index = usize::from(self.session_id().is_some());
        v_flex()
            .gap_1()
            .child(
                TabBar::new("reach")
                    .segmented()
                    .small()
                    .w_full()
                    .selected_index(index)
                    .child(Tab::new().flex_1().label(tr!("command.all_sessions")))
                    .child(
                        Tab::new()
                            .flex_1()
                            .disabled(!has_session)
                            .label(tr!("command.this_session")),
                    )
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        let reach = if *ix == 0 { Reach::All } else { Reach::Session };
                        this.set_reach(reach, cx);
                    })),
            )
            .when_some(self.session.as_ref(), |el, (_, name)| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .child(tr!("command.session_name", name = name)),
                )
            })
    }

    /// Listenin altındaki ince durum satırı.
    fn status_text(&self, searching: bool) -> Option<SharedString> {
        let result = self.result()?;
        let shown = result.hits.len();
        if shown == 0 {
            return None;
        }
        Some(match (searching, shown < result.matching) {
            (false, true) if self.mode == Mode::History && self.recent => tr!(
                "command.status_recent",
                shown = shown,
                total = result.matching
            ),
            (false, true) => tr!("command.status_top", shown = shown, total = result.matching),
            (false, false) => tr!("command.status_all", count = result.matching),
            (true, true) => tr!(
                "command.status_first",
                shown = shown,
                total = result.matching
            ),
            (true, false) => tr!("command.status_results", count = result.matching),
        })
    }

    fn render_empty(&self, result: &SearchResult, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value();
        let message = if result.total == 0 {
            match (self.mode, self.session_id()) {
                (Mode::Saved, _) => tr!("command.none_saved"),
                (Mode::History, Some(_)) => tr!("command.none_in_session"),
                _ => tr!("command.history_empty"),
            }
        } else {
            tr!("command.no_match")
        };
        let import = self.mode == Mode::History && result.total == 0 && self.session_id().is_none();
        v_flex()
            .size_full()
            .p_6()
            .gap_3()
            .items_center()
            .text_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(message)
            .when(self.mode == Mode::Saved, |el| {
                el.child(
                    Button::new("empty-add")
                        .outline()
                        .small()
                        .icon(IconName::Plus)
                        .label(tr!("command.add"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.add(query.to_string(), window, cx)
                        })),
                )
            })
            .when(import, |el| {
                el.child(
                    Button::new("empty-import")
                        .outline()
                        .small()
                        .icon(Lucide::Import)
                        .label(tr!("command.import"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.import_history(window, cx)),
                        ),
                )
            })
    }
}

/// Satır eylemleri: sağ tık menüsü ve düğmeler aynı eylemleri kullanır.
#[derive(Clone, Copy)]
enum RowAction {
    ChooseRun,
    RunLast,
    Paste,
    Run,
    Favorite,
    Keep,
    Edit,
    Delete,
}

/// Menü öğesi; tıklanınca panelde `act` çalışır.
fn menu_item(
    panel: &Entity<CommandPanel>,
    key: &Key,
    action: RowAction,
    label: SharedString,
) -> PopupMenuItem {
    let (panel, key) = (panel.clone(), key.clone());
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        panel.update(cx, |this, cx| this.act(&key, action, window, cx));
    })
}

/// Sağ tık menüsü. Kayıtlı ve geçmiş komutlar için ayrı öğeler.
fn row_menu(menu: PopupMenu, panel: &Entity<CommandPanel>, key: &Key, hit: &Hit) -> PopupMenu {
    let item = |action, label: SharedString| menu_item(panel, key, action, label);
    match key {
        Key::Saved(_) => menu
            .item(item(RowAction::ChooseRun, tr!("command.choose_run")))
            .item(
                item(RowAction::RunLast, tr!("command.run_last")).disabled(hit.last_run.is_none()),
            )
            .item(item(RowAction::Paste, tr!("command.paste_console")))
            .item(item(
                RowAction::Favorite,
                if hit.favorite {
                    tr!("command.unfavorite")
                } else {
                    tr!("command.favorite")
                },
            ))
            .item(item(RowAction::Edit, tr!("command.edit")))
            .item(item(RowAction::Delete, tr!("command.delete"))),
        Key::History(_) => menu
            .item(item(RowAction::Run, tr!("command.run")))
            .item(item(RowAction::Paste, tr!("command.paste_console")))
            .item(item(RowAction::Keep, tr!("command.keep")))
            .item(item(RowAction::Delete, tr!("command.delete"))),
    }
}

/// Komutun kaynağı: önce kartın son çalıştırdıklarında, sonra şablonlarında aranır.
fn source_of(detail: &CardDetail, command: &str) -> Source {
    detail
        .runs
        .iter()
        .find(|run| run.command == command)
        .map(|run| run.source.clone())
        .or_else(|| {
            detail
                .templates
                .iter()
                .find(|item| item.command == command)
                .map(|item| item.source.clone())
        })
        .unwrap_or_default()
}

fn to_saved(hit: &Hit) -> SavedCommand {
    SavedCommand {
        id: hit.id.unwrap_or_default(),
        title: hit.title.clone(),
        command: hit.command.clone(),
        description: hit.description.clone(),
        category: hit.category.clone(),
        favorite: hit.favorite,
        use_count: hit.use_count,
        last_used: hit.last_used,
        spec: hit.spec.clone(),
        ..Default::default()
    }
}

/// Doldurulacak alanların vurgusu.
fn field_style(cx: &App) -> HighlightStyle {
    let theme = cx.theme();
    HighlightStyle {
        color: Some(theme.warning),
        background_color: Some(theme.warning.opacity(0.25)),
        ..Default::default()
    }
}

/// "5 kez · 3 dk önce"
fn usage(hit: &Hit) -> SharedString {
    if hit.use_count == 0 {
        tr!("command.unused")
    } else {
        tr!(
            "command.usage",
            count = hit.use_count,
            ago = ago(hit.last_used, now())
        )
    }
}

impl Render for CommandPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.search.read(cx).value().is_empty();
        let label = |name: SharedString, count: usize| {
            if searching {
                format!("{name} ({count})")
            } else {
                name.to_string()
            }
        };
        let saved_count = self.saved.as_ref().map_or(0, |r| r.matching);
        let history_count = self.history.as_ref().map_or(0, |r| r.matching);
        let count = self.hits().len();
        let list_bounds = self.list_bounds.clone();
        let this = cx.entity().downgrade();
        let clear_label = if self.session_id().is_some() {
            tr!("command.clear_session")
        } else {
            tr!("command.clear_all")
        };
        let status = self.status_text(searching);
        let secrets = self.mode == Mode::Secrets;
        let vault_open = self.secrets.read(cx).is_open(cx);

        v_flex()
            .key_context(CONTEXT)
            .size_full()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
            .on_action(cx.listener(Self::dismiss))
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .when(secrets && vault_open, |el| {
                                el.child(self.secrets.read(cx).lock_button())
                            })
                            .child(
                                Button::new("add-title")
                                    .icon(IconName::Plus)
                                    .outline()
                                    .small()
                                    .map(|button| {
                                        if secrets {
                                            button
                                                .label(tr!("vault.add"))
                                                .disabled(!vault_open)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.secrets.update(cx, |secrets, cx| {
                                                        secrets.add(window, cx)
                                                    })
                                                }))
                                        } else {
                                            button
                                                .label(tr!("command.add"))
                                                .tooltip(tr!("command.add_hint"))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.add(String::new(), window, cx)
                                                }))
                                        }
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.search)
                                        .small()
                                        .cleanable(true)
                                        .prefix(Icon::new(IconName::Search).small()),
                                ),
                            )
                            .when(secrets && vault_open, |el| {
                                el.child(self.secrets.read(cx).menu())
                            })
                            .when(!secrets, |el| {
                                el.child(
                                    Button::new("more")
                                        .icon(IconName::EllipsisVertical)
                                        .ghost()
                                        .small()
                                        .dropdown_menu_with_anchor(
                                            Anchor::TopRight,
                                            move |menu, _, _| {
                                                let (import, clear) = (this.clone(), this.clone());
                                                menu.item(
                                                    PopupMenuItem::new(tr!("command.import"))
                                                        .icon(Lucide::Import)
                                                        .on_click(move |_, window, cx| {
                                                            let _ =
                                                                import.update(cx, |this, cx| {
                                                                    this.set_mode(
                                                                        Mode::History,
                                                                        cx,
                                                                    );
                                                                    this.import_history(window, cx);
                                                                });
                                                        }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(clear_label.clone())
                                                        .icon(Lucide::Trash)
                                                        .on_click(move |_, window, cx| {
                                                            let _ = clear.update(cx, |this, cx| {
                                                                this.confirm_clear(window, cx)
                                                            });
                                                        }),
                                                )
                                            },
                                        ),
                                )
                            }),
                    )
                    .child(
                        TabBar::new("modes")
                            .segmented()
                            .small()
                            .w_full()
                            .selected_index(self.mode as usize)
                            .child(
                                Tab::new()
                                    .flex_1()
                                    .label(label(tr!("command.saved"), saved_count)),
                            )
                            .child(Tab::new().flex_1().label(tr!("vault.tab")))
                            .child(
                                Tab::new()
                                    .flex_1()
                                    .label(label(tr!("command.history"), history_count)),
                            )
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                let mode = match *ix {
                                    0 => Mode::Saved,
                                    1 => Mode::Secrets,
                                    _ => Mode::History,
                                };
                                this.set_mode(mode, cx);
                            })),
                    )
                    .when(self.mode == Mode::History, |el| {
                        el.child(self.render_scope(cx))
                    })
                    .when(!secrets, |el| el.child(self.render_filters(cx)))
                    .when(self.mode == Mode::History, |el| {
                        el.child(h_flex().child(self.render_sort(cx)))
                    }),
            )
            .when(secrets, |el| {
                el.child(div().flex_1().min_h_0().child(self.secrets.clone()))
            })
            .when(!secrets, |el| {
                el.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            canvas(move |bounds, _, _| list_bounds.set(bounds), |_, _, _, _| {})
                                .absolute()
                                .size_full(),
                        )
                        .map(|el| match self.result() {
                            // İlk yanıt gelmeden boş durum gösterilmez.
                            None => el,
                            Some(result) if count == 0 => el.child(self.render_empty(result, cx)),
                            Some(_) => el
                                .child(
                                    uniform_list(
                                        "commands",
                                        count,
                                        cx.processor(|this, range: Range<usize>, _, cx| {
                                            range
                                                .filter_map(|ix| this.render_row(ix, cx))
                                                .collect::<Vec<_>>()
                                        }),
                                    )
                                    .track_scroll(&self.scroll)
                                    .size_full(),
                                )
                                .vertical_scrollbar(&self.scroll),
                        }),
                )
            })
            .children(status.map(|text| {
                div()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(cx.theme().sidebar_border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(text)
            }))
    }
}
