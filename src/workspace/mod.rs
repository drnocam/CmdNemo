//! Ana pencere: solda oturumlar, ortada seçili oturumun terminalleri, sağda
//! komutlar. Oturum değişiklikleri anında veritabanına yazılır.

mod find;
mod model;
mod sidebar;
mod tiles;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, IconName, Sizable as _, TitleBar, WindowExt as _,
        badge::Badge,
        button::{Button, ButtonVariant, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputState},
        resizable::{h_resizable, resizable_panel},
        tab::{Tab, TabBar},
        v_flex,
    },
    *,
};

use crate::{
    about,
    ai_panel::{AiEvent, AiPanel},
    db::{SessionRow, TerminalRow},
    help,
    i18n::tr,
    image_view,
    layout::Layout,
    library::Library,
    notes,
    notes_panel::NotesPanel,
    notice::{self, Notification, Origin},
    panel::{CommandPanel, PanelEvent},
    settings,
    shell::Integration,
    sound, spec_editor, template,
    terminal::{SearchOutput, TerminalEvent, TerminalView},
    theme, update,
    vault::Vault,
    vault_view::SecretsEvent,
};
use model::{Live, Session, TabKey, Terminal};

actions!(
    workspace,
    [
        NewSession,
        NextSession,
        PreviousSession,
        NewTerminal,
        CloseTerminal,
        NextTerminal,
        PreviousTerminal,
        ToggleSessions,
        ToggleCommands,
        CloseFilter,
        ZoomIn,
        ZoomOut,
        ZoomReset
    ]
);

/// Alt+1…9: sıradaki terminale geç.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = workspace, no_json)]
pub struct ActivateTerminal(pub usize);

const CONTEXT: &str = "Workspace";
const LEFT_WIDTH: f32 = 220.;
const RIGHT_WIDTH: f32 = 340.;
/// Bu kadar süre boşta ve görünmez kalan terminalin eski çıktısı bırakılır.
const IDLE_AFTER: Duration = Duration::from_secs(10 * 60);
const IDLE_CHECK: Duration = Duration::from_secs(60);
/// Kabuk istemi yazdıktan sonra satır düzenleyicisinin hazır olması için.
/// Bundan uzun süren komut, pencere arkadayken bitince masaüstünde bildirilir;
/// sürerken oturumunu listenin başına geçirir.
const LONG_COMMAND: Duration = Duration::from_secs(10);
const SHELL_READY: Duration = Duration::from_millis(150);

pub fn init(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("escape", CloseFilter, Some("SessionFilter")),
        KeyBinding::new("escape", CloseFilter, Some("SessionFilter > Input")),
        KeyBinding::new("ctrl-shift-o", NewSession, context),
        KeyBinding::new("ctrl-shift-pagedown", NextSession, context),
        KeyBinding::new("ctrl-shift-pageup", PreviousSession, context),
        KeyBinding::new("ctrl-shift-t", NewTerminal, context),
        KeyBinding::new("ctrl-shift-w", CloseTerminal, context),
        KeyBinding::new("ctrl-tab", NextTerminal, context),
        KeyBinding::new("ctrl-shift-tab", PreviousTerminal, context),
        KeyBinding::new("ctrl-shift-b", ToggleSessions, context),
        KeyBinding::new("ctrl-shift-e", ToggleCommands, context),
        KeyBinding::new("ctrl-=", ZoomIn, context),
        KeyBinding::new("ctrl-+", ZoomIn, context),
        KeyBinding::new("ctrl--", ZoomOut, context),
        KeyBinding::new("ctrl-0", ZoomReset, context),
    ]);
    let digits = [
        "alt-1", "alt-2", "alt-3", "alt-4", "alt-5", "alt-6", "alt-7", "alt-8", "alt-9",
    ];
    cx.bind_keys(
        digits
            .into_iter()
            .enumerate()
            .map(|(ix, keys)| KeyBinding::new(keys, ActivateTerminal(ix), context)),
    );
}

/// Yeniden adlandırılan kayıt.
#[derive(Clone, Copy)]
enum Target {
    Session(i64),
    Terminal(i64),
}

/// Sağ panelin açık sekmesi; kalıcı değildir.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum RightTab {
    #[default]
    Commands,
    Notes,
    Ai,
}

pub struct Workspace {
    library: Entity<Library>,
    panel: Entity<CommandPanel>,
    notes: Entity<NotesPanel>,
    ai: Entity<AiPanel>,
    right_tab: RightTab,
    /// Gece yarısını anlamak için son görülen gün.
    today: jiff::civil::Date,
    integration: Option<Integration>,
    sessions: Vec<Session>,
    selected: Option<i64>,
    /// Her kabuğa süreç boyunca benzersiz numara; kanca borusunun adıdır.
    next_run: u64,
    /// Odak, kabuğu başlayınca bu terminale verilecek.
    focus_when_started: Option<i64>,
    /// Düzen seçicide farenin üzerinde olduğu (satır, sütun).
    grid_hover: Option<(usize, usize)>,
    /// Açıksa oturum listesi süzülür.
    filter: Option<sidebar::Filter>,
    /// Sekme çubuğunun kaydırması ve en son görünür kılınan (oturum, sekme).
    tabs_scroll: ScrollHandle,
    revealed_tab: Option<(i64, TabKey)>,
    /// Sekmeler çubuğa sığmıyor; sekme listesi düğmesi görünür.
    tabs_overflow: bool,
    /// Çıkış onayı ekranda; ikinci kapatma isteği yeni pencere açmaz.
    quit_asked: bool,
    show_left: bool,
    show_right: bool,
    /// Açılıştaki genişlikler; sonrasını yeniden boyutlandırma bileşeni tutar.
    widths: (f32, f32),
    focus: FocusHandle,
    _panels: [Subscription; 3],
    _update: Subscription,
    _library: Subscription,
    _notices: Subscription,
    _idle: Task<()>,
    _activation: Subscription,
}

impl Workspace {
    pub fn new(
        library: Entity<Library>,
        vault: Entity<Vault>,
        integration: Option<Integration>,
        stored: (Vec<SessionRow>, Vec<TerminalRow>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let panel = cx.new(|cx| CommandPanel::new(library.clone(), vault.clone(), window, cx));
        let notes = cx.new(|cx| NotesPanel::new(library.clone(), window, cx));
        let this = cx.weak_entity();
        let folder = move |cx: &App| {
            let this = this.upgrade()?;
            this.read(cx).active_terminal().map(|t| t.cwd.clone())
        };
        let ai = cx.new(|cx| AiPanel::new(library.clone(), vault, folder, window, cx));
        let library_watch = cx.observe(&library, |_, _, cx| cx.notify());
        let secrets = panel.read(cx).secrets().clone();
        let subscriptions = [
            cx.subscribe_in(&panel, window, |this, _, event, window, cx| match event {
                PanelEvent::Send { command, run } => this.send(command, *run, window, cx),
                PanelEvent::FocusTerminal => this.focus_active(window, cx),
            }),
            cx.subscribe_in(&secrets, window, |this, _, event, window, cx| match event {
                SecretsEvent::Paste { text, enter } => this.paste_secret(text, *enter, window, cx),
            }),
            cx.subscribe_in(&ai, window, |this, _, event, window, cx| match event {
                AiEvent::Send { command, run } => this.send(command, *run, window, cx),
            }),
        ];
        let idle = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(IDLE_CHECK).await;
                let alive = this.update(cx, |this, cx| {
                    this.trim_idle(cx);
                    this.check_day(cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let settings = library.read(cx);
        let width = |key: &str, default: f32| {
            settings
                .setting(key)
                .and_then(|value| value.parse().ok())
                .unwrap_or(default)
        };
        let mut this = Self {
            show_left: settings.setting("show_left") != Some("false"),
            show_right: settings.setting("show_right") != Some("false"),
            widths: (
                width("left_width", LEFT_WIDTH),
                width("right_width", RIGHT_WIDTH),
            ),
            library,
            panel,
            notes,
            ai,
            right_tab: RightTab::Commands,
            today: notes::today(),
            integration,
            sessions: model::load(stored.0, stored.1),
            selected: None,
            next_run: 1,
            focus_when_started: None,
            grid_hover: None,
            filter: None,
            tabs_scroll: ScrollHandle::new(),
            revealed_tab: None,
            tabs_overflow: false,
            quit_asked: false,
            focus: cx.focus_handle(),
            _panels: subscriptions,
            _update: cx.observe(&update::shared(cx), |_, _, cx| cx.notify()),
            _library: library_watch,
            _notices: notice::watch(cx),
            _idle: idle,
            // Öne gelince görünen terminallerin "bitti" işareti kalkar.
            _activation: cx.observe_window_activation(window, |this, _, cx| {
                this.rearm_bells();
                cx.notify();
            }),
        };
        // Pencere yöneticisinin kapatma isteği; başlık çubuğundaki düğme ayrıdır.
        let workspace = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            workspace
                .update(cx, |this, cx| this.may_quit(window, cx))
                .unwrap_or(true)
        });
        // İlk kurulumda boş pencere yerine çalışır bir terminal karşılasın.
        if this.sessions.is_empty() {
            this.new_session(&NewSession, window, cx);
        } else {
            this.focus.focus(window, cx);
        }
        this.sync_notes(cx);
        this
    }

    // ---- Erişim ve kayıt ----

    fn selected_session(&self) -> Option<&Session> {
        self.session(self.selected?)
    }

    fn session(&self, id: i64) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    fn session_mut(&mut self, id: i64) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    fn session_of(&self, terminal: i64) -> Option<&Session> {
        self.sessions
            .iter()
            .find(|s| s.terminal(terminal).is_some())
    }

    fn terminal(&self, id: i64) -> Option<&Terminal> {
        self.session_of(id)?.terminal(id)
    }

    fn terminal_mut(&mut self, id: i64) -> Option<&mut Terminal> {
        self.sessions
            .iter_mut()
            .flat_map(|s| &mut s.terminals)
            .find(|t| t.id == id)
    }

    /// Seçili oturumun etkin terminali.
    fn active_terminal(&self) -> Option<&Terminal> {
        let session = self.selected_session().filter(|s| s.open)?;
        session.terminal(session.layout.focused()?)
    }

    /// Terminalle ilgili bildirimin listede görünecek yeri.
    fn origin(&self, id: i64) -> Option<Origin> {
        let session = self.session_of(id)?;
        Some(Origin {
            terminal: id,
            session: session.name.clone().into(),
        })
    }

    fn store_session(&self, id: i64, cx: &App) {
        if let Some(session) = self.session(id) {
            self.library.read(cx).put_session(SessionRow {
                id,
                name: session.name.clone(),
                position: session.position,
                layout: session.layout.to_string(),
            });
        }
    }

    fn store_terminal(&self, id: i64, cx: &App) {
        let Some(session) = self.session_of(id) else {
            return;
        };
        if let Some(terminal) = session.terminal(id) {
            self.library.read(cx).put_terminal(TerminalRow {
                id,
                session_id: session.id,
                name: terminal.name.clone(),
                cwd: terminal.cwd.to_string_lossy().into_owned(),
                last_command: terminal.last_command.clone(),
                position: terminal.position,
            });
        }
    }

    // ---- Oturumlar ----

    fn select(&mut self, id: i64, cx: &mut Context<Self>) {
        self.selected = Some(id);
        let name = self.session(id).map(|s| s.name.clone().into());
        self.panel.update(cx, |panel, cx| {
            panel.set_session(name.map(|name| (id, name)), cx)
        });
        self.sync_notes(cx);
        cx.notify();
    }

    /// Notlar sekmesine açık oturumu ve oturum adlarını verir.
    fn sync_notes(&self, cx: &mut Context<Self>) {
        let current = self.selected.and_then(|id| {
            self.session(id)
                .map(|s| (id, SharedString::from(s.name.clone())))
        });
        let sessions: Vec<(i64, SharedString)> = self
            .sessions
            .iter()
            .map(|s| (s.id, SharedString::from(s.name.clone())))
            .collect();
        notice::set_session(current.as_ref().map(|(_, name)| name.clone()), cx);
        self.notes
            .update(cx, |notes, cx| notes.set_sessions(current, sessions, cx));
    }

    /// Gün değiştiyse geciken maddeler yeniden işaretlenir.
    fn check_day(&mut self, cx: &mut Context<Self>) {
        let today = notes::today();
        if today != self.today {
            self.today = today;
            self.notes.update(cx, |_, cx| cx.notify());
            cx.notify();
        }
    }

    fn open_session(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_mut(id) else {
            return;
        };
        if session.terminals.is_empty() {
            session.open = true;
            self.select(id, cx);
            self.add_terminal(id, home(), window, cx);
            return;
        }
        if !session.open {
            session.open = true;
            for terminal in &mut session.terminals {
                terminal.error = None;
            }
        }
        if session.layout.focused().is_none() {
            let order = session.order();
            let shown = order
                .iter()
                .find(|id| session.layout.is_visible(**id))
                .unwrap_or(&order[0]);
            session.layout.show(*shown);
        }
        self.select(id, cx);
        self.focus_active(window, cx);
    }

    fn new_session(&mut self, _: &NewSession, window: &mut Window, cx: &mut Context<Self>) {
        // Yeni oturum süzgece uymayıp gizli kalmasın.
        self.filter = None;
        let cwd = self.active_terminal().map_or_else(home, |t| t.cwd.clone());
        let id = 1 + self.sessions.iter().map(|s| s.id).max().unwrap_or(0);
        let position = 1 + self.sessions.iter().map(|s| s.position).max().unwrap_or(0);
        let name = (1..)
            .map(|n| tr!("session.default_name", n = n).to_string())
            .find(|name| self.sessions.iter().all(|s| s.name != *name))
            .unwrap_or_default();
        self.sessions.push(Session {
            id,
            position,
            name,
            open: true,
            layout: Layout::default(),
            terminals: Vec::new(),
            dividers: Default::default(),
        });
        self.store_session(id, cx);
        self.select(id, cx);
        self.add_terminal(id, cwd, window, cx);
    }

    /// Sürüklenen oturumu bırakıldığı oturumun yerine taşır.
    fn move_session(&mut self, from: i64, to: i64, cx: &mut Context<Self>) {
        if model::move_session(&mut self.sessions, from, to) {
            for session in &self.sessions {
                self.store_session(session.id, cx);
            }
            self.sync_notes(cx);
            cx.notify();
        }
    }

    fn cycle_session(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Yalnız açık oturumlar: kapalı olanı açmak kullanıcının kararıdır.
        let open: Vec<i64> = self
            .ordered_sessions(cx)
            .into_iter()
            .filter(|(_, s)| s.open)
            .map(|(_, s)| s.id)
            .collect();
        if let Some(id) = neighbour(&open, self.selected, forward) {
            self.open_session(id, window, cx);
        }
    }

    /// Onay alıp terminalleri sonlandırır; kayıt, sekmeler ve geçmiş kalır.
    fn close_session(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(id).filter(|s| s.open) else {
            return;
        };
        self.confirm_close(session, window, cx, move |this, window, cx| {
            this.end_session(id, window, cx)
        });
    }

    /// Oturumun kapanacağını, varsa çalışan komutlarıyla birlikte sorar.
    fn confirm_close(
        &self,
        session: &Session,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let running = session.running(cx);
        let title = tr!("session.close_title", name = session.name);
        let text = if running.is_empty() {
            tr!("session.close_idle_text")
        } else {
            tr!("session.close_text", commands = running.join(", "))
        };
        self.confirm(title, text, tr!("session.close"), window, cx, run);
    }

    /// Çalışan komut yoksa pencere kapanabilir; varsa önce sorulur.
    fn may_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let running: Vec<String> = self.sessions.iter().flat_map(|s| s.running(cx)).collect();
        if running.is_empty() {
            return true;
        }
        if !self.quit_asked {
            self.quit_asked = true;
            self.confirm(
                tr!("app.quit_title"),
                tr!("session.close_text", commands = running.join(", ")),
                tr!("app.quit"),
                window,
                cx,
                |_, window, _| window.remove_window(),
            );
        }
        false
    }

    fn end_session(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session_mut(id) {
            session.open = false;
            for terminal in &mut session.terminals {
                terminal.live = None;
                terminal.queued = None;
                terminal.idle_since = None;
                terminal.mark_seen();
            }
        }
        if self.selected == Some(id) {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn delete_session(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(id) else {
            return;
        };
        let title = tr!("session.delete_title", name = session.name);
        let text = tr!("session.delete_text");
        self.confirm(
            title,
            text,
            tr!("session.delete"),
            window,
            cx,
            move |this, window, cx| {
                this.end_session(id, window, cx);
                this.sessions.retain(|s| s.id != id);
                this.library.read(cx).delete_session(id);
                this.library
                    .update(cx, |library, cx| library.unlink_notes(id, cx));
                if this.selected == Some(id) {
                    this.selected = None;
                    this.panel
                        .update(cx, |panel, cx| panel.set_session(None, cx));
                }
                this.sync_notes(cx);
                cx.notify();
            },
        );
    }

    // ---- Terminaller ----

    /// Yeni terminal, etkin terminalin klasöründe açılır.
    fn new_terminal(&mut self, _: &NewTerminal, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.selected_session().filter(|s| s.open) else {
            match self.selected {
                Some(id) => self.open_session(id, window, cx),
                None => self.new_session(&NewSession, window, cx),
            }
            return;
        };
        let id = session.id;
        let cwd = self
            .active_terminal()
            .or(session.terminals.last())
            .map_or_else(home, |t| t.cwd.clone());
        self.add_terminal(id, cwd, window, cx);
    }

    fn add_terminal(
        &mut self,
        session: i64,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = 1 + self
            .sessions
            .iter()
            .flat_map(|s| s.order())
            .max()
            .unwrap_or(0);
        if let Some(session) = self.session_mut(session) {
            let mut terminal = Terminal::new(id, cwd);
            if let Some(last) = session.terminals.last() {
                terminal.position = id.max(last.position + 1);
            }
            session.terminals.push(terminal);
            session.layout.add(id);
        }
        self.store_terminal(id, cx);
        self.store_session(session, cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Gözü çizilen terminalin kabuğunu başlatır.
    fn start_terminal(
        &mut self,
        id: i64,
        area: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(terminal) = self.terminal(id) else {
            return;
        };
        let open = self.session_of(id).is_some_and(|s| s.open);
        if !open || terminal.live.is_some() || terminal.error.is_some() {
            return;
        }
        let mut cwd = terminal.cwd.clone();
        if !cwd.is_dir() {
            notice::push(
                window,
                Notification::warning(tr!("terminal.folder_missing", path = cwd.display()))
                    .origin(self.origin(id)),
                cx,
            );
            cwd = home();
        }
        let run = self.next_run;
        self.next_run += 1;
        let spawned = TerminalView::spawn(
            self.integration.as_ref(),
            run,
            Some(cwd.clone()),
            area,
            window,
            cx,
        );
        let view = match spawned {
            Ok(view) => view,
            Err(err) => {
                if let Some(terminal) = self.terminal_mut(id) {
                    terminal.error = Some(tr!("terminal.open_failed", error = format!("{err:#}")));
                }
                cx.notify();
                return;
            }
        };
        let events = cx.subscribe_in(&view, window, move |this, _, event, window, cx| {
            this.on_terminal_event(id, event, window, cx)
        });
        let handle = view.focus_handle(cx);
        let focused = cx.on_focus(&handle, window, move |this, _, cx| {
            this.on_terminal_focus(id, cx)
        });
        let hookless = !view.read(cx).reports_commands();
        if let Some(terminal) = self.terminal_mut(id) {
            terminal.cwd = cwd;
            terminal.live = Some(Live {
                view,
                _subscriptions: [events, focused],
            });
        }
        if self.focus_when_started == Some(id) {
            self.focus_when_started = None;
            // Kullanıcı bu arada arama kutusuna geçmiş olabilir.
            if self.focus.is_focused(window) {
                handle.focus(window, cx);
            }
        }
        if hookless {
            self.deliver(id, window, cx);
        }
        cx.notify();
    }

    fn on_terminal_event(
        &mut self,
        id: i64,
        event: &TerminalEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalEvent::Changed => {
                self.deliver(id, window, cx);
                let Some(terminal) = self.terminal_mut(id) else {
                    return;
                };
                let cwd = terminal
                    .live
                    .as_ref()
                    .and_then(|live| live.view.read(cx).cwd.clone());
                if let Some(cwd) = cwd.filter(|cwd| *cwd != terminal.cwd) {
                    terminal.cwd = cwd;
                    self.store_terminal(id, cx);
                }
                cx.notify();
            }
            TerminalEvent::CommandRun(command) => {
                self.record(id, command, cx);
                // Komut uzarsa oturumu listenin başına geçer.
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(LONG_COMMAND).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            TerminalEvent::CommandFinished { command, took } => {
                self.on_finished(id, command, *took, window, cx)
            }
            TerminalEvent::Bell { command } => self.on_bell(id, command, window, cx),
            TerminalEvent::RemoteFile => notice::push(
                window,
                Notification::warning(tr!("image.remote"))
                    .title(tr!("image.remote_title"))
                    .origin(self.origin(id))
                    .toast(|toast| toast.id::<RemoteFile>()),
                cx,
            ),
            TerminalEvent::OpenImage(path) => image_view::open(path.clone(), window, cx),
            TerminalEvent::Exited => self.remove_terminal(id, window, cx),
        }
    }

    /// Etkin terminalin çıktısında arama kutusunu açar.
    fn search_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live = self.active_terminal().and_then(|t| t.live.as_ref());
        if let Some(view) = live.map(|live| live.view.clone()) {
            view.update(cx, |view, cx| view.open_search(window, cx));
        }
    }

    /// Bakılmayan terminalde biten komutu işaretler; komut uzun sürdüyse
    /// bildirir de.
    fn on_finished(
        &mut self,
        id: i64,
        command: &str,
        took: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session_of(id) else {
            return;
        };
        if self.is_watched(session, id, window) {
            return;
        }
        let name = session.name.clone();
        let Some(terminal) = self.terminal_mut(id) else {
            return;
        };
        terminal.finish();
        let failed = terminal.failed(cx);
        cx.notify();
        if took < LONG_COMMAND || !settings::notify_done(self.library.read(cx)) {
            return;
        }
        let title = match shown_command(command) {
            Some(line) if failed => tr!("terminal.failed_command", command = line),
            Some(line) => tr!("terminal.finished_command", command = line),
            None if failed => tr!("terminal.failed"),
            None => tr!("terminal.finished"),
        };
        let text = format!("{name} · {}", duration(took));
        self.notify_terminal(id, title, text, window, cx);
    }

    /// Bakılmayan terminalde zil çalan programı (ör. onay bekleyen ajan)
    /// işaretler ve bildirir.
    fn on_bell(&mut self, id: i64, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_of(id) else {
            return;
        };
        if self.is_watched(session, id, window) {
            return;
        }
        let name = session.name.clone();
        let notify = settings::notify_done(self.library.read(cx));
        let Some(terminal) = self.terminal_mut(id) else {
            return;
        };
        let send = terminal.ring(notify);
        cx.notify();
        if !send {
            return;
        }
        let title = match shown_command(command) {
            Some(line) => tr!("terminal.waiting_command", command = line),
            None => tr!("terminal.waiting"),
        };
        self.notify_terminal(id, title, name, window, cx);
    }

    /// Terminal ekranda ve pencere önde mi?
    fn is_watched(&self, session: &Session, id: i64, window: &Window) -> bool {
        window.is_window_active()
            && self.selected == Some(session.id)
            && session.layout.is_visible(id)
    }

    /// Tıklanınca terminale götüren bildirim; ayar açıksa sesli. Pencere öndeyse
    /// uygulamanın içinde, arkadaysa masaüstünde görünür.
    fn notify_terminal(
        &self,
        id: i64,
        title: SharedString,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if settings::notify_sound(self.library.read(cx)) {
            sound::play();
        }
        let this = cx.weak_entity();
        let active = window.is_window_active();
        notice::push(
            window,
            Notification::info(text)
                .title(title)
                .origin(self.origin(id))
                .toast(|toast| {
                    let toast = toast.id1::<Finished>(id as usize);
                    let toast = if active {
                        toast.placement(Anchor::BottomRight)
                    } else {
                        toast.system()
                    };
                    toast.on_click(move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| this.reveal(id, window, cx));
                    })
                }),
            cx,
        );
    }

    /// Pencereye dönüldü ya da pencereden ayrılındı: açılmayan oturumların
    /// sonraki zili de yeniden bildirilir. Noktaları terminale bakılana kadar kalır.
    fn rearm_bells(&mut self) {
        for session in &mut self.sessions {
            for terminal in &mut session.terminals {
                terminal.rearm();
            }
        }
    }

    /// Ekranda duran terminallerin "bitti" işaretini kaldırır.
    fn mark_seen(&mut self, window: &Window) {
        if !window.is_window_active() {
            return;
        }
        if let Some(session) = self.selected.and_then(|id| self.session_mut(id)) {
            for terminal in &mut session.terminals {
                if session.layout.is_visible(terminal.id) {
                    terminal.mark_seen();
                }
            }
        }
    }

    fn record(&mut self, id: i64, command: &str, cx: &mut Context<Self>) {
        let session = self.session_of(id).map(|s| s.id);
        self.library
            .update(cx, |library, cx| library.record(session, command, cx));
        // Boşlukla başlayan komut gizlidir; sekmede de iz bırakmaz.
        if !command.starts_with(char::is_whitespace)
            && let Some(terminal) = self.terminal_mut(id)
        {
            terminal.last_command = command.trim_end().to_string();
            self.store_terminal(id, cx);
        }
    }

    /// Tıklanan ya da klavyeyle gelinen terminal etkin göz olur.
    fn on_terminal_focus(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(session) = self.selected
            && let Some(slot) = self.session(session).and_then(|s| s.layout.slot_of(id))
        {
            self.focus_slot(slot, cx);
        }
    }

    fn focus_slot(&mut self, slot: usize, cx: &mut Context<Self>) {
        let Some(id) = self.selected else { return };
        if let Some(session) = self.session_mut(id)
            && session.layout.active() != slot
        {
            session.layout.focus(slot);
            self.store_session(id, cx);
            cx.notify();
        }
    }

    /// Seçili oturumun düzenini değiştirir, saklar ve etkin terminale odaklanır.
    fn relayout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Session),
    ) {
        let Some(id) = self.selected else { return };
        if let Some(session) = self.session_mut(id) {
            change(session);
            self.store_session(id, cx);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn show_terminal(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.relayout(window, cx, |session| session.layout.show(id));
    }

    /// Etkin sekme değiştiyse sekme çubuğunu onu gösterecek kadar kaydırır.
    fn reveal_tab(&mut self) {
        let active = self.selected_session().and_then(|session| {
            let tab = session.active_tab()?;
            let ix = session.tabs().iter().position(|other| *other == tab)?;
            Some((ix, (session.id, tab)))
        });
        let shown = active.map(|(_, shown)| shown);
        if shown != self.revealed_tab {
            self.revealed_tab = shown;
            if let Some((ix, _)) = active {
                self.tabs_scroll.scroll_to_item(ix);
            }
        }
    }

    /// Önüne sekme gelmiş bölünmüş görünüme döner.
    fn show_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.relayout(window, cx, |session| session.layout.show_split());
    }

    /// Gözdeki terminali sekmelere döndürür.
    fn detach_terminal(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.relayout(window, cx, |session| session.layout.detach(id));
    }

    /// Terminali çalışan kabuğuyla birlikte başka oturuma taşır. Kullanıcı
    /// bulunduğu oturumda kalır; taşınan, hedefe geçince önde durur.
    fn move_terminal(&mut self, id: i64, target: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.session_of(id).map(|s| s.id) else {
            return;
        };
        if source == target || self.session(target).is_none() {
            return;
        }
        let Some(owner) = self.session_mut(source) else {
            return;
        };
        let order = owner.order();
        let Some(ix) = order.iter().position(|other| *other == id) else {
            return;
        };
        owner.layout.take_out(id, &order);
        let terminal = owner.terminals.remove(ix);
        let emptied = owner.terminals.is_empty();
        if let Some(session) = self.session_mut(target) {
            // Kayıtlar bu sırayla yüklenir; bellekteki sıra da aynı kalsın.
            let key = (terminal.position, id);
            let ix = session
                .terminals
                .partition_point(|t| (t.position, t.id) < key);
            session.terminals.insert(ix, terminal);
            session.layout.show(id);
            session.open = true;
        }
        self.store_terminal(id, cx);
        self.store_session(source, cx);
        self.store_session(target, cx);
        if emptied {
            // Geride gösterilecek bir şey kalmadı; terminalin peşinden gidilir.
            self.end_session(source, window, cx);
            self.open_session(target, window, cx);
        } else if self.selected == Some(source) {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    fn place_terminal(
        &mut self,
        id: i64,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.relayout(window, cx, |session| session.layout.place(id, slot));
    }

    fn set_grid(&mut self, rows: usize, cols: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.relayout(window, cx, |session| session.layout.set_grid(rows, cols));
    }

    /// Sürüklenen sekmeyi bırakıldığı sekmenin yerine taşır.
    fn move_tab(&mut self, from: TabKey, to: TabKey, window: &mut Window, cx: &mut Context<Self>) {
        let mut moved = false;
        self.relayout(window, cx, |session| moved = session.move_tab(from, to));
        if let Some(session) = self.selected_session().filter(|_| moved) {
            for id in session.order() {
                self.store_terminal(id, cx);
            }
        }
    }

    fn retry(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(terminal) = self.terminal_mut(id) {
            terminal.error = None;
            cx.notify();
        }
    }

    /// Sistemin klasör penceresini açar; seçilen klasöre terminali götürür.
    fn pick_folder(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.warn_if_busy(id, window, cx) {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("terminal.pick_folder")),
        });
        cx.spawn_in(window, async move |this, cx| {
            // Kanal yanıtsız kapanırsa pencere vazgeçilmiş sayılır.
            let Ok(picked) = picked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(paths) => {
                    if let Some(dir) = paths.and_then(|paths| paths.into_iter().next()) {
                        this.go_to_folder(id, dir, window, cx);
                    }
                }
                Err(err) => notice::push(
                    window,
                    Notification::error(format!("{err:#}"))
                        .title(tr!("terminal.picker_failed"))
                        .origin(this.origin(id)),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn go_to_folder(&mut self, id: i64, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // Klasör seçilirken terminalde komut başlamış olabilir.
        if self.warn_if_busy(id, window, cx) {
            return;
        }
        let Some(terminal) = self.terminal_mut(id) else {
            return;
        };
        if let Some(live) = &terminal.live {
            let view = live.view.clone();
            if !view.update(cx, |view, cx| view.change_dir(&dir, cx)) {
                notice::push(
                    window,
                    Notification::warning(tr!("terminal.bad_folder_name")).origin(self.origin(id)),
                    cx,
                );
                return;
            }
        } else {
            // Kabuk henüz başlamadı; doğrudan bu klasörde açılır.
            terminal.cwd = dir;
            terminal.error = None;
            self.store_terminal(id, cx);
        }
        // Bu arada başka oturuma geçildiyse onun düzenine dokunulmaz.
        if self.selected.is_some() && self.session_of(id).map(|s| s.id) == self.selected {
            self.show_terminal(id, window, cx);
        }
        cx.notify();
    }

    /// Komut çalışırken yazılan `cd` kabuğa değil o programa giderdi.
    fn warn_if_busy(&self, id: i64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(running) = self.terminal(id).and_then(|t| t.running(cx)) else {
            return false;
        };
        notice::push(
            window,
            Notification::warning(tr!("terminal.busy", command = running)).origin(self.origin(id)),
            cx,
        );
        true
    }

    fn cycle_terminal(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.selected_session().filter(|s| s.open) else {
            return;
        };
        if let Some(id) = neighbour(&session.shown_order(), session.layout.focused(), forward) {
            self.show_terminal(id, window, cx);
        }
    }

    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_when_started = None;
        match self.active_terminal() {
            Some(Terminal {
                live: Some(live), ..
            }) => live.view.focus_handle(cx).focus(window, cx),
            waiting => {
                self.focus_when_started = waiting.map(|t| t.id);
                self.focus.focus(window, cx)
            }
        }
    }

    /// Kapatır; içinde komut çalışıyorsa ya da oturum da kapanacaksa önce sorar.
    fn close_terminal(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session_of(id).filter(|s| s.terminals.len() == 1) {
            self.confirm_close(session, window, cx, move |this, window, cx| {
                this.remove_terminal(id, window, cx)
            });
            return;
        }
        let Some(running) = self.terminal(id).and_then(|t| t.running(cx)) else {
            self.remove_terminal(id, window, cx);
            return;
        };
        self.confirm(
            tr!("terminal.close_title"),
            tr!("terminal.close_text", command = running),
            tr!("terminal.close"),
            window,
            cx,
            move |this, window, cx| this.remove_terminal(id, window, cx),
        );
    }

    fn remove_terminal(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_of(id).map(|s| s.id) else {
            return;
        };
        // Odak başka yerdeyse (ör. arama kutusu) orada kalsın.
        let refocus = self.focus.is_focused(window)
            || self
                .terminal(id)
                .and_then(|t| t.live.as_ref())
                .is_some_and(|live| live.view.read(cx).has_focus(window, cx));
        let Some(owner) = self.session_mut(session) else {
            return;
        };
        if owner.terminals.len() == 1 {
            // Son terminalin kaydı kalır: oturum yeniden açılınca aynı
            // klasörde tek terminalle başlar.
            owner.terminals[0].name.clear();
            owner.layout = Layout::default();
            owner.layout.add(id);
            self.store_terminal(id, cx);
            self.end_session(session, window, cx);
        } else {
            let order = owner.order();
            owner.layout.remove(id, &order);
            owner.terminals.retain(|t| t.id != id);
            self.library.read(cx).delete_terminal(id);
            if refocus && self.selected == Some(session) {
                self.focus_active(window, cx);
            }
        }
        self.store_session(session, cx);
        cx.notify();
    }

    /// Uzun süre boşta ve görünmez duran terminallerin belleğini küçültür.
    fn trim_idle(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected;
        for session in &mut self.sessions {
            let shown = selected == Some(session.id);
            for terminal in &mut session.terminals {
                let Some(live) = &terminal.live else { continue };
                let visible = shown && session.layout.is_visible(terminal.id);
                // Yeni biten bir komutun çıktısı da süre boyunca beklesin.
                if visible || live.view.read(cx).running.is_some() {
                    terminal.idle_since = None;
                    continue;
                }
                let since = terminal.idle_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= IDLE_AFTER {
                    terminal.idle_since = None;
                    live.view.update(cx, |view, _| view.trim_history());
                }
            }
        }
    }

    // ---- Komut gönderme ----

    /// Komutu etkin terminale gönderir; gerekirse oturumu ya da terminali açar.
    fn send(&mut self, command: &str, run: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_terminal().is_none() {
            // Etkin göz boşsa yeni terminal oraya yerleşir.
            self.new_terminal(&NewTerminal, window, cx);
        }
        let Some(id) = self.active_terminal().map(|t| t.id) else {
            return;
        };
        let Some(terminal) = self.terminal_mut(id) else {
            return;
        };
        match &terminal.live {
            Some(live) => {
                let view = live.view.clone();
                self.send_to(id, view, command, run, cx);
            }
            None => terminal.queued = Some((command.to_string(), run)),
        }
        self.focus_active(window, cx);
    }

    /// Yalnız çalışan terminale yapıştırır; şifre, açılacak bir kabuk için bekletilmez.
    fn paste_secret(
        &mut self,
        text: &str,
        enter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live = self.active_terminal().and_then(|t| t.live.as_ref());
        let Some(view) = live.map(|live| live.view.clone()) else {
            notice::push(window, Notification::warning(tr!("vault.no_terminal")), cx);
            return;
        };
        // İstemde Enter, şifreyi komut diye çalıştırır ve geçmişe yazar.
        if enter && view.read(cx).at_prompt() {
            notice::push(window, Notification::warning(tr!("vault.not_asked")), cx);
            return;
        }
        view.update(cx, |view, cx| view.paste_secret(text, enter, cx));
        self.focus_active(window, cx);
    }

    fn send_to(
        &mut self,
        id: i64,
        view: Entity<TerminalView>,
        command: &str,
        run: bool,
        cx: &mut Context<Self>,
    ) {
        view.update(cx, |view, cx| view.send_command(command, run, cx));
        // Kancası olmayan kabuklar çalışan komutu bildirmez.
        if run && !template::has_fields(command) && !view.read(cx).reports_commands() {
            self.record(id, command, cx);
        }
    }

    /// Kabuk açılırken bekletilen komutu gönderir.
    fn deliver(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal_mut(id) else {
            return;
        };
        let Some((command, run)) = terminal.queued.take() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SHELL_READY).await;
            let _ = this.update(cx, |this, cx| {
                let view = this
                    .terminal(id)
                    .and_then(|t| Some(t.live.as_ref()?.view.clone()));
                if let Some(view) = view {
                    this.send_to(id, view, &command, run, cx);
                }
            });
        })
        .detach();
    }

    // ---- Pencereler ----

    fn confirm(
        &self,
        title: SharedString,
        text: SharedString,
        action: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let this = cx.entity();
        let run = std::rc::Rc::new(run);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (this, run) = (this.clone(), run.clone());
            let closed = this.clone();
            dialog
                .title(title.clone())
                .description(text.clone())
                .confirm()
                .ok_text(action.clone())
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(tr!("common.cancel"))
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| run(this, window, cx));
                    true
                })
                .on_close(move |_, _, cx| closed.update(cx, |this, _| this.quit_asked = false))
        });
    }

    fn rename(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let (title, hint, name) = match target {
            Target::Session(id) => (
                tr!("session.rename"),
                tr!("session.name"),
                self.session(id).map(|s| s.name.clone()),
            ),
            Target::Terminal(id) => (
                tr!("terminal.rename"),
                tr!("terminal.name_hint"),
                self.terminal(id).map(|t| t.name.clone()),
            ),
        };
        let Some(name) = name else { return };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(hint)
                .default_value(name)
        });
        let this = cx.entity();
        let first = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let rename = {
                let (this, input) = (this.clone(), input.clone());
                move |cx: &mut App| {
                    let name = input.read(cx).value().trim().to_string();
                    this.update(cx, |this, cx| this.set_name(target, name, cx));
                }
            };
            let on_click = rename.clone();
            dialog
                .title(title.clone())
                .w(px(380.))
                .on_ok(move |_, _, cx| {
                    rename(cx);
                    true
                })
                .child(Input::new(&input))
                .footer(
                    DialogFooter::new().child(
                        Button::new("rename")
                            .primary()
                            .label(tr!("common.rename_action"))
                            .on_click(move |_, window, cx| {
                                on_click(cx);
                                window.close_dialog(cx);
                            }),
                    ),
                )
        });
    }

    fn set_name(&mut self, target: Target, name: String, cx: &mut Context<Self>) {
        match target {
            // Oturumun kendiliğinden bir adı yoktur; boş ad eskisini korur.
            Target::Session(id) if !name.is_empty() => {
                if let Some(session) = self.session_mut(id) {
                    session.name = name;
                }
                self.store_session(id, cx);
                if self.selected == Some(id) {
                    self.select(id, cx);
                }
            }
            Target::Session(_) => {}
            Target::Terminal(id) => {
                if let Some(terminal) = self.terminal_mut(id) {
                    terminal.name = name;
                }
                self.store_terminal(id, cx);
            }
        }
        self.sync_notes(cx);
        cx.notify();
    }

    // ---- Paneller ve ayarlar ----

    fn toggle_left(&mut self, cx: &mut Context<Self>) {
        self.show_left = !self.show_left;
        let value = self.show_left;
        self.library
            .update(cx, |library, _| library.set_setting("show_left", value));
        cx.notify();
    }

    fn toggle_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_right = !self.show_right;
        let value = self.show_right;
        self.library
            .update(cx, |library, _| library.set_setting("show_right", value));
        if value {
            self.right_tab = RightTab::Commands;
        } else {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    /// Çan düğmesi: sağ paneli notlar sekmesinde açar; gecikme varsa onu gösterir.
    fn open_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.show_right {
            self.toggle_right(window, cx);
        }
        self.right_tab = RightTab::Notes;
        if self.library.read(cx).overdue_count() > 0 {
            self.notes
                .update(cx, |notes, cx| notes.show_overdue(window, cx));
        }
        cx.notify();
    }

    /// Sağ panel: üstte Komutlar, Notlar ve Yapay zekâ sekmeleri, altında seçili içerik.
    fn render_right(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.library.read(cx).notes().len();
        let selected = match self.right_tab {
            RightTab::Commands => 0,
            RightTab::Notes => 1,
            RightTab::Ai => 2,
        };
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(
                TabBar::new("right-tabs")
                    .underline()
                    .small()
                    .w_full()
                    .flex_none()
                    .selected_index(selected)
                    .child(Tab::new().flex_1().label(tr!("note.tab_commands")))
                    .child(
                        Tab::new()
                            .flex_1()
                            .label(tr!("note.tab_notes", count = count)),
                    )
                    .child(Tab::new().flex_1().label(tr!("ai.tab")))
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.right_tab = match *ix {
                            0 => RightTab::Commands,
                            1 => RightTab::Notes,
                            _ => RightTab::Ai,
                        };
                        cx.notify();
                    })),
            )
            .child(div().flex_1().min_h_0().child(match self.right_tab {
                RightTab::Commands => self.panel.clone().into_any_element(),
                RightTab::Notes => self.notes.clone().into_any_element(),
                RightTab::Ai => self.ai.clone().into_any_element(),
            }))
    }

    fn zoom(&mut self, size: f32, cx: &mut Context<Self>) {
        settings::save_font_size(size, &self.library, cx);
    }

    // ---- Çizim ----

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let library = self.library.clone();
        let update = update::shared(cx).read(cx).pending().map(str::to_string);
        let overdue = self.library.read(cx).overdue_count();
        let this = cx.weak_entity();
        let notices = notice::button(
            move |id, window, cx| {
                let _ = this.update(cx, |this, cx| this.reveal(id, window, cx));
            },
            cx,
        );
        let bar = TitleBar::new().on_close_window(cx.listener(|this, _, window, cx| {
            if this.may_quit(window, cx) {
                window.remove_window();
            }
        }));
        bar.child(
            h_flex()
                .w_full()
                .pr_2()
                .gap_1()
                .child(
                    Button::new("toggle-left")
                        .icon(if self.show_left {
                            IconName::PanelLeftClose
                        } else {
                            IconName::PanelLeftOpen
                        })
                        .ghost()
                        .small()
                        .tooltip(tr!("session.panel_hint"))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_left(cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_center()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(match (self.selected_session(), self.active_terminal()) {
                            (Some(session), Some(terminal)) => {
                                format!("{} — {}", session.name, terminal.label(cx)).into()
                            }
                            (Some(session), None) => SharedString::from(session.name.clone()),
                            _ => "CmdNemo".into(),
                        }),
                )
                .children(update.map(|version| {
                    Button::new("update")
                        .primary()
                        .xsmall()
                        .label(tr!("update.button", version = version))
                        .tooltip(tr!("update.button_hint"))
                        .on_click(|_, window, cx| about::open(window, cx))
                }))
                .child(
                    Button::new("search-sessions")
                        .icon(Lucide::FolderSearch)
                        .ghost()
                        .small()
                        .tooltip(tr!("find.hint"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.find_everywhere(window, cx)),
                        ),
                )
                .child(
                    Badge::new().count(overdue).color(cx.theme().danger).child(
                        Button::new("notes-bell")
                            .icon(Lucide::Bell)
                            .ghost()
                            .small()
                            .tooltip(if overdue > 0 {
                                tr!("note.overdue_hint", count = overdue)
                            } else {
                                tr!("note.no_overdue")
                            })
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_notes(window, cx)),
                            ),
                    ),
                )
                .child(notices)
                .child(
                    Button::new("specs")
                        .icon(Lucide::Terminal)
                        .ghost()
                        .small()
                        .tooltip(tr!("spec.open_hint"))
                        .on_click({
                            let library = library.clone();
                            move |_, window, cx| spec_editor::open(library.clone(), window, cx)
                        }),
                )
                .child(
                    Button::new("settings")
                        .icon(IconName::Settings)
                        .ghost()
                        .small()
                        .tooltip(tr!("settings.hint"))
                        .on_click(move |_, window, cx| settings::open(library.clone(), window, cx)),
                )
                .child(
                    Button::new("help")
                        .icon(IconName::BookOpen)
                        .ghost()
                        .small()
                        .tooltip(tr!("help.hint"))
                        .on_click(|_, window, cx| help::open(window, cx)),
                )
                .child(
                    Button::new("about")
                        .icon(IconName::Info)
                        .ghost()
                        .small()
                        .tooltip(tr!("about.title"))
                        .on_click(|_, window, cx| about::open(window, cx)),
                )
                .child(
                    Button::new("toggle-right")
                        .icon(if self.show_right {
                            IconName::PanelRightClose
                        } else {
                            IconName::PanelRightOpen
                        })
                        .ghost()
                        .small()
                        .tooltip(tr!("command.panel_hint"))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_right(window, cx))),
                ),
        )
    }
}

/// Bildirimde yazılacak komut satırı; boşlukla başlayan komut gizlidir.
fn shown_command(command: &str) -> Option<String> {
    let line = command.lines().next()?;
    (!command.starts_with(char::is_whitespace)).then(|| line.chars().take(80).collect())
}

/// Bitti ve bekliyor bildirimlerinin türü; her terminalin yenisi öncekinin yerine geçer.
struct Finished;

/// Uzak dosya uyarısının türü; üst üste tıklayınca tek bildirim kalır.
struct RemoteFile;

fn duration(took: Duration) -> SharedString {
    let seconds = took.as_secs_f64().round() as u64;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    if hours > 0 {
        tr!("terminal.hours", hours = hours, minutes = minutes)
    } else if minutes > 0 {
        tr!(
            "terminal.minutes",
            minutes = minutes,
            seconds = seconds % 60
        )
    } else {
        tr!("terminal.seconds", seconds = seconds)
    }
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| "/".into())
}

/// Listede dönerek sonraki ya da önceki kimlik.
fn neighbour(ids: &[i64], current: Option<i64>, forward: bool) -> Option<i64> {
    let count = ids.len();
    let ix = match ids.iter().position(|id| Some(*id) == current) {
        Some(ix) if forward => (ix + 1) % count,
        Some(ix) => (ix + count - 1) % count,
        None => 0,
    };
    ids.get(ix).copied()
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.mark_seen(window);
        if let Some(session) = self.selected.and_then(|id| self.session_mut(id)) {
            session.sync_dividers(cx);
        }
        self.reveal_tab();
        let library = self.library.clone();
        let (show_left, show_right) = (self.show_left, self.show_right);
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::new_session))
            .on_action(cx.listener(Self::new_terminal))
            .on_action(cx.listener(|this, _: &CloseTerminal, window, cx| {
                if let Some(id) = this.active_terminal().map(|t| t.id) {
                    this.close_terminal(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextTerminal, window, cx| {
                this.cycle_terminal(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousTerminal, window, cx| {
                this.cycle_terminal(false, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &NextSession, window, cx| {
                    this.cycle_session(true, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &PreviousSession, window, cx| {
                this.cycle_session(false, window, cx)
            }))
            .on_action(cx.listener(|this, action: &ActivateTerminal, window, cx| {
                // Geçilecek terminal yoksa tuş içeride çalışan programa kalır.
                let id = this
                    .selected_session()
                    .filter(|s| s.open && s.terminals.len() > 1)
                    .and_then(|s| Some(s.terminals.get(action.0)?.id));
                match id {
                    Some(id) => this.show_terminal(id, window, cx),
                    None => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSessions, _, cx| this.toggle_left(cx)))
            .on_action(
                cx.listener(|this, _: &ToggleCommands, window, cx| this.toggle_right(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SearchOutput, window, cx| this.search_active(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.zoom(f32::from(cx.theme().mono_font_size) + 1., cx)
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.zoom(f32::from(cx.theme().mono_font_size) - 1., cx)
            }))
            .on_action(
                cx.listener(|this, _: &ZoomReset, _, cx| this.zoom(theme::DEFAULT_FONT_SIZE, cx)),
            )
            .child(self.render_title_bar(cx))
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("layout")
                        .on_resize(move |state, _, cx| {
                            let sizes = state.read(cx).sizes().clone();
                            library.update(cx, |library, _| {
                                for (ix, shown, key) in
                                    [(0, show_left, "left_width"), (2, show_right, "right_width")]
                                {
                                    if let Some(size) = sizes.get(ix).filter(|_| shown) {
                                        library.set_setting(key, f32::from(*size).round());
                                    }
                                }
                            });
                        })
                        .child(
                            resizable_panel()
                                .visible(show_left)
                                .size(px(self.widths.0))
                                .size_range(px(150.)..px(400.))
                                .fixed()
                                .child(self.render_left(cx)),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(240.)..Pixels::MAX)
                                .child(self.render_center(cx)),
                        )
                        .child(
                            resizable_panel()
                                .visible(show_right)
                                .size(px(self.widths.1))
                                .size_range(px(260.)..px(640.))
                                .fixed()
                                .child(self.render_right(cx)),
                        ),
                ),
            )
    }
}
