//! Ayarlar penceresi: dil, arayüz ve terminal teması, yazı tipleri, yazı boyutu, yedek.
//! Seçimler hemen uygulanır ve saklanır.

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariant},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        select::{SearchableVec, Select, SelectEvent, SelectState},
        switch::Switch,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    backup_view,
    db::{self, HISTORY_LIMIT, HISTORY_LIMIT_KEY, Usage},
    i18n::{self, tr},
    library::{Library, now},
    notice::{self, Notification},
    sound,
    terminal::Palette,
    theme, update,
};

/// Listenin başındaki, seçimi kaldıran satır.
fn default_font() -> SharedString {
    tr!("settings.default_font")
}

type FontSelect = SelectState<SearchableVec<SharedString>>;

struct SettingsView {
    library: Entity<Library>,
    interface_font: Entity<FontSelect>,
    console_font: Entity<FontSelect>,
    _fonts: [Subscription; 2],
    /// Her temanın terminal renkleri, önizleme için.
    palettes: Vec<(SharedString, Palette)>,
    /// Diskte kaplanan yer; ölçülemediyse yok.
    usage: Option<Usage>,
}

/// Seçilebilen geçmiş sınırları.
const HISTORY_LIMITS: [usize; 4] = [500, HISTORY_LIMIT, 2500, 5000];
const DAY: i64 = 24 * 60 * 60 * 1000;

fn measure() -> Option<Usage> {
    db::usage(&db::default_path().ok()?).ok()
}

/// "1,8 MB" biçiminde boyut.
fn size_text(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

pub fn open(library: Entity<Library>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = cx.new(|cx| SettingsView::new(library, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(tr!("settings.title"))
            .w(px(520.))
            .child(view.clone())
    });
}

const NOTIFY_DONE: &str = "notify_done";

/// Bakılmayan terminalde biten uzun komutlar ve çalan ziller bildirilsin mi?
pub fn notify_done(library: &Library) -> bool {
    library.setting(NOTIFY_DONE) != Some("false")
}

const NOTIFY_SOUND: &str = "notify_sound";

/// Bu bildirimler gelirken ses çalsın mı?
pub fn notify_sound(library: &Library) -> bool {
    library.setting(NOTIFY_SOUND) != Some("false")
}

pub fn save_font_size(size: f32, library: &Entity<Library>, cx: &mut App) {
    let size = theme::set_font_size(size, cx);
    library.update(cx, |library, _| library.set_setting("font_size", size));
}

fn font_select(
    names: Vec<SharedString>,
    selected: Option<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<FontSelect> {
    let mut items = vec![default_font()];
    items.extend(names);
    let selected = selected.unwrap_or_else(default_font);
    cx.new(|cx| {
        let mut state =
            SelectState::new(SearchableVec::new(items), None, window, cx).searchable(true);
        state.set_selected_value(&selected, window, cx);
        state
    })
}

impl SettingsView {
    fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fonts = theme::fonts(cx);
        let names = theme::font_names(cx);
        let mut mono = theme::monospaced(&names);
        // Seçili yazı tipi listede yoksa da gösterilsin.
        if let Some(console) = &fonts.console
            && !mono.contains(console)
        {
            mono.insert(0, console.clone());
        }
        let interface_font = font_select(names, fonts.interface, window, cx);
        let console_font = font_select(mono, fonts.console, window, cx);
        let subscriptions = [
            cx.subscribe(&interface_font, |this: &mut Self, _, event, cx| {
                let SelectEvent::Confirm(name) = event;
                this.set_font("interface_font", name.clone(), cx);
            }),
            cx.subscribe(&console_font, |this: &mut Self, _, event, cx| {
                let SelectEvent::Confirm(name) = event;
                this.set_font("console_font", name.clone(), cx);
            }),
        ];
        Self {
            library,
            interface_font,
            console_font,
            _fonts: subscriptions,
            palettes: theme::names(cx)
                .into_iter()
                .map(|name| {
                    let palette = theme::palette_of(&name, cx);
                    (name, palette)
                })
                .collect(),
            usage: measure(),
        }
    }

    /// `days` günden eski geçmişi, verilmezse hepsini siler; önce sorar.
    fn confirm_clean(&mut self, days: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let title = match days {
            Some(days) => tr!("storage.clean_old_title", days = days),
            None => tr!("storage.clean_all_title"),
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title(title.clone())
                .description(tr!("storage.clean_text"))
                .confirm()
                .ok_text(tr!("command.clear"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(tr!("common.cancel"))
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.clean(days, window, cx));
                    true
                })
        });
    }

    fn clean(&mut self, days: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let before = days.map(|days| now() - days * DAY);
        let rx = self
            .library
            .update(cx, |library, cx| library.clean_history(before, cx));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(cleaned) = rx.recv().await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                this.usage = measure();
                cx.notify();
                notice::push(
                    window,
                    match cleaned {
                        Ok(count) => Notification::success(tr!("storage.cleaned", count = count)),
                        Err(err) => Notification::error(format!("{err:#}"))
                            .title(tr!("storage.clean_failed")),
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// Listelenen kopyaları siler; önce adlarını gösterip sorar.
    fn confirm_remove_copies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(usage) = self.usage.clone() else {
            return;
        };
        let names: Vec<SharedString> = usage
            .copies
            .iter()
            .filter_map(|path| Some(path.file_name()?.to_string_lossy().into_owned().into()))
            .collect();
        let this = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let (this, copies) = (this.clone(), usage.copies.clone());
            dialog
                .title(tr!("storage.copies_title"))
                .description(tr!("storage.copies_text"))
                .child(
                    v_flex()
                        .id("storage-copies")
                        .max_h(px(200.))
                        .overflow_y_scroll()
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .children(names.clone()),
                )
                .confirm()
                .ok_text(tr!("common.delete"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(tr!("common.cancel"))
                .on_ok(move |_, window, cx| {
                    let failed = copies
                        .iter()
                        .filter_map(|path| std::fs::remove_file(path).err())
                        .next();
                    this.update(cx, |this, cx| {
                        this.usage = measure();
                        cx.notify();
                    });
                    if let Some(err) = failed {
                        notice::push(
                            window,
                            Notification::error(err.to_string()).title(tr!("storage.clean_failed")),
                            cx,
                        );
                    }
                    true
                })
        });
    }

    fn render_storage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let limit = self
            .library
            .read(cx)
            .setting(HISTORY_LIMIT_KEY)
            .and_then(|limit| limit.parse().ok())
            .unwrap_or(HISTORY_LIMIT);
        let (clean, limits) = (cx.entity(), cx.entity());
        let usage = self.usage.clone().unwrap_or_default();
        let line = |text: SharedString| {
            h_flex()
                .justify_between()
                .child(div().text_xs().text_color(muted).child(text))
        };
        v_flex()
            .gap_2()
            .child(div().text_sm().child(tr!("storage.label")))
            .child(
                line(tr!("storage.database", size = size_text(usage.database))).child(
                    Button::new("storage-clean")
                        .outline()
                        .small()
                        .label(tr!("storage.clean"))
                        .dropdown_caret(true)
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            [Some(90), Some(30), None].into_iter().fold(
                                menu,
                                |menu, days: Option<i64>| {
                                    let this = clean.clone();
                                    let label = match days {
                                        Some(days) => tr!("storage.older", days = days),
                                        None => tr!("storage.all"),
                                    };
                                    menu.item(PopupMenuItem::new(label).on_click(
                                        move |_, window, cx| {
                                            this.update(cx, |this, cx| {
                                                this.confirm_clean(days, window, cx)
                                            })
                                        },
                                    ))
                                },
                            )
                        }),
                ),
            )
            .child(
                line(tr!("storage.limit")).child(
                    Button::new("storage-limit")
                        .outline()
                        .small()
                        .label(limit.to_string())
                        .dropdown_caret(true)
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            HISTORY_LIMITS.into_iter().fold(menu, |menu, choice| {
                                let this = limits.clone();
                                menu.item(
                                    PopupMenuItem::new(choice.to_string())
                                        .checked(choice == limit)
                                        .on_click(move |_, _, cx| {
                                            this.update(cx, |this, cx| {
                                                this.library.update(cx, |library, cx| {
                                                    library.set_setting(HISTORY_LIMIT_KEY, choice);
                                                    cx.notify();
                                                });
                                                cx.notify();
                                            })
                                        }),
                                )
                            })
                        }),
                ),
            )
            .when(!usage.copies.is_empty(), |el| {
                el.child(
                    line(tr!(
                        "storage.copies",
                        count = usage.copies.len(),
                        size = size_text(usage.copies_size)
                    ))
                    .child(
                        Button::new("storage-copies-delete")
                            .outline()
                            .small()
                            .label(tr!("storage.copies_delete"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm_remove_copies(window, cx)
                            })),
                    ),
                )
            })
    }

    fn set_font(&mut self, key: &str, name: Option<SharedString>, cx: &mut Context<Self>) {
        let name = name.filter(|name| *name != default_font());
        self.library.update(cx, |library, _| {
            library.set_setting(key, name.clone().unwrap_or_default())
        });
        let mut fonts = theme::fonts(cx);
        if key == "console_font" {
            fonts.console = name;
        } else {
            fonts.interface = name;
        }
        theme::set_fonts(fonts, cx);
        cx.notify();
    }

    fn set_language(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.library
            .update(cx, |library, _| library.set_setting("language", code));
        i18n::set(code, cx);
        // Yazı tipi listelerinin "Varsayılan" satırı da yeni dilde kurulsun.
        *self = Self::new(self.library.clone(), window, cx);
        cx.notify();
    }

    fn set_terminal(&mut self, name: Option<SharedString>, cx: &mut Context<Self>) {
        self.library.update(cx, |library, _| {
            library.set_setting("terminal_theme", name.clone().unwrap_or_default())
        });
        theme::set_terminal(name, cx);
        cx.notify();
    }

    fn render_language(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = i18n::current(cx);
        let name = i18n::LANGUAGES.iter().find(|(code, _)| *code == current);
        let this = cx.entity();
        Button::new("language")
            .outline()
            .small()
            .label(name.map_or(current, |(_, name)| name))
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                i18n::LANGUAGES.iter().fold(menu, |menu, &(code, name)| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new(name).checked(code == current).on_click(
                        move |_, window, cx| {
                            this.update(cx, |this, cx| this.set_language(code, window, cx))
                        },
                    ))
                })
            })
    }

    fn render_backup(&self) -> impl IntoElement {
        let (save, load) = (self.library.clone(), self.library.clone());
        h_flex()
            .gap_2()
            .child(
                Button::new("backup-save")
                    .outline()
                    .small()
                    .label(tr!("backup.save"))
                    .dropdown_caret(true)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        [
                            (tr!("backup.save_all"), true),
                            (tr!("backup.save_commands"), false),
                        ]
                        .into_iter()
                        .fold(menu, |menu, (label, everything)| {
                            let library = save.clone();
                            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                backup_view::save(library.clone(), everything, window, cx)
                            }))
                        })
                    }),
            )
            .child(
                Button::new("backup-load")
                    .outline()
                    .small()
                    .label(tr!("backup.load"))
                    .on_click(move |_, window, cx| backup_view::load(load.clone(), window, cx)),
            )
    }

    fn render_interface(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = cx.theme().theme_name().clone();
        let library = self.library.clone();
        Button::new("interface-theme")
            .outline()
            .small()
            .label(current.clone())
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                theme::names(cx).into_iter().fold(
                    menu.scrollable(true).max_h(px(420.)),
                    |menu, name| {
                        let library = library.clone();
                        menu.item(
                            PopupMenuItem::new(name.clone())
                                .checked(name == current)
                                .on_click(move |_, _, cx| {
                                    let size = cx.theme().mono_font_size;
                                    theme::apply(&name, size, cx);
                                    library.update(cx, |library, _| {
                                        library.set_setting("theme", &name)
                                    });
                                }),
                        )
                    },
                )
            })
    }

    fn render_font_size(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let size = f32::from(cx.theme().mono_font_size);
        let step = |id: &'static str, icon: IconName, tip: SharedString, size: f32| {
            let library = self.library.clone();
            Button::new(id)
                .icon(icon)
                .outline()
                .small()
                .tooltip(tip)
                .on_click(move |_, _, cx| save_font_size(size, &library, cx))
        };
        h_flex()
            .gap_2()
            .child(step(
                "smaller",
                IconName::Minus,
                tr!("settings.smaller"),
                size - 1.,
            ))
            .child(
                div()
                    .w(px(44.))
                    .text_center()
                    .text_sm()
                    .child(format!("{size} px")),
            )
            .child(step(
                "larger",
                IconName::Plus,
                tr!("settings.larger"),
                size + 1.,
            ))
    }

    /// Temanın renkleriyle çizilmiş örnek satırı.
    fn render_choice(
        &self,
        label: SharedString,
        name: Option<SharedString>,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected = theme::terminal_name(cx) == name;
        h_flex()
            .id(SharedString::from(format!("terminal-theme-{label}")))
            .test_support()
            .flex_none()
            .w_full()
            .h(px(34.))
            .px_3()
            .gap_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(if selected {
                theme.primary
            } else {
                theme.border
            })
            .bg(palette.background)
            .text_color(palette.foreground)
            .cursor_pointer()
            .hover(|el| el.border_color(theme.primary.opacity(0.6)))
            .child(
                div()
                    .size_4()
                    .flex_none()
                    .when(selected, |el| el.child(Icon::new(IconName::Check).small())),
            )
            .child(div().flex_1().min_w_0().truncate().text_sm().child(label))
            .child(
                h_flex().flex_none().gap_1().children(
                    // Kırmızıdan camgöbeğine altı ana renk.
                    palette.ansi[1..7]
                        .iter()
                        .map(|color| div().size_3().rounded_full().bg(*color)),
                ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.set_terminal(name.clone(), cx)))
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let interface = cx.theme().theme_name().clone();
        let same = theme::palette_of(&interface, cx);
        let row = |label: SharedString| h_flex().justify_between().text_sm().child(label);

        let font = |state: &Entity<FontSelect>| {
            div().w(px(280.)).child(
                Select::new(state)
                    .small()
                    .search_placeholder(tr!("settings.search_font")),
            )
        };

        v_flex()
            .gap_4()
            .child(row(tr!("settings.language")).child(self.render_language(cx)))
            .child(row(tr!("settings.interface_theme")).child(self.render_interface(cx)))
            .child(row(tr!("settings.interface_font")).child(font(&self.interface_font)))
            .child(row(tr!("settings.console_font")).child(font(&self.console_font)))
            .child(row(tr!("settings.console_font_size")).child(self.render_font_size(cx)))
            .child(
                row(tr!("settings.update_check")).child(
                    Switch::new("update-check")
                        .checked(update::enabled(self.library.read(cx)))
                        .on_click(cx.listener(|this, enabled, _, cx| {
                            this.library
                                .update(cx, |library, _| update::set_enabled(library, *enabled));
                            cx.notify();
                        })),
                ),
            )
            .child(
                row(tr!("settings.notify_done")).child(
                    Switch::new("notify-done")
                        .checked(notify_done(self.library.read(cx)))
                        .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                            this.library.update(cx, |library, _| {
                                library.set_setting(NOTIFY_DONE, *enabled)
                            });
                            cx.notify();
                        })),
                ),
            )
            .child(
                row(tr!("settings.notify_sound")).child(
                    Switch::new("notify-sound")
                        .checked(notify_sound(self.library.read(cx)))
                        .disabled(!notify_done(self.library.read(cx)))
                        .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                            this.library.update(cx, |library, _| {
                                library.set_setting(NOTIFY_SOUND, *enabled)
                            });
                            // Açılınca nasıl duyulduğu anlaşılsın.
                            if *enabled {
                                sound::play();
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(row(tr!("backup.label")).child(self.render_backup()))
            .child(self.render_storage(cx))
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_sm().child(tr!("settings.terminal_theme")))
                    .child(
                        v_flex()
                            .id("terminal-themes")
                            .max_h(px(320.))
                            .overflow_y_scroll()
                            .gap_1()
                            .child(self.render_choice(
                                tr!("settings.same_as_interface"),
                                None,
                                &same,
                                cx,
                            ))
                            .children(
                                self.palettes
                                    .iter()
                                    .map(|(name, palette)| {
                                        self.render_choice(
                                            name.clone(),
                                            Some(name.clone()),
                                            palette,
                                            cx,
                                        )
                                        .into_any_element()
                                    })
                                    .collect::<Vec<_>>(),
                            ),
                    ),
            )
    }
}
