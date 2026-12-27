//! Tek bir konsolun görünümü: çizim, klavye, fare, seçim ve kaydırma.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use alacritty_terminal::{
    event::Event as TermEvent,
    grid::{Dimensions as _, Scroll},
    index::{Column, Direction, Point as GridPoint},
    selection::{Selection, SelectionType},
    term::{TermMode, point_to_viewport, search::RegexSearch, viewport_to_point},
};
use anyhow::Result;
use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _, Theme,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{self, Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    keys::{keystroke_bytes, mouse_report, paste_bytes},
    paint::{self, Frame, Metrics, Span},
    path,
    search::{self, Found, FoundLine, Output, Step},
    session::{GridSize, Session, SessionEvents},
};
use crate::{
    i18n::tr,
    shell::{self, Integration, ShellEvent},
    template, theme,
};

actions!(
    terminal,
    [
        Copy,
        Paste,
        SendTab,
        SendBackTab,
        SendEscape,
        SendEnter,
        ScrollPageUp,
        ScrollPageDown,
        NextField,
        /// Çıktıda aramayı açar; etkin terminal için `Workspace` karşılar.
        SearchOutput,
        CloseSearch
    ]
);

const CONTEXT: &str = "Terminal";
const PADDING: Pixels = px(8.);
/// Arama açıkken yeni çıktı geldiğinde sayının tazelenme aralığı.
const RECOUNT: Duration = Duration::from_millis(300);

/// Yazı tipi, yazı boyu ve hücre boyu. Açılış ve yerleşim aynı ölçüyü kullanır.
fn measure(window: &Window, cx: &App) -> (Font, Pixels, Size<Pixels>) {
    let theme = cx.theme();
    let font_size = theme.mono_font_size;
    let mut font = font(theme.mono_font_family.clone());
    // Bitişik harfler hücre ızgarasını bozar.
    font.features = FontFeatures::disable_ligatures();

    let font_id = window.text_system().resolve_font(&font);
    let scale = window.scale_factor();
    let width = window
        .text_system()
        .em_advance(font_id, font_size)
        .unwrap_or(font_size * 0.6);
    let height = px((f32::from(font_size) * 1.4 * scale).round() / scale);
    (font, font_size, size(width, height))
}

/// Verilen alana sığan ızgara; sınırlar pencere içinde makul kalsın diye kırpılır.
fn grid_size(inner: Size<Pixels>, cell: Size<Pixels>) -> GridSize {
    GridSize {
        columns: ((inner.width / cell.width) as usize).clamp(2, 1000),
        lines: ((inner.height / cell.height) as usize).clamp(1, 500),
        cell_width: f32::from(cell.width).round() as u16,
        cell_height: f32::from(cell.height).round() as u16,
    }
}

pub fn init(cx: &mut App) {
    // Bileşen kitaplığı Tab, Esc ve Enter'ı odak gezintisi için kullanır;
    // konsol odaktayken bu tuşlar kabuğa gitmeli.
    cx.bind_keys([
        KeyBinding::new("tab", SendTab, Some(CONTEXT)),
        KeyBinding::new("shift-tab", SendBackTab, Some(CONTEXT)),
        KeyBinding::new("escape", SendEscape, Some(CONTEXT)),
        KeyBinding::new("enter", SendEnter, Some(CONTEXT)),
        // Menüde son bağlanan kısayol gösterilir.
        KeyBinding::new("ctrl-insert", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-c", Copy, Some(CONTEXT)),
        KeyBinding::new("shift-insert", Paste, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-v", Paste, Some(CONTEXT)),
        KeyBinding::new("shift-pageup", ScrollPageUp, Some(CONTEXT)),
        KeyBinding::new("shift-pagedown", ScrollPageDown, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-space", NextField, Some(CONTEXT)),
        KeyBinding::new("escape", CloseSearch, Some("TerminalSearch")),
        KeyBinding::new("escape", CloseSearch, Some("TerminalSearch > Input")),
        // Terminal alışkanlığıyla basılan tuşlar metin kutularında da çalışsın.
        KeyBinding::new("ctrl-shift-c", input::Copy, Some("Input")),
        KeyBinding::new("ctrl-shift-v", input::Paste, Some("Input")),
    ]);
}

pub enum TerminalEvent {
    /// Başlık, klasör ya da çalışma durumu değişti.
    Changed,
    /// Kullanıcı kabukta bir komut çalıştırdı.
    CommandRun(String),
    /// Komut bitti, kabuk yeniden bekliyor.
    CommandFinished { command: String, took: Duration },
    /// Çalışan program zil çaldı; ajanlar beklerken ya da yanıtı bitirince çalar.
    Bell { command: String },
    /// Çıktıdaki bir resmin menüsünden "Aç" seçildi.
    OpenImage(PathBuf),
    /// Uzak bağlantıdayken bir dosya açılmak istendi.
    RemoteFile,
    /// Kabuk kapandı.
    Exited,
}

/// Açık arama kutusu.
struct Search {
    input: Entity<InputState>,
    /// Boş sorguda yok.
    regex: Option<RegexSearch>,
    found: Found,
    recount: Option<Task<()>>,
    _events: Subscription,
}

/// Çıktıda Ctrl+tıklanabilen şey.
enum Link {
    Url(String),
    /// Menüsü açılacak dosya ya da klasör.
    File(PathBuf),
    /// Uzak makinedeki dosya; açılamaz.
    Remote,
}

/// Ctrl basılıyken imlecin durduğu yer.
struct Hover {
    /// Görünür hücre.
    at: GridPoint<usize>,
    /// Altı çizilecek parçalar; tıklanacak bir şey yoksa boş.
    spans: Vec<Span>,
}

/// Ctrl+tıklanan dosyanın açık menüsü.
struct FileMenu {
    menu: Entity<PopupMenu>,
    position: Point<Pixels>,
    _closed: Subscription,
}

pub struct TerminalView {
    session: Session,
    focus: FocusHandle,
    bounds: Bounds<Pixels>,
    cell: Size<Pixels>,
    cursor_bounds: Option<Bounds<Pixels>>,
    /// Girdi yönteminin henüz kesinleşmemiş metni.
    marked: String,
    selecting: bool,
    /// Fareyi dinleyen programa en son bildirilen hücre ve düğme.
    reported: Option<(u8, usize, usize)>,
    scroll_rest: f32,
    /// Programın OSC ile verdiği başlık.
    title: Option<String>,
    title_at: Instant,
    pub cwd: Option<PathBuf>,
    pub running: Option<String>,
    started: Instant,
    pub last_code: i32,
    /// Doldurulacak alan adları; Enter, Ctrl+C ya da komut başlayınca silinir.
    pending: Vec<String>,
    /// Fare basıldığı görünür hücre; bırakılınca aynıysa tıklama sayılır.
    press: Option<(usize, usize)>,
    search: Option<Search>,
    hover: Option<Hover>,
    file_menu: Option<FileMenu>,
    /// Programa en son bildirilen odak durumu.
    focused: bool,
    _tasks: [Task<()>; 2],
    _focus: [Subscription; 3],
}

/// Programın başlığı, komutun başladığı haberinden bu kadar önce gelebilir.
const TITLE_RACE: Duration = Duration::from_millis(300);

/// "✳ Başlık" biçimindeki başlığın işareti; harf, rakam ve ASCII sayılmaz.
fn leading_mark(title: &str) -> Option<char> {
    let mut chars = title.trim_start().chars();
    let mark = chars.next()?;
    let separate = chars.find(|c| *c != '\u{fe0f}')?.is_whitespace();
    (separate && !mark.is_ascii() && !mark.is_alphanumeric()).then_some(mark)
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TerminalView {
    /// `area`: görünümün dış boyutu (iç boşluk PADDING dahil).
    pub fn spawn(
        integration: Option<&Integration>,
        id: u64,
        cwd: Option<PathBuf>,
        area: Size<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<Self>> {
        let (_, _, cell) = measure(window, cx);
        let inner = size(
            area.width - PADDING - PADDING,
            area.height - PADDING - PADDING,
        );
        let (session, events) =
            Session::spawn(integration, id, cwd.clone(), grid_size(inner, cell))?;
        Ok(cx.new(|cx| Self::new(session, events, cwd, window, cx)))
    }

    fn new(
        session: Session,
        events: SessionEvents,
        cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let SessionEvents { terminal, shell } = events;
        let terminal_task = cx.spawn(async move |this, cx| {
            while let Ok(first) = terminal.recv().await {
                // Yoğun çıktıda biriken olayları tek yeniden çizime indir.
                let mut batch = vec![first];
                while let Ok(next) = terminal.try_recv() {
                    batch.push(next);
                }
                let alive = this.update(cx, |this, cx| {
                    for event in batch {
                        this.handle_event(event, cx);
                    }
                    this.schedule_recount(cx);
                    // Altı çizili metin kaymış olabilir.
                    this.hover = None;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let shell_task = cx.spawn(async move |this, cx| {
            while let Ok(event) = shell.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match event {
                        ShellEvent::Started(command) => {
                            this.pending.clear();
                            // Kabuğun istemde verdiği başlık komuta ait değildir. İki
                            // kanalın sırası belirsiz: yeni gelen başlık programındır.
                            if this.title_at.elapsed() > TITLE_RACE {
                                this.title = None;
                            }
                            this.running = Some(command.clone());
                            this.started = Instant::now();
                            cx.emit(TerminalEvent::CommandRun(command));
                        }
                        ShellEvent::Prompt { code, cwd } => {
                            this.title = None;
                            this.last_code = code;
                            this.cwd = Some(cwd);
                            if let Some(command) = this.running.take() {
                                let took = this.started.elapsed();
                                cx.emit(TerminalEvent::CommandFinished { command, took });
                            }
                        }
                    }
                    cx.emit(TerminalEvent::Changed);
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let focus = cx.focus_handle();
        let focus_events = [
            cx.on_focus(&focus, window, |this, window, _| this.report_focus(window)),
            cx.on_blur(&focus, window, |this, window, _| this.report_focus(window)),
            cx.observe_window_activation(window, |this, window, _| this.report_focus(window)),
        ];
        Self {
            session,
            focus,
            bounds: Bounds::default(),
            cell: size(px(8.), px(18.)),
            cursor_bounds: None,
            marked: String::new(),
            selecting: false,
            reported: None,
            scroll_rest: 0.,
            title: None,
            title_at: Instant::now(),
            cwd,
            running: None,
            started: Instant::now(),
            last_code: 0,
            pending: Vec::new(),
            press: None,
            search: None,
            hover: None,
            file_menu: None,
            focused: false,
            _tasks: [terminal_task, shell_task],
            _focus: focus_events,
        }
    }

    /// Odağı izlemek isteyen programa (mod 1004) değişimi bildirir. Ajanlar
    /// kullanıcının başka yerde olduğunu bundan anlar.
    fn report_focus(&mut self, window: &Window) {
        let focused = window.is_window_active() && self.focus.is_focused(window);
        if focused == self.focused {
            return;
        }
        self.focused = focused;
        if self
            .session
            .term
            .lock()
            .mode()
            .contains(TermMode::FOCUS_IN_OUT)
        {
            let report: &[u8] = if focused { b"\x1b[I" } else { b"\x1b[O" };
            self.session.write(report.to_vec());
        }
    }

    /// Şu anki komut ne kadardır çalışıyor?
    pub fn running_for(&self) -> Option<Duration> {
        self.running.as_ref().map(|_| self.started.elapsed())
    }

    /// Çalışan programın başlığının başındaki durum işareti. Claude gibi
    /// ajanlar çalışırken ve beklerken bunu değiştirir.
    pub fn title_mark(&self) -> Option<char> {
        self.running.as_ref()?;
        leading_mark(self.title.as_deref()?)
    }

    /// Sekmede gösterilecek ad: programın başlığı, çalışan komut ya da klasör.
    pub fn label(&self) -> SharedString {
        if self.running.is_some()
            && let Some(title) = self.title.as_deref().map(str::trim)
            && !title.is_empty()
        {
            return title.to_string().into();
        }
        if let Some(command) = &self.running {
            let line = command.lines().next().unwrap_or_default();
            return line.trim().to_string().into();
        }
        if !self.session.reports_commands()
            && let Some(title) = &self.title
        {
            return title.clone().into();
        }
        match &self.cwd {
            Some(cwd) if Some(cwd) == dirs::home_dir().as_ref() => "~".into(),
            Some(cwd) => cwd
                .file_name()
                .map_or("/".into(), |name| name.to_string_lossy().into_owned())
                .into(),
            None => tr!("terminal.fallback_name"),
        }
    }

    pub fn reports_commands(&self) -> bool {
        self.session.reports_commands()
    }

    /// Metni kabuğa yapıştırır; `run` ise Enter'a basılmış gibi çalıştırır.
    pub fn send_command(&mut self, text: &str, run: bool, cx: &mut Context<Self>) {
        let text = text.trim_end();
        // Alan içeren komut, doldurulana kadar çalıştırılmaz.
        let fields = template::has_fields(text);
        let mut bytes = paste_bytes(text, self.mode().contains(TermMode::BRACKETED_PASTE));
        if run && !fields {
            bytes.push(b'\r');
        }
        self.input(bytes, cx);
        self.pending = template::names(text);
    }

    /// Kabuk istemde mi bekliyor? Çalışanı bildirmeyen kabukta bilinemez: `false`.
    pub fn at_prompt(&self) -> bool {
        self.reports_commands() && self.running.is_none()
    }

    /// Şifreyi panoya uğramadan yapıştırır; `enter` ise ardından Enter'a basar.
    pub fn paste_secret(&mut self, text: &str, enter: bool, cx: &mut Context<Self>) {
        let mut bytes = paste_bytes(text, self.mode().contains(TermMode::BRACKETED_PASTE));
        if enter {
            bytes.push(b'\r');
        }
        self.input(bytes, cx);
    }

    /// İstemde bekleyen kabuğu klasöre götürür. Yol güvenle yazılamıyorsa `false`.
    pub fn change_dir(&mut self, dir: &Path, cx: &mut Context<Self>) -> bool {
        let Some(command) = shell::cd_command(dir) else {
            return false;
        };
        // Ctrl+E, Ctrl+U: yarım yazılmış satır komuta karışmasın.
        let mut bytes = b"\x05\x15".to_vec();
        bytes.extend(paste_bytes(
            &command,
            self.mode().contains(TermMode::BRACKETED_PASTE),
        ));
        bytes.push(b'\r');
        self.pending.clear();
        self.input(bytes, cx);
        true
    }

    /// Boştaki terminalin eski çıktısını bırakır (bkz. `Session::trim`).
    pub fn trim_history(&mut self) {
        if self.running.is_none() {
            self.session.trim();
        }
    }

    fn mode(&self) -> TermMode {
        *self.session.term.lock().mode()
    }

    /// Kullanıcı girdisi: seçimi kaldırır ve en alta iner.
    fn input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        // Enter ve Ctrl+C komutu kabuğa bırakır; vurgu artık geçersiz.
        if matches!(bytes.as_slice(), b"\r" | b"\x03") {
            self.pending.clear();
        }
        {
            let mut term = self.session.term.lock();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        self.session.write(bytes);
        cx.notify();
    }

    fn handle_event(&mut self, event: TermEvent, cx: &mut Context<Self>) {
        match event {
            TermEvent::PtyWrite(text) => self.session.write(text.into_bytes()),
            TermEvent::Title(title) => {
                self.title = Some(title);
                self.title_at = Instant::now();
                cx.emit(TerminalEvent::Changed);
            }
            TermEvent::ResetTitle => {
                self.title = None;
                cx.emit(TerminalEvent::Changed);
            }
            TermEvent::ClipboardStore(_, text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            TermEvent::ColorRequest(index, format) => {
                let color = self.session.term.lock().colors()[index]
                    .unwrap_or_else(|| theme::palette(cx).query(index));
                self.session.write(format(color).into_bytes());
            }
            TermEvent::TextAreaSizeRequest(format) => {
                let reply = format(self.session.size.into());
                self.session.write(reply.into_bytes());
            }
            // İstemdeki zil kabuğundur (ör. sonuçsuz Tab); yalnız programınki bildirilir.
            TermEvent::Bell => {
                if let Some(command) = self.running.clone() {
                    cx.emit(TerminalEvent::Bell { command });
                }
            }
            TermEvent::Exit => cx.emit(TerminalEvent::Exited),
            _ => {}
        }
    }

    // ---- Klavye ----

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Girdi yöntemi metin oluştururken tuşlar ona aittir.
        if !self.marked.is_empty() {
            return;
        }
        if let Some(bytes) = keystroke_bytes(&event.keystroke, self.mode()) {
            self.input(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.session.term.lock().selection_to_string();
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_text(&text, cx);
        }
    }

    fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let bracketed = self.mode().contains(TermMode::BRACKETED_PASTE);
        self.input(paste_bytes(text, bracketed), cx);
    }

    /// İmlecin satırındaki alanı (`at` verilmişse o hücredeki, yoksa imlecten
    /// sonraki ilk alanı) silip imleci oraya getiren bayt dizisi.
    fn field_edit(&self, at: Option<(usize, usize)>) -> Option<Vec<u8>> {
        if self.pending.is_empty() {
            return None;
        }
        let term = self.session.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let (offset, cursor_point) = {
            let content = term.renderable_content();
            (content.display_offset, content.cursor.point)
        };
        let cursor = point_to_viewport(offset, cursor_point)?;
        let lines = paint::logical_lines(&paint::visible_rows(&term));
        let (index, cursor_char) = paint::cursor_in(&lines, cursor.line, cursor.column.0)?;
        let line = &lines[index];
        let fields = paint::field_ranges(line, &self.pending);
        let field = match at {
            Some((row, col)) => {
                let hit = line
                    .cells
                    .iter()
                    .position(|c| c.row == row && c.col <= col && col < c.col + c.width)?;
                fields.into_iter().find(|f| f.contains(&hit))?
            }
            None => fields
                .iter()
                .find(|f| f.start >= cursor_char)
                .or(fields.first())
                .cloned()?,
        };
        let app_cursor = term.mode().contains(TermMode::APP_CURSOR);
        Some(paint::field_erase_bytes(cursor_char, &field, app_cursor))
    }

    fn next_field(&mut self, cx: &mut Context<Self>) {
        if let Some(bytes) = self.field_edit(None) {
            self.input(bytes, cx);
        }
    }

    /// Vurgulu alanların adları (ekranda görünenler) ve ipucunun üstte mi olacağı.
    fn field_hint(&self) -> Option<(String, bool)> {
        if self.pending.is_empty() {
            return None;
        }
        let term = self.session.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let cursor = {
            let content = term.renderable_content();
            point_to_viewport(content.display_offset, content.cursor.point)
        };
        let lines = paint::logical_lines(&paint::visible_rows(&term));
        let visible: Vec<&str> = self
            .pending
            .iter()
            .filter(|name| {
                lines
                    .iter()
                    .any(|l| !paint::field_ranges(l, std::slice::from_ref(*name)).is_empty())
            })
            .map(String::as_str)
            .collect();
        if visible.is_empty() {
            return None;
        }
        // İmleç alttaki iki satırdaysa ipucu üstte kalsın ki komut örtülmesin.
        let top = cursor.is_some_and(|p| p.line + 2 >= term.screen_lines());
        Some((visible.join(", "), top))
    }

    fn scroll_page(&mut self, scroll: Scroll, cx: &mut Context<Self>) {
        self.session.term.lock().scroll_display(scroll);
        self.hover = None;
        cx.notify();
    }

    // ---- Arama ----

    /// Klavye bu terminalde ya da arama kutusunda.
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window)
            || self
                .search
                .as_ref()
                .is_some_and(|search| search.input.focus_handle(cx).is_focused(window))
    }

    pub fn output(&self) -> Output {
        Output(self.session.term.clone())
    }

    /// Arama kutusunu bu sorguyla açar ve bulunan satıra gider.
    pub fn search_at(
        &mut self,
        query: &str,
        line: &FoundLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search(window, cx);
        if let Some(search) = &self.search {
            let query = query.to_string();
            search
                .input
                .update(cx, |input, cx| input.set_value(query, window, cx));
        }
        search::mark(&mut self.session.term.lock(), line);
        self.set_query(query, cx);
    }

    /// Arama kutusunu açar; tek satırlık seçim varsa onu arar.
    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            search.input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
            return;
        }
        let selected = self.session.term.lock().selection_to_string();
        let query = selected
            .map(|text| text.trim().to_string())
            .filter(|text| !text.contains('\n') && text.chars().count() <= 200)
            .unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("terminal.search"))
                .default_value(query.clone())
        });
        let events = cx.subscribe(&input, |this, input, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                let query = input.read(cx).value();
                this.set_query(&query, cx);
            }
            InputEvent::PressEnter { shift, .. } => {
                this.find(if *shift { Step::Newer } else { Step::Older }, cx)
            }
            _ => {}
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.search = Some(Search {
            input,
            regex: None,
            found: Found::default(),
            recount: None,
            _events: events,
        });
        self.set_query(&query, cx);
    }

    fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            search.regex = search::compile(query);
            search.found = Found::default();
        }
        self.find(Step::Nearest, cx);
    }

    fn find(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search
            && let Some(regex) = &mut search.regex
        {
            search.found = search::go(&mut self.session.term.lock(), regex, step);
        }
        cx.notify();
    }

    /// Eşleşme seçili kalır, klavye terminale döner.
    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Yoğun çıktıda her olayda değil, aralıklarla yeniden sayar.
    fn schedule_recount(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        if search.regex.is_none() || search.recount.is_some() {
            return;
        }
        search.recount = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RECOUNT).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(search) = &mut this.search {
                    search.recount = None;
                    if let Some(regex) = &mut search.regex {
                        search.found = search::count(&this.session.term.lock(), regex);
                    }
                    cx.notify();
                }
            });
        }));
    }

    fn render_search(&self, search: &Search, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let Found { total, current } = search.found;
        let count = match current {
            _ if search.regex.is_none() => SharedString::default(),
            _ if total == 0 => tr!("terminal.search_none"),
            Some(ix) => format!("{}/{total}", ix + 1).into(),
            None => total.to_string().into(),
        };
        let step = |id: &'static str, icon: IconName, hint: SharedString, step: Step| {
            Button::new(id)
                .icon(icon)
                .ghost()
                .xsmall()
                .tooltip(hint)
                .on_click(cx.listener(move |this, _, _, cx| this.find(step, cx)))
        };
        h_flex()
            .id("terminal-search")
            .key_context("TerminalSearch")
            .on_action(
                cx.listener(|this, _: &CloseSearch, window, cx| this.close_search(window, cx)),
            )
            .absolute()
            .top_1()
            .right_2()
            .w(px(320.))
            .max_w_full()
            .occlude()
            .p_1()
            .gap_1()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_md()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&search.input).small()),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(count),
            )
            .child(step(
                "search-older",
                IconName::ChevronUp,
                tr!("terminal.search_older"),
                Step::Older,
            ))
            .child(step(
                "search-newer",
                IconName::ChevronDown,
                tr!("terminal.search_newer"),
                Step::Newer,
            ))
            .child(
                Button::new("search-close")
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .tooltip(tr!("terminal.search_close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx))),
            )
    }

    // ---- Fare ----

    /// Penceredeki konumun görünür hücresi ve hücrenin hangi yarısı olduğu.
    fn cell_at(&self, position: Point<Pixels>) -> (GridPoint<usize>, Direction) {
        let x = ((position.x - self.bounds.left()) / self.cell.width).max(0.);
        let y = ((position.y - self.bounds.top()) / self.cell.height).max(0.);
        let column = (x as usize).min(self.session.size.columns - 1);
        let line = (y as usize).min(self.session.size.lines - 1);
        let side = if x - column as f32 > 0.5 {
            Direction::Right
        } else {
            Direction::Left
        };
        (GridPoint::new(line, Column(column)), side)
    }

    /// Fareyi dinleyen programa (vim, htop…) olayı iletir. Shift basılıyken
    /// olay programa gitmez, metin seçilebilir.
    fn report_mouse(
        &mut self,
        button: u8,
        pressed: bool,
        position: Point<Pixels>,
        mods: Modifiers,
    ) -> bool {
        let mode = self.mode();
        if mods.shift || !mode.intersects(TermMode::MOUSE_MODE) {
            return false;
        }
        let (cell, _) = self.cell_at(position);
        if let Some(bytes) = mouse_report(button, pressed, cell.column.0, cell.line, mods, mode) {
            self.session.write(bytes);
        }
        true
    }

    /// Hücreye Ctrl+tıklanınca açılacak şey ve altı çizilecek yeri. `clicked`
    /// değilse yalnız gerçekten açılacak olan döner.
    fn link_at(&self, cell: GridPoint<usize>, clicked: bool) -> Option<(Link, Vec<Span>)> {
        let term = self.session.term.lock();
        let at = viewport_to_point(term.grid().display_offset(), cell);
        let url = paint::url_at(&term, at);
        // Web adresi dosya yolu olarak aranmaz.
        let url = match url {
            Some((url, cells)) if !url.starts_with("file:") => {
                return Some((Link::Url(url), path::spans(&term, &cells)));
            }
            url => url,
        };
        let found = path::path_at(&term, at, self.cwd.as_deref());
        let named = url.is_some() || clicked && path::names_file(&term, at);
        // Uzaktaki yol burada aranırsa aynı adlı başka bir dosya açılabilir.
        if (named || found.is_some()) && self.session.is_remote() {
            // Fareyi dinleyen uzak program (vim…) tıklamayı kendisi alır.
            let notify = clicked && named && !term.mode().intersects(TermMode::MOUSE_MODE);
            return notify.then_some((Link::Remote, Vec::new()));
        }
        let (link, cells) = match (found, url) {
            (Some((path, cells)), _) => (Link::File(path), cells),
            (_, Some((url, cells))) => (Link::Url(url), cells),
            _ => return None,
        };
        Some((link, path::spans(&term, &cells)))
    }

    /// Hücredeki adresi açar, dosyanın menüsünü gösterir; ikisi de yoksa `false`.
    fn follow(
        &mut self,
        cell: GridPoint<usize>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((link, spans)) = self.link_at(cell, true) else {
            return false;
        };
        match link {
            Link::Url(url) => cx.open_url(&url),
            Link::File(path) => {
                self.hover = Some(Hover { at: cell, spans });
                // Menü satırın altında açılır, tıklanan yolu örtmez.
                let below = self.bounds.top() + self.cell.height * (cell.line + 1) as f32;
                let position = point(position.x, below);
                // Tıklama odağı terminale verir; menü odağı ondan sonra almalı.
                cx.defer_in(window, move |this, window, cx| {
                    this.open_file_menu(path, position, window, cx)
                });
            }
            Link::Remote => cx.emit(TerminalEvent::RemoteFile),
        }
        true
    }

    fn open_file_menu(
        &mut self,
        path: PathBuf,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let focus = self.focus.clone();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let menu = menu.action_context(focus);
            let system = path.clone();
            // Klasörün üst klasörü değil, kendisi açılır.
            if path.is_dir() {
                return menu.item(
                    PopupMenuItem::new(tr!("image.folder"))
                        .on_click(move |_, _, cx| cx.open_with_system(&system)),
                );
            }
            let menu = if path::is_image(&path) {
                let image = path.clone();
                menu.item(PopupMenuItem::new(tr!("terminal.file_open")).on_click(
                    move |_, _, cx| {
                        let _ = this.update(cx, |_, cx| {
                            cx.emit(TerminalEvent::OpenImage(image.clone()));
                        });
                    },
                ))
                .item(
                    PopupMenuItem::new(tr!("image.system"))
                        .on_click(move |_, _, cx| cx.open_with_system(&system)),
                )
            } else {
                menu.item(
                    PopupMenuItem::new(tr!("terminal.file_open"))
                        .on_click(move |_, _, cx| cx.open_with_system(&system)),
                )
            };
            menu.item(
                PopupMenuItem::new(tr!("image.folder"))
                    .on_click(move |_, _, cx| cx.reveal_path(&path)),
            )
        });
        window.focus(&menu.focus_handle(cx), cx);
        let closed = cx.subscribe(&menu, |this, menu, _: &DismissEvent, cx| {
            if this
                .file_menu
                .as_ref()
                .is_some_and(|open| open.menu == menu)
            {
                this.file_menu = None;
                this.hover = None;
                cx.notify();
            }
        });
        self.file_menu = Some(FileMenu {
            menu,
            position,
            _closed: closed,
        });
        cx.notify();
    }

    /// Ctrl basılıyken imlecin altındaki bağlantıyı belirler. Disk yalnız hücre
    /// ya da tuş değişince sorulur.
    fn update_hover(
        &mut self,
        position: Point<Pixels>,
        mods: Modifiers,
        inside: bool,
        cx: &mut Context<Self>,
    ) {
        // Menü açıkken ait olduğu yolun altı çizili kalır.
        if self.file_menu.is_some() {
            return;
        }
        let at = (mods.control && !mods.shift && inside && !self.selecting)
            .then(|| self.cell_at(position).0);
        if self.hover.as_ref().map(|hover| hover.at) == at {
            return;
        }
        self.hover = at.map(|cell| Hover {
            at: cell,
            spans: self
                .link_at(cell, false)
                .map_or_else(Vec::new, |(_, spans)| spans),
        });
        cx.notify();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        let (cell, side) = self.cell_at(event.position);
        if event.button == MouseButton::Left
            && event.modifiers.control
            // Shift+tık her durumda seçimi uzatır.
            && !event.modifiers.shift
            && self.follow(cell, event.position, window, cx)
        {
            return;
        }
        if self.report_mouse(button, true, event.position, event.modifiers) {
            self.reported = Some((button, cell.column.0, cell.line));
            // Sağ tık programa gitti; menü açılmasın.
            cx.stop_propagation();
            return;
        }
        match event.button {
            MouseButton::Left => {
                let kind = match event.click_count {
                    2 => SelectionType::Semantic,
                    3 => SelectionType::Lines,
                    _ => SelectionType::Simple,
                };
                let mut term = self.session.term.lock();
                let at = viewport_to_point(term.grid().display_offset(), cell);
                match (&mut term.selection, event.modifiers.shift) {
                    (Some(selection), true) => selection.update(at, side),
                    (selection, _) => *selection = Some(Selection::new(kind, at, side)),
                }
                drop(term);
                self.selecting = true;
                self.press = Some((cell.line, cell.column.0));
            }
            #[cfg(target_os = "linux")]
            MouseButton::Middle => {
                if let Some(text) = cx.read_from_primary().and_then(|item| item.text()) {
                    self.paste_text(&text, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let inside = self.bounds.contains(&event.position);
        self.update_hover(event.position, event.modifiers, inside, cx);
        let (cell, side) = self.cell_at(event.position);
        if self.selecting {
            // Düğme pencere dışında bırakılmış olabilir.
            if event.pressed_button != Some(MouseButton::Left) {
                self.selecting = false;
                return;
            }
            let mut term = self.session.term.lock();
            if event.position.y < self.bounds.top() {
                term.scroll_display(Scroll::Delta(1));
            } else if event.position.y > self.bounds.bottom() {
                term.scroll_display(Scroll::Delta(-1));
            }
            let at = viewport_to_point(term.grid().display_offset(), cell);
            if let Some(selection) = &mut term.selection {
                selection.update(at, side);
            }
            drop(term);
            cx.notify();
            return;
        }
        let mode = self.mode();
        let button = match self.reported {
            Some((button, ..))
                if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) =>
            {
                button
            }
            None if mode.contains(TermMode::MOUSE_MOTION)
                && self.bounds.contains(&event.position) =>
            {
                3
            }
            _ => return,
        };
        let now = (button, cell.column.0, cell.line);
        if self.reported != Some(now)
            && self.report_mouse(32 + button, true, event.position, event.modifiers)
            && button != 3
        {
            self.reported = Some(now);
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let press = self.press.take();
        if let Some((button, ..)) = self.reported.take() {
            self.report_mouse(button, false, event.position, event.modifiers);
            return;
        }
        if !std::mem::take(&mut self.selecting) {
            return;
        }
        // Sürüklenmeden aynı hücrede bırakıldıysa tıklama: vurgulu alana git.
        let (cell, _) = self.cell_at(event.position);
        let at = (cell.line, cell.column.0);
        if press == Some(at)
            && let Some(bytes) = self.field_edit(Some(at))
        {
            self.input(bytes, cx);
            return;
        }
        let mut term = self.session.term.lock();
        let text = term.selection_to_string().filter(|text| !text.is_empty());
        if text.is_none() {
            term.selection = None;
        }
        drop(term);
        #[cfg(target_os = "linux")]
        if let Some(text) = text {
            cx.write_to_primary(ClipboardItem::new_string(text));
        }
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(self.cell.height).y / self.cell.height;
        self.scroll_rest += delta;
        let lines = self.scroll_rest.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_rest -= lines as f32;
        self.hover = None;
        let mode = self.mode();
        let button = if lines > 0 { 64 } else { 65 };
        if !event.modifiers.shift && mode.intersects(TermMode::MOUSE_MODE) {
            for _ in 0..lines.abs() {
                self.report_mouse(button, true, event.position, event.modifiers);
            }
        } else if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
            // less gibi programlar: tekerleği ok tuşlarına çevir.
            let key: &[u8] = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            self.session
                .write(key.repeat(lines.unsigned_abs() as usize));
        } else {
            self.session
                .term
                .lock()
                .scroll_display(Scroll::Delta(lines));
        }
        cx.stop_propagation();
        cx.notify();
    }

    // ---- Çizim ----

    fn layout(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        let palette = theme::palette(cx).clone();
        let (font, font_size, cell) = measure(window, cx);
        self.cell = cell;
        self.bounds = bounds;
        self.session.resize(grid_size(bounds.size, cell));

        let term = self.session.term.lock();
        let spans = paint::highlights(&term, &self.pending);
        let regex = self.search.as_mut().and_then(|s| s.regex.as_mut());
        let found = regex.map_or_else(Vec::new, |regex| search::visible(&term, regex));
        let metrics = Metrics {
            origin: bounds.origin,
            cell: self.cell,
            font: &font,
            font_size,
            focused: self.focus.is_focused(window) && window.is_window_active(),
            spans: &spans,
            found: &found,
            links: self.hover.as_ref().map_or(&[], |hover| &hover.spans),
        };
        let frame = paint::layout(&term, &palette, &metrics, window);
        drop(term);
        self.cursor_bounds = frame.cursor_bounds;
        frame
    }

    /// Geri kaydırılmışken konumu gösteren ince çubuk: (üst, boy), 0..1.
    fn scroll_thumb(&self) -> Option<(f32, f32)> {
        let term = self.session.term.lock();
        let offset = term.grid().display_offset();
        if offset == 0 {
            return None;
        }
        let history = term.grid().history_size() as f32;
        let total = history + term.screen_lines() as f32;
        let length = (term.screen_lines() as f32 / total).max(0.04);
        Some(((history - offset as f32) / history * (1. - length), length))
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let paint_view = view.clone();
        let focus = self.focus.clone();
        let theme: &Theme = cx.theme();
        let palette = theme::palette(cx);
        let background = palette.background;
        let thumb_color = palette.foreground.opacity(0.35);
        let menu_view = view.clone();
        let hint = self.field_hint();
        let marked = (!self.marked.is_empty())
            .then_some(self.cursor_bounds)
            .flatten()
            .map(|cursor| (cursor, self.marked.clone(), theme.mono_font_family.clone()));

        let terminal = div()
            .id("terminal")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(background)
            .map(|el| match &self.hover {
                Some(hover) if !hover.spans.is_empty() => el.cursor_pointer(),
                _ => el.cursor_text(),
            })
            .p(PADDING)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    let position = window.mouse_position();
                    let inside = this.bounds.contains(&position);
                    this.update_hover(position, event.modifiers, inside, cx);
                }),
            )
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|this, _: &SendTab, _, cx| this.input(b"\t".to_vec(), cx)))
            .on_action(
                cx.listener(|this, _: &SendBackTab, _, cx| this.input(b"\x1b[Z".to_vec(), cx)),
            )
            .on_action(cx.listener(|this, _: &SendEscape, _, cx| this.input(b"\x1b".to_vec(), cx)))
            .on_action(cx.listener(|this, _: &SendEnter, _, cx| this.input(b"\r".to_vec(), cx)))
            .on_action(
                cx.listener(|this, _: &ScrollPageUp, _, cx| this.scroll_page(Scroll::PageUp, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ScrollPageDown, _, cx| {
                    this.scroll_page(Scroll::PageDown, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &NextField, _, cx| this.next_field(cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        view.update(cx, |this, cx| this.layout(bounds, window, cx))
                    },
                    move |bounds, frame, window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, paint_view.clone()),
                            cx,
                        );
                        // Sürükleme konsolun dışına taşsa da sürsün.
                        let moving = paint_view.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                moving.update(cx, |this, cx| this.on_mouse_move(event, window, cx));
                            }
                        });
                        let releasing = paint_view.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                releasing
                                    .update(cx, |this, cx| this.on_mouse_up(event, window, cx));
                            }
                        });
                        let line_height = paint_view.read(cx).cell.height;
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            frame.paint(line_height, window, cx)
                        });
                    },
                )
                .size_full(),
            )
            .when_some(self.scroll_thumb(), |el, (top, length)| {
                el.child(
                    div()
                        .absolute()
                        .right(px(2.))
                        .top(relative(top))
                        .h(relative(length))
                        .w(px(4.))
                        .rounded_full()
                        .bg(thumb_color),
                )
            })
            .when_some(hint, |el, (names, top)| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .when(top, |d| d.top_0().border_b_1())
                        .when(!top, |d| d.bottom_0().border_t_1())
                        .occlude()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .bg(cx.theme().popover)
                        .text_color(cx.theme().popover_foreground)
                        .border_color(cx.theme().border)
                        .child(tr!("terminal.fill_hint", names = names)),
                )
            })
            .when_some(marked, |el, (cursor, text, font)| {
                el.child(deferred(
                    anchored().position(cursor.origin).child(
                        div()
                            .h(cursor.size.height)
                            .bg(cx.theme().popover)
                            .text_color(cx.theme().popover_foreground)
                            .font_family(font)
                            .text_size(cx.theme().mono_font_size)
                            .underline()
                            .child(text),
                    ),
                ))
            })
            .context_menu(move |menu, _, cx| {
                let this = menu_view.read(cx);
                let selected = {
                    let term = this.session.term.lock();
                    term.selection_to_string().is_some_and(|s| !s.is_empty())
                };
                menu.action_context(this.focus.clone())
                    .menu_with_enable(tr!("terminal.copy"), Box::new(Copy), selected)
                    .menu(tr!("terminal.paste"), Box::new(Paste))
                    .menu(tr!("terminal.search_menu"), Box::new(SearchOutput))
            });
        let search = self
            .search
            .as_ref()
            .map(|search| self.render_search(search, cx).into_any_element());
        let file_menu = self.file_menu.as_ref().map(|open| {
            deferred(
                anchored()
                    .position(open.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(open.menu.clone()),
            )
            .with_priority(1)
        });
        // Kutu konsolun içinde olsaydı yazılanlar kabuğa da giderdi.
        div()
            .relative()
            .size_full()
            .child(terminal)
            .children(search)
            .children(file_menu)
    }
}

/// Yazılan metin ve girdi yöntemi (ölü tuşlar, AltGr, IME) buradan gelir.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        self.input(text.as_bytes().to_vec(), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = text.to_string();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn leading_mark_is_only_a_separate_symbol() {
        use super::leading_mark;
        assert_eq!(leading_mark("✳ Claude Code"), Some('✳'));
        assert_eq!(leading_mark("⠐ Testleri düzelt"), Some('⠐'));
        assert_eq!(leading_mark("✳\u{fe0f} Claude"), Some('✳'));
        for title in ["", "✳", "vim a.rs", "~ ev", "Ş ev", "⠐ek"] {
            assert_eq!(leading_mark(title), None, "{title}");
        }
    }
}
