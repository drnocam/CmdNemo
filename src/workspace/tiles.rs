//! Orta alan: oturumun terminal sekmeleri ve döşemesi.

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
        popover::Popover,
        resizable::{h_resizable, resizable_panel, v_resizable},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    NewSession, NewTerminal, Target, Workspace,
    model::{Session, TabKey, Terminal, short_path},
};
use crate::{i18n::tr, layout};

/// Sürüklenen terminal; aynı zamanda imlecin yanındaki etiket.
#[derive(Clone)]
pub(super) struct Dragged {
    pub id: i64,
    label: SharedString,
    /// Sürükleme başlarken sıradaki yeri.
    rank: usize,
}

/// Sürüklenen bölünmüş sekme; yalnız sekme çubuğuna bırakılır.
#[derive(Clone)]
struct DraggedSplit {
    label: SharedString,
    rank: usize,
}

pub(super) fn drag_label(label: &SharedString, cx: &App) -> Div {
    div()
        .px_2()
        .py_1()
        .rounded(cx.theme().radius)
        .bg(cx.theme().popover)
        .text_color(cx.theme().popover_foreground)
        .border_1()
        .border_color(cx.theme().primary)
        .text_sm()
        .child(label.clone())
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_label(&self.label, cx)
    }
}

impl Render for DraggedSplit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_label(&self.label, cx)
    }
}

/// Sekmenin bırakılacağı kenarı çizer. Kalınlık iç boşluktan (`pl_2`, `pr_1`)
/// düşülür, sekme kıpırdamaz.
fn drop_edge(style: StyleRefinement, forward: bool, color: Hsla) -> StyleRefinement {
    if forward {
        style.border_r_2().pr(px(2.))
    } else {
        style.border_l_2().pl(px(6.))
    }
    .border_color(color)
}

/// Bakılmadan biten komutun noktası; hata verdiyse kırmızı, program zil
/// çalıp bekliyorsa sarıdır.
pub(super) fn unseen_dot<'a>(
    terminals: impl IntoIterator<Item = &'a Terminal>,
    cx: &App,
) -> Option<Div> {
    let unseen: Vec<_> = terminals.into_iter().filter(|t| t.unseen).collect();
    if unseen.is_empty() {
        return None;
    }
    let color = if unseen.iter().any(|t| t.waiting) {
        cx.theme().warning
    } else if unseen.iter().any(|t| t.failed(cx)) {
        cx.theme().danger
    } else {
        cx.theme().success
    };
    Some(div().flex_none().size_2().rounded_full().bg(color))
}

/// Klasör, son komut ve bakılmadan bittiyse sonucu.
fn terminal_hint(terminal: &Terminal, cx: &App) -> String {
    let mut folder = short_path(&terminal.cwd);
    if terminal.unseen {
        let done = if terminal.waiting {
            tr!("terminal.waiting")
        } else if terminal.failed(cx) {
            tr!("terminal.failed")
        } else {
            tr!("terminal.finished")
        };
        folder = format!("{done}\n{folder}");
    }
    let Some(line) = terminal.last_command.lines().next() else {
        return folder;
    };
    let line: String = line.chars().take(80).collect();
    format!("{folder}\n{}", tr!("terminal.last_command", line = line))
}

/// Sekmenin ve göz başlığının sağ tık menüsü.
fn terminal_menu(menu: PopupMenu, this: &Entity<Workspace>, id: i64, tiled: bool) -> PopupMenu {
    let (rename, detach, close) = (this.clone(), this.clone(), this.clone());
    menu.item(
        PopupMenuItem::new(tr!("common.rename")).on_click(move |_, window, cx| {
            rename.update(cx, |this, cx| this.rename(Target::Terminal(id), window, cx))
        }),
    )
    .when(tiled, |menu| {
        menu.item(
            PopupMenuItem::new(tr!("terminal.detach")).on_click(move |_, window, cx| {
                detach.update(cx, |this, cx| this.detach_terminal(id, window, cx))
            }),
        )
    })
    .item(
        PopupMenuItem::new(tr!("terminal.close")).on_click(move |_, window, cx| {
            close.update(cx, |this, cx| this.close_terminal(id, window, cx))
        }),
    )
}

impl Workspace {
    /// Klasör, sekmelere döndürme (yalnız gözde) ve kapatma düğmeleri.
    fn terminal_buttons(id: i64, tiled: bool, cx: &mut Context<Self>) -> Div {
        h_flex()
            .flex_none()
            .child(
                Button::new("folder")
                    .icon(IconName::Folder)
                    .ghost()
                    .xsmall()
                    .tooltip(tr!("terminal.folder_hint"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.pick_folder(id, window, cx);
                    })),
            )
            .when(tiled, |el| {
                el.child(
                    Button::new("search")
                        .icon(IconName::Search)
                        .ghost()
                        .xsmall()
                        .tooltip(tr!("terminal.search_tile_hint"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.show_terminal(id, window, cx);
                            this.search_active(window, cx);
                        })),
                )
                .child(
                    Button::new("detach")
                        .icon(Lucide::SquareArrowOutUpRight)
                        .ghost()
                        .xsmall()
                        .tooltip(tr!("terminal.detach"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.detach_terminal(id, window, cx);
                        })),
                )
            })
            .child(
                Button::new("close")
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .tooltip(tr!("terminal.close_hint"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_terminal(id, window, cx);
                    })),
            )
    }

    fn status_icon(terminal: &Terminal, active: bool, cx: &App) -> AnyElement {
        let theme = cx.theme();
        // Dönen simge yok: ajanların başlıktaki kendi çalışma işaretini bastırırdı.
        Icon::new(IconName::SquareTerminal)
            .xsmall()
            .text_color(if terminal.running(cx).is_some() {
                theme.success
            } else if terminal.failed(cx) {
                theme.danger
            } else if active {
                theme.primary
            } else {
                theme.muted_foreground
            })
            .into_any_element()
    }

    fn number(session: &Session, id: i64, cx: &App) -> impl IntoElement {
        let ix = session.terminals.iter().position(|t| t.id == id);
        div()
            .flex_none()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(ix.map_or(0, |ix| ix + 1).to_string())
    }

    /// Sekmeyi, sırası değiştirilen başka sekmelerin bırakılabileceği yer yapar.
    fn tab_drop<E: InteractiveElement>(
        tab: E,
        key: TabKey,
        session: &Session,
        cx: &mut Context<Self>,
    ) -> E {
        let rank = session.tab_rank(key);
        let own = session.tab_terminals(key);
        let color = cx.theme().primary;
        tab.can_drop(move |value, _, _| {
            if let Some(dragged) = value.downcast_ref::<Dragged>() {
                !own.contains(&dragged.id)
            } else {
                key != TabKey::Split
            }
        })
        .drag_over::<Dragged>(move |style, dragged, _, _| {
            drop_edge(style, dragged.rank < rank, color)
        })
        .drag_over::<DraggedSplit>(move |style, dragged, _, _| {
            drop_edge(style, dragged.rank < rank, color)
        })
        .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
            this.move_tab(TabKey::Terminal(dragged.id), key, window, cx)
        }))
        .on_drop(cx.listener(move |this, _: &DraggedSplit, window, cx| {
            this.move_tab(TabKey::Split, key, window, cx)
        }))
    }

    fn render_tab(
        &self,
        session: &Session,
        terminal: &Terminal,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = terminal.id;
        let theme = cx.theme();
        let active = session.layout.focused() == Some(id);
        let visible = session.layout.is_visible(id);
        let label = terminal.label(cx);
        let group = SharedString::from(format!("terminal-tab-{id}"));
        let dragged = Dragged {
            id,
            label: label.clone(),
            rank: session.tab_rank(TabKey::Terminal(id)),
        };
        let hint = terminal_hint(terminal, cx);
        let this = cx.entity();

        let tab = h_flex()
            .id(group.clone())
            .test_support()
            .group(group.clone())
            .flex_none()
            .h_7()
            .max_w(px(220.))
            .pl_2()
            .pr_1()
            .gap_1p5()
            .rounded(theme.radius)
            .cursor_pointer()
            .text_sm()
            .text_color(theme.muted_foreground)
            .hover(|el| el.bg(theme.accent.opacity(0.6)))
            // Ekranda duran terminaller, arkadakilerden ayırt edilsin.
            .when(visible, |el| el.text_color(theme.foreground))
            .when(active, |el| el.bg(theme.accent))
            .child(
                div()
                    .flex_none()
                    .child(Self::status_icon(terminal, active, cx)),
            )
            // Alt+sayı kısayolundaki sıra; adsız terminalleri de ayırt eder.
            .child(Self::number(session, id, cx))
            .child(div().min_w_0().truncate().child(label))
            .children(unseen_dot([terminal], cx))
            .child(Self::terminal_buttons(id, false, cx).when(!active, |el| {
                el.invisible().group_hover(group, |el| el.visible())
            }))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
            })
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.rename(Target::Terminal(id), window, cx);
                } else {
                    this.show_terminal(id, window, cx);
                }
            }));
        Self::tab_drop(tab, TabKey::Terminal(id), session, cx)
            .context_menu(move |menu, _, _| terminal_menu(menu, &this, id, false))
            .into_any_element()
    }

    /// Bölünmüş terminallerin ortak sekmesi.
    fn render_split_tab(&self, session: &Session, cx: &mut Context<Self>) -> AnyElement {
        let layout = &session.layout;
        let active = layout.solo().is_none();
        let tiles: Vec<_> = layout
            .slots()
            .iter()
            .flatten()
            .filter_map(|id| session.terminal(*id))
            .collect();
        let names: Vec<_> = tiles.iter().map(|t| t.label(cx).to_string()).collect();
        let label = if names.is_empty() {
            format!("{}×{}", layout.rows(), layout.cols())
        } else {
            names.join(" | ")
        };
        let hint = tr!("terminal.split_hint", names = label);
        let dragged = DraggedSplit {
            label: label.clone().into(),
            rank: session.tab_rank(TabKey::Split),
        };
        let theme = cx.theme();
        let color = if tiles.iter().any(|t| t.running(cx).is_some()) {
            theme.success
        } else if tiles.iter().any(|t| t.failed(cx)) {
            theme.danger
        } else if active {
            theme.primary
        } else {
            theme.muted_foreground
        };
        let tab = h_flex()
            .id("split-tab")
            .test_support()
            .flex_none()
            .h_7()
            .max_w(px(320.))
            .pl_2()
            .pr_1()
            .gap_1p5()
            .rounded(theme.radius)
            .cursor_pointer()
            .text_sm()
            .text_color(theme.muted_foreground)
            .hover(|el| el.bg(theme.accent.opacity(0.6)))
            .when(active, |el| {
                el.bg(theme.accent).text_color(theme.foreground)
            })
            .child(
                Icon::new(match (layout.rows(), layout.cols()) {
                    (1, _) => Lucide::Columns2,
                    (_, 1) => Lucide::Rows2,
                    _ => Lucide::Grid2x2,
                })
                .small()
                .flex_none()
                .text_color(color),
            )
            .child(div().min_w_0().truncate().child(label))
            .children(unseen_dot(tiles.iter().copied(), cx))
            .child(
                Button::new("unsplit")
                    .icon(Lucide::Ungroup)
                    .ghost()
                    .xsmall()
                    .tooltip(tr!("terminal.unsplit"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.set_grid(1, 1, window, cx);
                    })),
            )
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
            })
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .on_click(cx.listener(|this, _, window, cx| this.show_split(window, cx)));
        Self::tab_drop(tab, TabKey::Split, session, cx).into_any_element()
    }

    /// Satır × sütun seçimi: fareyle üzerinden geçilen kareler seçilir.
    fn render_grid_picker(&self, session: &Session, cx: &mut Context<Self>) -> impl IntoElement {
        let (rows, cols) = (session.layout.rows(), session.layout.cols());
        let this = cx.entity();
        Popover::new("grid-picker")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("grid")
                    .icon(Lucide::LayoutGrid)
                    .ghost()
                    .small()
                    .label(format!("{rows}×{cols}"))
                    .tooltip(tr!("terminal.grid_hint")),
            )
            .on_open_change(cx.listener(|this, _: &bool, _, cx| {
                this.grid_hover = None;
                cx.notify();
            }))
            .content(move |_, _, cx| {
                let popover = cx.entity();
                let theme = cx.theme();
                let (shown_rows, shown_cols) = this.read(cx).grid_hover.unwrap_or((rows, cols));
                v_flex()
                    .w(px(190.))
                    .gap_2()
                    .text_sm()
                    .child(tr!(
                        "terminal.grid_size",
                        rows = shown_rows,
                        cols = shown_cols
                    ))
                    .child(v_flex().gap_1().children((1..=layout::MAX).map(|row| {
                        h_flex().gap_1().children((1..=layout::MAX).map(|col| {
                            let on = row <= shown_rows && col <= shown_cols;
                            let (hover, click) = (this.clone(), this.clone());
                            let popover = popover.clone();
                            div()
                                .id(("grid-cell", row * 10 + col))
                                .test_support()
                                .w(px(60.))
                                .h(px(36.))
                                .rounded(theme.radius)
                                .border_1()
                                .border_color(if on { theme.primary } else { theme.border })
                                .when(on, |el| el.bg(theme.primary.opacity(0.25)))
                                .cursor_pointer()
                                .on_hover(move |hovered, _, cx| {
                                    if *hovered {
                                        hover.update(cx, |this, cx| {
                                            this.grid_hover = Some((row, col));
                                            cx.notify();
                                        })
                                    }
                                })
                                .on_click(move |_, window, cx| {
                                    popover.update(cx, |state, cx| state.dismiss(window, cx));
                                    click
                                        .update(cx, |this, cx| this.set_grid(row, col, window, cx));
                                })
                        }))
                    })))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr!("terminal.grid_help")),
                    )
            })
    }

    /// Çubuğa sığmayan sekmelere kaydırmadan ulaştıran terminal listesi.
    fn render_tab_list(cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        Button::new("tab-list")
            .icon(IconName::ChevronDown)
            .ghost()
            .small()
            .tooltip(tr!("terminal.list_hint"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let Some(session) = this.read(cx).selected_session() else {
                    return menu;
                };
                let focused = session.layout.focused();
                session
                    .terminals
                    .iter()
                    .fold(menu.scrollable(true), |menu, terminal| {
                        let id = terminal.id;
                        let (shown, click) = (this.clone(), this.clone());
                        menu.item(
                            PopupMenuItem::element(move |_, cx| {
                                Self::render_list_item(shown.read(cx), id, cx)
                            })
                            .accessibility_label(terminal.label(cx))
                            .checked(focused == Some(id))
                            .on_click(move |_, window, cx| {
                                click.update(cx, |this, cx| this.show_terminal(id, window, cx))
                            }),
                        )
                    })
            })
    }

    fn render_list_item(&self, id: i64, cx: &App) -> Div {
        let row = h_flex().gap_1p5().max_w(px(360.));
        let Some((session, terminal)) = self
            .session_of(id)
            .and_then(|session| Some((session, session.terminal(id)?)))
        else {
            return row;
        };
        let active = session.layout.focused() == Some(id);
        row.child(
            div()
                .flex_none()
                .child(Self::status_icon(terminal, active, cx)),
        )
        .child(Self::number(session, id, cx))
        .child(div().min_w_0().truncate().child(terminal.label(cx)))
        .children(unseen_dot([terminal], cx))
    }

    /// Sekmelerin sığıp sığmadığını yerleşimden sonra ölçer. Düğme görününce
    /// yer daralır, gizlenince açılır; bu yüzden ölçüm iki durum arasında salınmaz.
    fn watch_overflow(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let (scroll, shown) = (self.tabs_scroll.clone(), self.tabs_overflow);
        canvas(
            move |_, window, cx| {
                let overflow = scroll.max_offset().x > px(0.5);
                if overflow != shown {
                    window.defer(cx, move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.tabs_overflow = overflow;
                            // Çubuğun genişliği değişti, etkin sekme yeniden gösterilsin.
                            this.revealed_tab = None;
                            cx.notify();
                        })
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    }

    fn render_tabs(&self, session: &Session, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs: Vec<_> = session
            .tabs()
            .into_iter()
            .filter_map(|tab| match tab {
                TabKey::Split => Some(self.render_split_tab(session, cx)),
                TabKey::Terminal(id) => Some(self.render_tab(session, session.terminal(id)?, cx)),
            })
            .collect();
        h_flex()
            .flex_none()
            .w_full()
            .p_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                // Yer varken düğmeler son sekmenin yanında, yoksa sağda sabit durur.
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .id("terminal-tabs")
                            .min_w_0()
                            .gap_1()
                            .overflow_x_scroll()
                            .track_scroll(&self.tabs_scroll)
                            .children(tabs),
                    )
                    .child(self.watch_overflow(cx))
                    .when(self.tabs_overflow, |el| el.child(Self::render_tab_list(cx)))
                    .child(
                        Button::new("new-terminal")
                            .icon(IconName::Plus)
                            .ghost()
                            .small()
                            .tooltip(tr!("terminal.new_hint"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_terminal(&NewTerminal, window, cx)
                            })),
                    ),
            )
            .child(
                Button::new("search-terminal")
                    .icon(IconName::Search)
                    .ghost()
                    .small()
                    .tooltip(tr!("terminal.search_tile_hint"))
                    .on_click(cx.listener(|this, _, window, cx| this.search_active(window, cx))),
            )
            .child(self.render_grid_picker(session, cx))
    }

    /// Boş göz: yeni terminal aç ya da arkadaki bir terminali buraya al.
    fn render_empty_slot(
        &self,
        session: &Session,
        slot: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let waiting: Vec<_> = session
            .terminals
            .iter()
            .filter(|t| !session.layout.is_visible(t.id))
            .map(|t| (t.id, t.label(cx)))
            .collect();
        v_flex()
            .id("empty-slot")
            .size_full()
            .p_3()
            .gap_2()
            .items_center()
            .justify_center()
            .overflow_y_scroll()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(
                Button::new("slot-new")
                    .outline()
                    .small()
                    .icon(IconName::Plus)
                    .label(tr!("terminal.new"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus_slot(slot, cx);
                        this.new_terminal(&NewTerminal, window, cx);
                    })),
            )
            .when(!waiting.is_empty(), |el| {
                el.child(tr!("terminal.move_here"))
                    .children(waiting.into_iter().map(|(id, label)| {
                        Button::new(("slot-take", id as usize))
                            .ghost()
                            .small()
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.place_terminal(id, slot, window, cx)
                            }))
                    }))
            })
            .into_any_element()
    }

    /// Terminalin kendisi; kabuğu başlamadıysa onu başlatır.
    fn render_terminal(&self, terminal: &Terminal, cx: &mut Context<Self>) -> AnyElement {
        match (&terminal.live, &terminal.error) {
            (Some(live), _) => live.view.clone().into_any_element(),
            (None, Some(error)) => v_flex()
                .size_full()
                .p_3()
                .gap_2()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(error.clone())
                .child({
                    let id = terminal.id;
                    Button::new("retry")
                        .outline()
                        .small()
                        .label(tr!("terminal.retry"))
                        .on_click(cx.listener(move |this, _, _, cx| this.retry(id, cx)))
                })
                .into_any_element(),
            (None, None) => {
                // Kabuk, gözün gerçek boyutu bilinince başlar.
                let id = terminal.id;
                let this = cx.entity();
                canvas(
                    move |bounds, window, cx| {
                        window.defer(cx, move |window, cx| {
                            this.update(cx, |this, cx| {
                                this.start_terminal(id, bounds.size, window, cx)
                            })
                        });
                    },
                    |_, _, _, _| {},
                )
                .size_full()
                .into_any_element()
            }
        }
    }

    fn render_slot(&self, session: &Session, slot: usize, cx: &mut Context<Self>) -> AnyElement {
        let tiled = session.layout.is_split();
        let active = session.layout.active() == slot;
        let terminal = session.layout.slots()[slot].and_then(|id| session.terminal(id));
        let body = match terminal {
            None => self.render_empty_slot(session, slot, cx),
            Some(terminal) => self.render_terminal(terminal, cx),
        };
        let header = terminal.filter(|_| tiled).map(|terminal| {
            let label = terminal.label(cx);
            let dragged = Dragged {
                id: terminal.id,
                label: label.clone(),
                rank: session.tab_rank(TabKey::Terminal(terminal.id)),
            };
            let id = terminal.id;
            let hint = terminal_hint(terminal, cx);
            let this = cx.entity();
            let buttons = Self::terminal_buttons(id, true, cx);
            let theme = cx.theme();
            h_flex()
                .id("slot-header")
                .test_support()
                .flex_none()
                .w_full()
                .px_2()
                .py_0p5()
                .gap_1p5()
                .text_xs()
                .bg(if active { theme.accent } else { theme.muted })
                .text_color(if active {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .cursor_grab()
                .child(Self::status_icon(terminal, active, cx))
                .child(Self::number(session, id, cx))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(buttons)
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
                })
                .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        this.rename(Target::Terminal(id), window, cx);
                    } else {
                        this.show_terminal(id, window, cx);
                    }
                }))
                .context_menu(move |menu, _, _| terminal_menu(menu, &this, id, true))
        });
        let theme = cx.theme();
        let drop_color = theme.primary;
        v_flex()
            .id(("slot", slot))
            .test_support()
            .size_full()
            .when(tiled, |el| {
                el.border_1().border_color(if active {
                    theme.primary
                } else {
                    transparent_black()
                })
            })
            .children(header)
            .child(div().flex_1().min_h_0().w_full().child(body))
            .drag_over::<Dragged>(move |style, _, _, _| style.border_2().border_color(drop_color))
            .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                this.place_terminal(dragged.id, slot, window, cx)
            }))
            .into_any_element()
    }

    fn render_grid(&self, session: &Session, cx: &mut Context<Self>) -> AnyElement {
        let (rows, cols) = (session.layout.rows(), session.layout.cols());
        if let Some(terminal) = session.layout.solo().and_then(|id| session.terminal(id)) {
            return self.render_terminal(terminal, cx);
        }
        // Ayırıcılar her çizimden önce eşitlenir, bkz. `Session::sync_dividers`.
        let [row_state, col_states @ ..] = session.dividers.states.as_slice() else {
            return Empty.into_any_element();
        };
        if rows * cols == 1 {
            return self.render_slot(session, 0, cx);
        }
        let name = |row: usize| SharedString::from(format!("grid-{}-{row}", session.id));
        v_resizable(name(0))
            .with_state(row_state)
            .children(col_states.iter().enumerate().map(|(row, state)| {
                resizable_panel().size_range(px(60.)..Pixels::MAX).child(
                    h_resizable(name(row + 1))
                        .with_state(state)
                        .children((0..cols).map(|col| {
                            resizable_panel()
                                .size_range(px(80.)..Pixels::MAX)
                                .child(self.render_slot(session, row * cols + col, cx))
                        })),
                )
            }))
            .into_any_element()
    }

    pub(super) fn render_center(&self, cx: &mut Context<Self>) -> AnyElement {
        let blank = |message: SharedString| {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(message)
        };
        let Some(session) = self.selected_session() else {
            let message = if self.sessions.is_empty() {
                tr!("session.none")
            } else {
                tr!("session.pick")
            };
            return blank(message)
                .child(
                    Button::new("first-session")
                        .primary()
                        .icon(IconName::Plus)
                        .label(tr!("session.new"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.new_session(&NewSession, window, cx)
                        })),
                )
                .into_any_element();
        };
        if !session.open {
            let id = session.id;
            return blank(tr!("session.is_closed", name = session.name))
                .child(
                    Button::new("reopen-session")
                        .primary()
                        .label(tr!("session.reopen"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_session(id, window, cx)
                        })),
                )
                .into_any_element();
        }
        v_flex()
            .size_full()
            .child(self.render_tabs(session, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_grid(session, cx)),
            )
            .into_any_element()
    }
}
