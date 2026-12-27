//! Kasanın arayüzü: parola kapısı, şifre listesi ve şifre formu.

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariant, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use zeroize::Zeroizing;

use crate::{
    fuzzy,
    i18n::{Language, tr},
    notice::{self, Notification},
    password::{self, PasswordForm},
    ui::label,
    vault::{Secret, Status, Vault},
};

/// Kasa kapalıyken parola sorar, yoksa kurdurur. Açıkken boştur.
pub struct Gate {
    vault: Entity<Vault>,
    status: Status,
    form: Entity<PasswordForm>,
    _subscriptions: [Subscription; 2],
}

impl Gate {
    pub fn new(vault: Entity<Vault>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let status = vault.read(cx).status();
        Self {
            form: gate_form(&vault, window, cx),
            status,
            _subscriptions: [
                cx.observe_in(&vault, window, |this, vault, window, cx| {
                    let status = vault.read(cx).status();
                    if this.status != status {
                        this.status = status;
                        this.form = gate_form(&vault, window, cx);
                        cx.notify();
                    }
                }),
                cx.observe_global_in::<Language>(window, |this, window, cx| {
                    this.form = gate_form(&this.vault, window, cx);
                    cx.notify();
                }),
            ],
            vault,
        }
    }
}

fn gate_form(vault: &Entity<Vault>, window: &mut Window, cx: &mut App) -> Entity<PasswordForm> {
    let missing = vault.read(cx).status() == Status::Missing;
    let vault = vault.clone();
    let unlock = move |password: String, _: &mut Window, cx: &mut App| {
        vault.update(cx, |vault, cx| vault.unlock(password, cx))
    };
    cx.new(|cx| {
        if missing {
            PasswordForm::choose(
                tr!("vault.create_hint"),
                tr!("vault.create"),
                unlock,
                window,
                cx,
            )
        } else {
            PasswordForm::ask(
                tr!("vault.unlock_hint"),
                tr!("vault.unlock"),
                unlock,
                window,
                cx,
            )
        }
    })
}

impl Render for Gate {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let vault = self.vault.clone();
        v_flex()
            .w_full()
            .gap_2()
            .when(self.status != Status::Open, |el| {
                el.child(self.form.clone())
            })
            .when(self.status == Status::Locked, |el| {
                el.child(
                    Button::new("vault-forgot")
                        .ghost()
                        .small()
                        .label(tr!("vault.forgot"))
                        .on_click(move |_, window, cx| confirm_reset(vault.clone(), window, cx)),
                )
            })
    }
}

fn confirm_reset(vault: Entity<Vault>, window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let vault = vault.clone();
        dialog
            .title(tr!("vault.reset_title"))
            .description(tr!("vault.reset_text"))
            .confirm()
            .ok_text(tr!("vault.reset"))
            .ok_variant(ButtonVariant::Danger)
            .cancel_text(tr!("common.cancel"))
            .on_ok(move |_, _, cx| {
                vault.update(cx, |vault, cx| vault.reset(cx));
                true
            })
    });
}

fn change_password(vault: Entity<Vault>, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| {
        PasswordForm::choose(
            tr!("vault.change_hint"),
            tr!("vault.change_action"),
            move |password, _, cx| {
                vault.update(cx, |vault, cx| vault.change_password(password, cx))
            },
            window,
            cx,
        )
    });
    password::open(
        tr!("vault.change_title"),
        form,
        |window, cx| {
            notice::push(window, Notification::success(tr!("vault.changed")), cx);
        },
        window,
        cx,
    );
}

pub enum SecretsEvent {
    /// Metni etkin terminale yapıştırır; `enter` ise ardından Enter'a basar.
    Paste {
        text: Zeroizing<String>,
        enter: bool,
    },
}

pub struct SecretsPanel {
    vault: Entity<Vault>,
    gate: Entity<Gate>,
    /// Komut panelinin arama kutusu; şifre adlarını da süzer.
    search: Entity<InputState>,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<SecretsEvent> for SecretsPanel {}

impl SecretsPanel {
    pub fn new(
        vault: Entity<Vault>,
        search: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            gate: cx.new(|cx| Gate::new(vault.clone(), window, cx)),
            _subscriptions: [
                cx.observe(&vault, |_, _, cx| cx.notify()),
                cx.observe(&search, |_, _, cx| cx.notify()),
            ],
            vault,
            search,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn is_open(&self, cx: &App) -> bool {
        self.vault.read(cx).status() == Status::Open
    }

    pub fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        open_form(self.vault.clone(), Secret::default(), window, cx);
    }

    fn edit(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(secret) = self.vault.read(cx).secret(id).cloned() {
            open_form(self.vault.clone(), secret, window, cx);
        }
    }

    fn paste(&mut self, id: i64, user: bool, enter: bool, cx: &mut Context<Self>) {
        self.vault.update(cx, |vault, cx| vault.touch(cx));
        let Some(text) = self.vault.read(cx).secret(id).map(|secret| {
            Zeroizing::new(if user {
                secret.user.clone()
            } else {
                secret.password.clone()
            })
        }) else {
            return;
        };
        cx.emit(SecretsEvent::Paste { text, enter });
    }

    fn confirm_delete(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.vault.read(cx).secret(id).map(|s| s.name.clone()) else {
            return;
        };
        let vault = self.vault.clone();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let vault = vault.clone();
            dialog
                .title(tr!("vault.delete_title", name = name))
                .description(tr!("vault.delete_text"))
                .confirm()
                .ok_text(tr!("common.delete"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(tr!("common.cancel"))
                .on_ok(move |_, _, cx| {
                    vault.update(cx, |vault, cx| vault.delete(id, cx));
                    true
                })
        });
    }

    pub fn lock_button(&self) -> impl IntoElement + use<> {
        let vault = self.vault.clone();
        Button::new("vault-lock")
            .icon(Lucide::Lock)
            .outline()
            .small()
            .label(tr!("vault.lock"))
            .tooltip(tr!("vault.lock_hint"))
            .on_click(move |_, _, cx| vault.update(cx, |vault, cx| vault.lock(cx)))
    }

    /// Kasanın kendisiyle ilgili işlemler; yalnız kasa açıkken gösterilir.
    pub fn menu(&self) -> impl IntoElement + use<> {
        let vault = self.vault.clone();
        Button::new("vault-more")
            .icon(IconName::EllipsisVertical)
            .ghost()
            .small()
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let (change, reset) = (vault.clone(), vault.clone());
                menu.item(
                    PopupMenuItem::new(tr!("vault.change"))
                        .icon(Lucide::KeyRound)
                        .on_click(move |_, window, cx| change_password(change.clone(), window, cx)),
                )
                .item(
                    PopupMenuItem::new(tr!("vault.reset_menu"))
                        .icon(Lucide::Trash)
                        .on_click(move |_, window, cx| confirm_reset(reset.clone(), window, cx)),
                )
            })
    }

    fn render_row(
        &self,
        id: i64,
        name: SharedString,
        user: SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let this = cx.entity().downgrade();
        let has_user = !user.is_empty();
        h_flex()
            .id(("secret", id as u64))
            .test_support()
            .flex_none()
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .cursor_pointer()
            .hover(|el| el.bg(theme.list_hover))
            .child(
                Icon::new(Lucide::KeyRound)
                    .small()
                    .text_color(theme.muted_foreground),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().truncate().child(name))
                    .when(has_user, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(user),
                        )
                    }),
            )
            .child(
                Button::new("secret-paste")
                    .icon(Lucide::ClipboardPaste)
                    .ghost()
                    .small()
                    .tooltip(tr!("vault.paste"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.paste(id, false, false, cx);
                    })),
            )
            .child(
                Button::new("secret-run")
                    .icon(Icon::new(Lucide::Play).text_color(theme.success))
                    .ghost()
                    .small()
                    .tooltip(tr!("vault.run"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.paste(id, false, true, cx);
                    })),
            )
            .child(
                div()
                    .id("secret-menu")
                    // Menü düğmesi satırın yapıştırmasını tetiklemesin.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new("secret-more")
                            .icon(IconName::EllipsisVertical)
                            .ghost()
                            .small()
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                let (paste, edit, delete) =
                                    (this.clone(), this.clone(), this.clone());
                                menu.when(has_user, |menu| {
                                    menu.item(PopupMenuItem::new(tr!("vault.paste_user")).on_click(
                                        move |_, _, cx| {
                                            let _ = paste.update(cx, |this, cx| {
                                                this.paste(id, true, false, cx)
                                            });
                                        },
                                    ))
                                })
                                .item(PopupMenuItem::new(tr!("command.edit")).on_click(
                                    move |_, window, cx| {
                                        let _ =
                                            edit.update(cx, |this, cx| this.edit(id, window, cx));
                                    },
                                ))
                                .item(
                                    PopupMenuItem::new(tr!("common.delete")).on_click(
                                        move |_, window, cx| {
                                            let _ = delete.update(cx, |this, cx| {
                                                this.confirm_delete(id, window, cx)
                                            });
                                        },
                                    ),
                                )
                            }),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.paste(id, false, false, cx)))
    }
}

impl Render for SecretsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_open(cx) {
            return div()
                .size_full()
                .p_4()
                .child(self.gate.clone())
                .into_any_element();
        }
        let query = fuzzy::fold(self.search.read(cx).value().trim());
        let vault = self.vault.read(cx);
        let empty = vault.secrets().is_empty();
        let rows: Vec<(i64, SharedString, SharedString)> = vault
            .secrets()
            .iter()
            .filter(|secret| {
                fuzzy::fold(&secret.name).contains(&query)
                    || fuzzy::fold(&secret.user).contains(&query)
            })
            .map(|secret| {
                (
                    secret.id,
                    secret.name.clone().into(),
                    secret.user.clone().into(),
                )
            })
            .collect();
        if rows.is_empty() {
            return div()
                .size_full()
                .p_6()
                .text_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(if empty {
                    tr!("vault.none")
                } else {
                    tr!("vault.no_match")
                })
                .into_any_element();
        }
        div()
            .relative()
            .size_full()
            .child(
                v_flex()
                    .id("secrets")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(
                        rows.into_iter()
                            .map(|(id, name, user)| {
                                self.render_row(id, name, user, cx).into_any_element()
                            })
                            .collect::<Vec<_>>(),
                    ),
            )
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }
}

struct SecretForm {
    vault: Entity<Vault>,
    id: i64,
    name: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    error: Option<SharedString>,
}

fn open_form(vault: Entity<Vault>, secret: Secret, window: &mut Window, cx: &mut App) {
    let title = if secret.id == 0 {
        tr!("vault.new")
    } else {
        tr!("vault.edit_title")
    };
    let form = cx.new(|cx| {
        let mut field = |hint: SharedString, value: &str, masked: bool| {
            let value = value.to_string();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(masked)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        SecretForm {
            name: field(tr!("vault.name_hint"), &secret.name, false),
            user: field(tr!("vault.user_hint"), &secret.user, false),
            password: field(SharedString::default(), &secret.password, true),
            vault,
            id: secret.id,
            error: None,
        }
    });
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            form.read(cx).name.focus_handle(cx).focus(window, cx);
        }
        let (on_ok, on_click) = (form.clone(), form.clone());
        dialog
            .title(title.clone())
            .w(px(440.))
            .overlay_closable(false)
            .on_ok(move |_, _, cx| on_ok.update(cx, |form, cx| form.submit(cx)))
            .child(form.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel")
                            .outline()
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("save")
                            .primary()
                            .label(tr!("form.save"))
                            .on_click(move |_, window, cx| {
                                if on_click.update(cx, |form, cx| form.submit(cx)) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
}

impl SecretForm {
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let secret = Secret {
            id: self.id,
            name: self.name.read(cx).value().trim().to_string(),
            user: self.user.read(cx).value().trim().to_string(),
            password: self.password.read(cx).value().to_string(),
        };
        self.error = if secret.name.is_empty() || secret.password.is_empty() {
            Some(tr!("vault.incomplete"))
        } else {
            self.vault
                .update(cx, |vault, cx| vault.save(secret, cx))
                .err()
                .map(|err| format!("{err:#}").into())
        };
        cx.notify();
        self.error.is_none()
    }
}

impl Render for SecretForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        v_flex()
            .gap_4()
            .child(label(tr!("vault.name"), cx).child(Input::new(&self.name)))
            .child(label(tr!("vault.user"), cx).child(Input::new(&self.user)))
            .child(label(tr!("vault.password"), cx).child(Input::new(&self.password).mask_toggle()))
            .when_some(self.error.clone(), |el, error| {
                el.child(div().text_xs().text_color(danger).child(error))
            })
    }
}
