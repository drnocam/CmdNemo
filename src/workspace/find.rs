//! Açık oturumlardaki bütün terminallerin çıktısında arama penceresi.

use std::time::Duration;

use gpui_kit::{
    component::{
        ActiveTheme as _, IndexPath, WindowExt as _, h_flex,
        list::{List, ListDelegate, ListItem, ListState},
        v_flex,
    },
    *,
};

use super::Workspace;
use crate::{
    i18n::tr,
    terminal::{FoundLine, Output},
};

/// Yazarken her harfte değil, duraklayınca aranır.
const PAUSE: Duration = Duration::from_millis(120);
/// Bir terminalden gösterilen en çok satır; en yeniler önce gelir.
const LINES: usize = 100;

struct Source {
    terminal: i64,
    name: SharedString,
    output: Output,
}

/// Eşleşme bulunan terminal.
struct Group {
    terminal: i64,
    name: SharedString,
    total: usize,
    lines: Vec<FoundLine>,
}

struct Finder {
    workspace: WeakEntity<Workspace>,
    sources: Vec<Source>,
    query: String,
    groups: Vec<Group>,
    selected: Option<IndexPath>,
}

impl ListDelegate for Finder {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        let query = query.to_string();
        let sources: Vec<_> = self
            .sources
            .iter()
            .map(|s| (s.terminal, s.name.clone(), s.output.clone()))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let wanted = query.clone();
            let groups = cx
                .background_spawn(async move {
                    sources
                        .into_iter()
                        .filter_map(|(terminal, name, output)| {
                            let (total, lines) = output.find(&wanted, LINES);
                            (total > 0).then_some(Group {
                                terminal,
                                name,
                                total,
                                lines,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update_in(cx, |list, window, cx| {
                let first = (!groups.is_empty()).then(IndexPath::default);
                let finder = list.delegate_mut();
                finder.query = query;
                finder.groups = groups;
                list.set_selected_index(first, window, cx);
                cx.notify();
            });
        })
    }

    fn sections_count(&self, _: &App) -> usize {
        self.groups.len().max(1)
    }

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.groups.get(section).map_or(0, |g| g.lines.len())
    }

    fn render_section_header(
        &mut self,
        section: usize,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        let group = self.groups.get(section)?;
        Some(
            h_flex()
                .w_full()
                .px_2()
                .py_1()
                .gap_2()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(div().min_w_0().truncate().child(group.name.clone()))
                .child(
                    div()
                        .flex_none()
                        .child(tr!("find.matches", count = group.total)),
                ),
        )
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let line = self.groups.get(ix.section)?.lines.get(ix.row)?;
        let accent = HighlightStyle {
            color: Some(cx.theme().primary),
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        let marks = line.marks.iter().map(|range| (range.clone(), accent));
        Some(
            ListItem::new(("found-line", ix.section * LINES + ix.row))
                .selected(self.selected == Some(ix))
                .accessibility_label(line.text.clone())
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_sm()
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(StyledText::new(line.text.clone()).with_highlights(marks)),
                ),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(if self.query.is_empty() {
                tr!("find.help")
            } else {
                tr!("terminal.search_none")
            })
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
        cx.notify();
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(ix) = self.selected else { return };
        let Some(group) = self.groups.get(ix.section) else {
            return;
        };
        let Some(line) = group.lines.get(ix.row).cloned() else {
            return;
        };
        let (terminal, query) = (group.terminal, self.query.clone());
        let workspace = self.workspace.clone();
        window.close_dialog(cx);
        // Kapanan pencere odağı geri verir; terminale ondan sonra geçilir.
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |this, cx| {
                this.reveal(terminal, window, cx);
                let live = this.terminal(terminal).and_then(|t| t.live.as_ref());
                if let Some(view) = live.map(|live| live.view.clone()) {
                    view.update(cx, |view, cx| view.search_at(&query, &line, window, cx));
                }
            });
        });
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        window.close_dialog(cx);
    }
}

impl Workspace {
    /// Terminali oturumuyla birlikte öne getirir.
    pub(super) fn reveal(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session_of(id).map(|s| s.id) {
            self.open_session(session, window, cx);
            self.show_terminal(id, window, cx);
        }
    }

    pub(super) fn find_everywhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let mut sources = Vec::new();
        for session in self.sessions.iter().filter(|s| s.open) {
            for (ix, terminal) in session.terminals.iter().enumerate() {
                if let Some(live) = &terminal.live {
                    sources.push(Source {
                        terminal: terminal.id,
                        name: format!("{} · {} {}", session.name, ix + 1, terminal.label(cx))
                            .into(),
                        output: live.view.read(cx).output(),
                    });
                }
            }
        }
        let finder = Finder {
            workspace: cx.weak_entity(),
            sources,
            query: String::new(),
            groups: Vec::new(),
            selected: None,
        };
        let list = cx.new(|cx| ListState::new(finder, window, cx).searchable(true));
        let shown = list.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title(tr!("find.title")).w(px(760.)).child(
                div()
                    .h(px(420.))
                    .child(List::new(&shown).search_placeholder(tr!("terminal.search"))),
            )
        });
        list.update(cx, |list, cx| list.focus(window, cx));
    }
}
