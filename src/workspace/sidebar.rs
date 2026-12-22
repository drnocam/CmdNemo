//! Sol panel: oturum kartları.

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::i18n::tr;

use super::{
    CloseFilter, LONG_COMMAND, NewSession, Target, Workspace,
    model::{Group, Session},
    tiles::{Dragged, drag_label, unseen_dot},
};

/// Sürüklenen oturum; aynı zamanda imlecin yanındaki etiket.
#[derive(Clone)]
struct DraggedSession {
    id: i64,
    label: SharedString,
    /// Listedeki yeri.
    rank: usize,
    group: Group,
}

impl Render for DraggedSession {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_label(&self.label, cx)
    }
}

/// Oturum listesinin süzgeci; kapanınca bırakılır, saklanmaz.
pub(super) struct Filter {
    input: Entity<InputState>,
    only_open: bool,
    _events: Subscription,
}

impl Workspace {
    fn toggle_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            self.close_filter(window, cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("session.filter")));
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            // Enter listedeki ilk oturumu açar.
            InputEvent::PressEnter { .. } => {
                if let Some(id) = this.shown_sessions(cx).first().map(|(_, s)| s.id) {
                    this.open_session(id, window, cx);
                }
            }
            _ => {}
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.filter = Some(Filter {
            input,
            only_open: false,
            _events: events,
        });
        cx.notify();
    }

    fn close_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Komut çalışanlar, öteki açıklar, kapalılar; her öbek kullanıcının
    /// sırasıyla. Sayılar `sessions` içindeki yerlerdir.
    pub(super) fn ordered_sessions(&self, cx: &App) -> Vec<(usize, &Session)> {
        let mut all: Vec<_> = self.sessions.iter().enumerate().collect();
        all.sort_by_key(|(_, session)| session.group(LONG_COMMAND, cx));
        all
    }

    /// Süzgece uyan oturumlar ve bütün listedeki sıraları.
    fn shown_sessions(&self, cx: &App) -> Vec<(usize, &Session)> {
        let mut all = self.ordered_sessions(cx);
        let Some(filter) = &self.filter else {
            return all;
        };
        let query = filter.input.read(cx).value();
        all.retain(|(_, session)| {
            (session.open || !filter.only_open) && session.matches(&query, cx)
        });
        all
    }

    fn render_filter(&self, filter: &Filter, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .key_context("SessionFilter")
            .on_action(
                cx.listener(|this, _: &CloseFilter, window, cx| this.close_filter(window, cx)),
            )
            .px_2()
            .pb_2()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&filter.input).small().cleanable(true)),
            )
            .child(
                Button::new("filter-open")
                    .outline()
                    .small()
                    .selected(filter.only_open)
                    .label(tr!("session.only_open"))
                    .tooltip(tr!("session.only_open_hint"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(filter) = &mut this.filter {
                            filter.only_open = !filter.only_open;
                            cx.notify();
                        }
                    })),
            )
    }

    fn render_session(&self, rank: usize, session: &Session, cx: &mut Context<Self>) -> AnyElement {
        let id = session.id;
        let theme = cx.theme();
        let selected = self.selected == Some(id);
        let running = session.running(cx).len();
        let status = match (session.open, running) {
            (false, _) => tr!("session.closed"),
            (true, 0) => tr!("session.open"),
            (true, count) => tr!("session.running", count = count),
        };
        let icon = Icon::new(if session.open {
            Lucide::FolderOpen
        } else {
            Lucide::FolderClosed
        })
        .small()
        .text_color(if running > 0 {
            theme.success
        } else if session.open {
            theme.primary
        } else {
            theme.muted_foreground
        });
        // Komut çalışan oturum hafif yeşildir; seçili olan yine ayırt edilir.
        let tint = |base: Hsla| {
            if running > 0 {
                base.blend(theme.success.opacity(0.14))
            } else {
                base
            }
        };
        let hover = tint(theme.sidebar.blend(theme.sidebar_accent.opacity(0.6)));
        let this = cx.entity();
        let open = session.open;
        let drop_color = theme.primary;
        let group = session.group(LONG_COMMAND, cx);
        let dragged = DraggedSession {
            id,
            label: session.name.clone().into(),
            rank,
            group,
        };

        v_flex()
            .id(("session", id as usize))
            .test_support()
            .w_full()
            .px_2()
            .py_1p5()
            .rounded(theme.radius)
            .cursor_pointer()
            .text_color(theme.sidebar_foreground)
            .when(running > 0, |el| el.bg(tint(theme.sidebar)))
            .hover(|el| el.bg(hover))
            .when(selected, |el| {
                el.bg(tint(theme.sidebar_accent))
                    .text_color(theme.sidebar_accent_foreground)
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_none().size_4().child(icon))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(session.name.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(theme.muted_foreground)
                                    .child(tr!(
                                        "session.summary",
                                        count = session.terminals.len(),
                                        status = status
                                    )),
                            ),
                    )
                    .children(unseen_dot(&session.terminals, cx))
                    .when(open, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .self_start()
                                .mt(px(-2.))
                                .mr(px(-4.))
                                .child(
                                    Button::new("close-session")
                                        .ghost()
                                        .xsmall()
                                        .icon(Lucide::Power)
                                        .tooltip(tr!("session.close_hint"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.close_session(id, window, cx);
                                        })),
                                ),
                        )
                    }),
            )
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            // Sıra her öbeğin içinde değişir; başka öbeğe bırakmanın etkisi olmazdı.
            .can_drop(move |value, _, _| {
                value
                    .downcast_ref::<DraggedSession>()
                    .is_none_or(|dragged| dragged.id != id && dragged.group == group)
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.rename(Target::Session(id), window, cx);
                } else {
                    this.open_session(id, window, cx);
                }
            }))
            // Üzerine bırakılan terminal bu oturuma taşınır.
            .drag_over::<Dragged>(move |style, _, _, _| style.bg(drop_color.opacity(0.3)))
            .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                this.move_terminal(dragged.id, id, window, cx)
            }))
            // Bırakılan oturum bunun yerini alır; çizgi gireceği kenardadır.
            // Kalınlık iç boşluktan düşülür, kart kıpırdamaz.
            .drag_over::<DraggedSession>(move |style, dragged, _, _| {
                if dragged.rank < rank {
                    style.border_b_2().pb(px(4.))
                } else {
                    style.border_t_2().pt(px(4.))
                }
                .border_color(drop_color)
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedSession, _, cx| {
                this.move_session(dragged.id, id, cx)
            }))
            .context_menu(move |menu, _, _| {
                let (rename, toggle, delete) = (this.clone(), this.clone(), this.clone());
                menu.item(PopupMenuItem::new(tr!("common.rename")).on_click(
                    move |_, window, cx| {
                        rename.update(cx, |this, cx| this.rename(Target::Session(id), window, cx))
                    },
                ))
                .item(
                    PopupMenuItem::new(if open {
                        tr!("session.close")
                    } else {
                        tr!("session.reopen")
                    })
                    .on_click(move |_, window, cx| {
                        toggle.update(cx, |this, cx| {
                            if open {
                                this.close_session(id, window, cx)
                            } else {
                                this.open_session(id, window, cx)
                            }
                        })
                    }),
                )
                .separator()
                .item(PopupMenuItem::new(tr!("session.delete_menu")).on_click(
                    move |_, window, cx| {
                        delete.update(cx, |this, cx| this.delete_session(id, window, cx))
                    },
                ))
            })
            .into_any_element()
    }

    pub(super) fn render_left(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let cards: Vec<_> = self
            .shown_sessions(cx)
            .into_iter()
            .map(|(rank, session)| self.render_session(rank, session, cx))
            .collect();
        let nothing = cards.is_empty() && !self.sessions.is_empty();
        let filter = self
            .filter
            .as_ref()
            .map(|filter| self.render_filter(filter, cx).into_any_element());
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(
                h_flex()
                    .p_2()
                    .pl_3()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().muted_foreground)
                            .child(tr!("session.heading")),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("filter-sessions")
                                    .icon(Lucide::ListFilter)
                                    .ghost()
                                    .small()
                                    .selected(self.filter.is_some())
                                    .tooltip(tr!("session.filter_hint"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_filter(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("new-session")
                                    .icon(IconName::Plus)
                                    .ghost()
                                    .small()
                                    .tooltip(tr!("session.new_hint"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.new_session(&NewSession, window, cx)
                                    })),
                            ),
                    ),
            )
            .children(filter)
            .when(nothing, |el| {
                el.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr!("session.filter_none")),
                )
            })
            .child(
                v_flex()
                    .id("sessions")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .gap_1()
                    .children(cards),
            )
    }
}
