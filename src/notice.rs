//! Bildirimler ve program açık kaldığı sürece tutulan son bildirimlerin listesi.
//! Uygulamadaki her bildirim `push` ile gösterilir; böylece listeye de girer.

use std::collections::VecDeque;

use chrono::{DateTime, Local};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        badge::Badge,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::{Notification as Toast, NotificationType},
        popover::Popover,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::i18n::tr;

/// Listede tutulan en çok bildirim; diske yazılmaz.
const KEPT: usize = 100;

/// Bildirimin ait olduğu terminal ve oturumunun adı.
pub struct Origin {
    pub terminal: i64,
    pub session: SharedString,
}

/// Bileşen kitaplığının bildirimi, listeye yazılacak bilgileriyle birlikte.
pub struct Notification {
    toast: Toast,
    kind: NotificationType,
    title: Option<SharedString>,
    message: SharedString,
    origin: Option<Origin>,
}

impl Notification {
    fn new(kind: NotificationType, message: impl Into<SharedString>) -> Self {
        let message = message.into();
        Self {
            toast: Toast::new().message(message.clone()).with_type(kind),
            kind,
            title: None,
            message,
            origin: None,
        }
    }

    pub fn info(message: impl Into<SharedString>) -> Self {
        Self::new(NotificationType::Info, message)
    }

    pub fn success(message: impl Into<SharedString>) -> Self {
        Self::new(NotificationType::Success, message)
    }

    pub fn warning(message: impl Into<SharedString>) -> Self {
        Self::new(NotificationType::Warning, message)
    }

    pub fn error(message: impl Into<SharedString>) -> Self {
        Self::new(NotificationType::Error, message)
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        let title = title.into();
        self.title = Some(title.clone());
        self.toast(|toast| toast.title(title))
    }

    /// Verilmezse o an seçili olan oturum yazılır.
    pub fn origin(mut self, origin: Option<Origin>) -> Self {
        self.origin = origin;
        self
    }

    /// Yalnız ekranda görünen bildirimi ilgilendiren ayarlar.
    pub fn toast(mut self, change: impl FnOnce(Toast) -> Toast) -> Self {
        self.toast = change(self.toast);
        self
    }
}

struct Entry {
    time: DateTime<Local>,
    kind: NotificationType,
    title: Option<SharedString>,
    message: SharedString,
    session: Option<SharedString>,
    terminal: Option<i64>,
}

#[derive(Default)]
struct Log {
    /// En yenisi başta.
    entries: VecDeque<Entry>,
    /// Listeye bakılmadan gelen uyarı, hata ve biten komut sayısı.
    unread: usize,
    /// Seçili oturumun adı.
    session: Option<SharedString>,
}

impl Global for Log {}

impl Log {
    fn add(&mut self, entry: Entry) {
        let quiet = matches!(
            entry.kind,
            NotificationType::Info | NotificationType::Success
        );
        // "Kopyalandı" gibi bildirimler sayılmaz.
        if !quiet || entry.terminal.is_some() {
            self.unread = (self.unread + 1).min(KEPT);
        }
        self.entries.push_front(entry);
        self.entries.truncate(KEPT);
    }
}

/// Bildirimi gösterir ve listeye ekler.
pub fn push(window: &mut Window, note: Notification, cx: &mut App) {
    let log = cx.default_global::<Log>();
    let (terminal, session) = match note.origin {
        Some(origin) => (Some(origin.terminal), Some(origin.session)),
        None => (None, log.session.clone()),
    };
    log.add(Entry {
        time: Local::now(),
        kind: note.kind,
        title: note.title,
        message: note.message,
        session,
        terminal,
    });
    window.push_notification(note.toast, cx);
}

pub fn set_session(name: Option<SharedString>, cx: &mut App) {
    cx.default_global::<Log>().session = name;
}

/// Liste değişince görünümü yeniler.
pub fn watch<T: 'static>(cx: &mut Context<T>) -> Subscription {
    cx.observe_global::<Log>(|_, cx| cx.notify())
}

fn mark_read(cx: &mut App) {
    cx.default_global::<Log>().unread = 0;
}

fn clear(cx: &mut App) {
    let log = cx.default_global::<Log>();
    log.entries.clear();
    log.unread = 0;
}

fn clock(time: DateTime<Local>, now: DateTime<Local>) -> String {
    let format = if time.date_naive() == now.date_naive() {
        "%H:%M:%S"
    } else {
        "%d.%m %H:%M"
    };
    time.format(format).to_string()
}

fn render_entry(
    ix: usize,
    entry: &Entry,
    now: DateTime<Local>,
    cx: &App,
) -> impl StatefulInteractiveElement + Styled + IntoElement + use<> {
    let theme = cx.theme();
    let (icon, color) = match entry.kind {
        NotificationType::Info => (IconName::Info, theme.info),
        NotificationType::Success => (IconName::CircleCheck, theme.success),
        NotificationType::Warning => (IconName::TriangleAlert, theme.warning),
        NotificationType::Error => (IconName::CircleX, theme.danger),
    };
    h_flex()
        .id(("notice", ix))
        .test_support()
        .w_full()
        .items_start()
        .gap_2()
        .p_2()
        .rounded(theme.radius)
        .child(
            Icon::new(icon)
                .small()
                .flex_none()
                .mt(px(2.))
                .text_color(color),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(div().flex_none().child(clock(entry.time, now)))
                        .children(
                            entry
                                .session
                                .clone()
                                .map(|name| div().min_w_0().truncate().child(name)),
                        ),
                )
                .children(entry.title.clone().map(|title| {
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title)
                }))
                .child(div().text_sm().child(entry.message.clone())),
        )
}

/// Başlık çubuğundaki düğme ve altında açılan liste. Terminale ait bildirime
/// tıklanınca `reveal` çağrılır.
pub fn button(reveal: impl Fn(i64, &mut Window, &mut App) + Clone + 'static, cx: &App) -> Badge {
    let unread = cx.try_global::<Log>().map_or(0, |log| log.unread);
    let list = Popover::new("notices")
        .anchor(Anchor::TopRight)
        .trigger(
            Button::new("notices-button")
                .icon(Lucide::Inbox)
                .ghost()
                .small()
                .tooltip(tr!("notice.hint")),
        )
        // Liste açıkken gelenler de görülmüş sayılır.
        .on_open_change(|_, _, cx| mark_read(cx))
        .content(move |_, _, cx| {
            let popover = cx.entity();
            let now = Local::now();
            let entries = cx.try_global::<Log>().map(|log| &log.entries);
            let empty = entries.is_none_or(|entries| entries.is_empty());
            let hover = cx.theme().accent;
            let rows: Vec<_> = entries
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(ix, entry)| {
                    let row = render_entry(ix, entry, now, cx);
                    let Some(terminal) = entry.terminal else {
                        return row.into_any_element();
                    };
                    let (popover, reveal) = (popover.clone(), reveal.clone());
                    row.cursor_pointer()
                        .hover(move |el| el.bg(hover))
                        .on_click(move |_, window, cx| {
                            popover.update(cx, |state, cx| state.dismiss(window, cx));
                            // Kapanan liste odağı geri verir; terminale sonra geçilir.
                            let reveal = reveal.clone();
                            window.defer(cx, move |window, cx| reveal(terminal, window, cx));
                        })
                        .into_any_element()
                })
                .collect();
            v_flex()
                .w(px(400.))
                .gap_2()
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr!("notice.title")),
                        )
                        .when(!empty, |el| {
                            el.child(
                                Button::new("notices-clear")
                                    .ghost()
                                    .xsmall()
                                    .label(tr!("notice.clear"))
                                    .on_click(|_, _, cx| clear(cx)),
                            )
                        }),
                )
                .child(if empty {
                    div()
                        .py_4()
                        .text_sm()
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr!("notice.none"))
                        .into_any_element()
                } else {
                    v_flex()
                        .id("notices-list")
                        .max_h(px(420.))
                        .overflow_y_scroll()
                        .children(rows)
                        .into_any_element()
                })
        });
    Badge::new()
        .count(unread)
        .color(cx.theme().danger)
        .child(list)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::{Entry, KEPT, Local, Log, NotificationType, clock};

    fn entry(kind: NotificationType, message: String, terminal: Option<i64>) -> Entry {
        Entry {
            time: Local::now(),
            kind,
            title: None,
            message: message.into(),
            session: None,
            terminal,
        }
    }

    #[test]
    fn keeps_the_newest() {
        let mut log = Log::default();
        for n in 0..KEPT + 5 {
            log.add(entry(NotificationType::Error, n.to_string(), None));
        }
        assert_eq!(log.entries.len(), KEPT);
        assert_eq!(log.entries[0].message, (KEPT + 4).to_string());
        assert_eq!(log.entries[KEPT - 1].message, "5");
        assert_eq!(log.unread, KEPT);
    }

    #[test]
    fn counts_only_what_matters() {
        let mut log = Log::default();
        log.add(entry(NotificationType::Success, String::new(), None));
        log.add(entry(NotificationType::Info, String::new(), None));
        assert_eq!(log.unread, 0);
        log.add(entry(NotificationType::Info, String::new(), Some(1)));
        log.add(entry(NotificationType::Warning, String::new(), None));
        assert_eq!(log.unread, 2);
    }

    #[test]
    fn older_days_show_the_date() {
        let at = |day, hour| Local.with_ymd_and_hms(2026, 3, day, hour, 5, 9).unwrap();
        assert_eq!(clock(at(2, 14), at(2, 15)), "14:05:09");
        assert_eq!(clock(at(1, 14), at(2, 15)), "01.03 14:05");
    }
}
