//! Yardım penceresi: kısayollar ve özellikler, konu konu.

use gpui_kit::{
    component::{
        ActiveTheme as _, Selectable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        kbd::Kbd,
        v_flex,
    },
    *,
};

use crate::i18n::tr;

const TOPICS: usize = 7;

type Rows = Vec<(SharedString, SharedString)>;

struct HelpView {
    topic: usize,
    scroll: ScrollHandle,
}

pub fn open(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = cx.new(|_| HelpView {
        topic: 0,
        scroll: ScrollHandle::new(),
    });
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .title(tr!("help.title"))
            .w(px(860.).min(window.viewport_size().width - px(48.)))
            .child(view.clone())
    });
}

fn topic(ix: usize) -> SharedString {
    match ix {
        0 => tr!("help.shortcuts"),
        1 => tr!("help.topic_terminal"),
        2 => tr!("help.topic_commands"),
        3 => tr!("help.topic_sessions"),
        4 => tr!("help.topic_notes"),
        5 => tr!("help.topic_tools"),
        _ => tr!("help.topic_data"),
    }
}

/// Kısayol kümeleri: (tuşlar, işlem).
fn shortcuts() -> Vec<(SharedString, Rows)> {
    vec![
        (
            tr!("help.group_find"),
            vec![
                ("↑ ↓".into(), tr!("help.k_browse")),
                ("Enter".into(), tr!("help.k_paste")),
                ("Ctrl+Enter".into(), tr!("help.k_run")),
                ("Esc".into(), tr!("help.k_back")),
                ("Enter / Shift+Enter".into(), tr!("help.k_match")),
            ],
        ),
        (
            tr!("help.group_work"),
            vec![
                ("Ctrl+Shift+Space".into(), tr!("help.k_field")),
                ("Ctrl+Shift+O".into(), tr!("help.k_session")),
                (
                    "Ctrl+Shift+PageUp / PageDown".into(),
                    tr!("help.k_sessions"),
                ),
                ("Ctrl+Shift+T / W".into(), tr!("help.k_terminal")),
                ("Ctrl+Tab / Ctrl+Shift+Tab".into(), tr!("help.k_terminals")),
                ("Alt+1…9".into(), tr!("help.k_number")),
            ],
        ),
        (
            tr!("help.group_mouse"),
            vec![
                (tr!("help.m_open"), tr!("help.k_open")),
                (tr!("help.m_menu"), tr!("help.k_menu")),
                ("Ctrl+Shift+C / V".into(), tr!("help.k_copy")),
            ],
        ),
        (
            tr!("help.group_window"),
            vec![
                ("Ctrl+Shift+B / E".into(), tr!("help.k_panels")),
                ("Shift+PageUp / PageDown".into(), tr!("help.k_scroll")),
                ("Ctrl + / − / 0".into(), tr!("help.k_zoom")),
            ],
        ),
    ]
}

/// Konunun özellikleri: (ad, açıklama).
fn features(topic: usize) -> Rows {
    match topic {
        1 => vec![
            (tr!("help.links"), tr!("help.links_text")),
            (tr!("help.images"), tr!("help.images_text")),
            (tr!("help.folders"), tr!("help.folders_text")),
            (tr!("help.ssh"), tr!("help.ssh_text")),
            (tr!("help.search"), tr!("help.search_text")),
            (tr!("help.done"), tr!("help.done_text")),
            (tr!("help.agents"), tr!("help.agents_text")),
            (tr!("help.notices"), tr!("help.notices_text")),
            (tr!("help.cd"), tr!("help.cd_text")),
        ],
        2 => vec![
            (tr!("help.cards"), tr!("help.cards_text")),
            (tr!("help.fields"), tr!("help.fields_text")),
            (tr!("help.builder"), tr!("help.builder_text")),
            (tr!("help.chain"), tr!("help.chain_text")),
            (tr!("help.man"), tr!("help.man_text")),
            (tr!("help.history"), tr!("help.history_text")),
        ],
        3 => vec![
            (tr!("help.keep"), tr!("help.keep_text")),
            (tr!("help.layout"), tr!("help.layout_text")),
            (tr!("help.drag"), tr!("help.drag_text")),
            (tr!("help.names"), tr!("help.names_text")),
        ],
        4 => vec![
            (tr!("help.kinds"), tr!("help.kinds_text")),
            (tr!("help.due"), tr!("help.due_text")),
            (tr!("help.archive"), tr!("help.archive_text")),
        ],
        5 => vec![
            (tr!("help.vault"), tr!("help.vault_text")),
            (tr!("help.ai"), tr!("help.ai_text")),
        ],
        _ => vec![
            (tr!("help.look"), tr!("help.look_text")),
            (tr!("help.backup"), tr!("help.backup_text")),
            (tr!("help.storage"), tr!("help.storage_text")),
            (tr!("help.updates"), tr!("help.updates_text")),
            (tr!("help.local"), tr!("help.local_text")),
        ],
    }
}

impl HelpView {
    fn shortcut_list(&self, cx: &App) -> Div {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_5()
            .children(shortcuts().into_iter().map(|(title, rows)| {
                v_flex()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .children(rows.into_iter().map(|(keys, action)| {
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(h_flex().w(px(230.)).flex_none().child(Kbd::label(keys)))
                            .child(div().flex_1().min_w_0().text_color(muted).child(action))
                    }))
            }))
    }

    fn feature_list(&self, cx: &App) -> Div {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_4()
            .children(features(self.topic).into_iter().map(|(title, text)| {
                v_flex()
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_color(muted).child(text))
            }))
    }
}

impl Render for HelpView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Konu değişince pencerenin boyu oynamasın.
        let height = (window.viewport_size().height - px(260.)).clamp(px(160.), px(520.));
        let body = if self.topic == 0 {
            self.shortcut_list(cx)
        } else {
            self.feature_list(cx)
        };
        h_flex()
            .h(height)
            .gap_4()
            .items_start()
            .text_sm()
            .child(
                v_flex()
                    .w(px(180.))
                    .flex_none()
                    .gap_1()
                    .children((0..TOPICS).map(|ix| {
                        Button::new(("help-topic", ix))
                            .ghost()
                            .small()
                            .w_full()
                            .selected(self.topic == ix)
                            .accessibility_label(topic(ix))
                            .child(div().w_full().text_left().child(topic(ix)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.topic = ix;
                                this.scroll.set_offset(Point::default());
                                cx.notify();
                            }))
                    })),
            )
            .child(
                div()
                    .id("help-body")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pr_3()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            )
    }
}
