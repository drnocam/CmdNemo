//! Sol panel: oturum kartları.

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{ContextMenuExt as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::i18n::tr;

use super::{
    NewSession, Target, Workspace,
    model::Session,
    tiles::{Dragged, drag_label, unseen_dot},
};

/// Sürüklenen oturum; aynı zamanda imlecin yanındaki etiket.
#[derive(Clone)]
struct DraggedSession {
    id: i64,
    label: SharedString,
    /// Listedeki yeri.
    rank: usize,
}

impl Render for DraggedSession {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_label(&self.label, cx)
    }
}

impl Workspace {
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
        let dragged = DraggedSession {
            id,
            label: session.name.clone().into(),
            rank,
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
            .can_drop(move |value, _, _| {
                value
                    .downcast_ref::<DraggedSession>()
                    .is_none_or(|dragged| dragged.id != id)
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
            .sessions
            .iter()
            .enumerate()
            .map(|(rank, session)| self.render_session(rank, session, cx))
            .collect();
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
                        Button::new("new-session")
                            .icon(IconName::Plus)
                            .ghost()
                            .small()
                            .tooltip(tr!("session.new_hint"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_session(&NewSession, window, cx)
                            })),
                    ),
            )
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
