//! Yapay zekâ bağlantı ayarları penceresi.

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use zeroize::Zeroizing;

use crate::{
    ai::{self, Choice, Config, Kind, PRESETS, Preset},
    i18n::tr,
    library::Library,
    ui::label,
    vault::{Secret, Status, Vault},
    vault_view::Gate,
};

struct AiForm {
    library: Entity<Library>,
    vault: Entity<Vault>,
    gate: Entity<Gate>,
    preset: &'static Preset,
    kind: Kind,
    url: Entity<InputState>,
    model: Entity<InputState>,
    key: Entity<InputState>,
    /// Hizmetten alınan model adları.
    models: Vec<String>,
    fetching: Option<Task<()>>,
    error: Option<SharedString>,
    _vault: Subscription,
}

pub fn open(library: Entity<Library>, vault: Entity<Vault>, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| AiForm::new(library, vault, window, cx));
    window.open_dialog(cx, move |dialog, window, _| {
        let max_h = window.viewport_size().height - px(210.);
        let (on_ok, on_click) = (form.clone(), form.clone());
        dialog
            .title(tr!("ai.setup_title"))
            .w(px(520.))
            .overlay_closable(false)
            .on_ok(move |_, _, cx| on_ok.update(cx, |form, cx| form.submit(cx)))
            .child(
                div()
                    .id("ai-form-body")
                    .max_h(max_h)
                    .overflow_y_scroll()
                    .child(form.clone()),
            )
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

impl AiForm {
    fn new(
        library: Entity<Library>,
        vault: Entity<Vault>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let choice = Choice::load(library.read(cx));
        let preset = Preset::find(choice.as_ref().map_or("", |choice| choice.preset));
        let (kind, url, model) = match choice {
            Some(choice) => (choice.kind, choice.url, choice.model),
            None => (preset.kind, preset.url.into(), preset.model.into()),
        };
        let field = |value: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        Self {
            gate: cx.new(|cx| Gate::new(vault.clone(), window, cx)),
            _vault: cx.observe(&vault, |_, _, cx| cx.notify()),
            preset,
            kind,
            url: field(url, window, cx),
            model: field(model, window, cx),
            key: cx.new(|cx| InputState::new(window, cx).masked(true)),
            library,
            vault,
            models: Vec::new(),
            fetching: None,
            error: None,
        }
    }

    fn set_preset(&mut self, preset: &'static Preset, window: &mut Window, cx: &mut Context<Self>) {
        self.preset = preset;
        self.kind = preset.kind;
        for (input, value) in [
            (&self.url, preset.url),
            (&self.model, preset.model),
            (&self.key, ""),
        ] {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.models.clear();
        self.fetching = None;
        self.error = None;
        cx.notify();
    }

    fn saved_key(&self, cx: &App) -> Option<i64> {
        ai::saved_key(self.library.read(cx), self.preset.id)
    }

    fn typed_key(&self, cx: &App) -> Option<Zeroizing<String>> {
        let key = self.key.read(cx).value().trim().to_string();
        (!key.is_empty()).then(|| Zeroizing::new(key))
    }

    /// Kasa, yazılan anahtarı saklamak ya da kayıtlı olanı okumak için gerekli mi?
    fn needs_vault(&self, cx: &App) -> bool {
        match self.vault.read(cx).status() {
            Status::Open => false,
            Status::Locked => self.typed_key(cx).is_some() || self.saved_key(cx).is_some(),
            Status::Missing => self.typed_key(cx).is_some(),
        }
    }

    fn choice(&self, cx: &App) -> Choice {
        Choice {
            preset: self.preset.id,
            kind: self.kind,
            url: self.url.read(cx).value().trim().to_string(),
            model: self.model.read(cx).value().trim().to_string(),
            key: self.saved_key(cx),
        }
    }

    fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.choice(cx);
        let config = match self.typed_key(cx) {
            Some(key) => Some(Config {
                key: Some(key),
                ..Choice {
                    key: None,
                    ..choice
                }
                .config(self.vault.read(cx))
                .expect("anahtarsız seçim kasa istemez")
            }),
            None => choice.config(self.vault.read(cx)),
        };
        let Some(config) = config else {
            self.error = Some(tr!("ai.unlock_first"));
            cx.notify();
            return;
        };
        self.error = None;
        let work = cx.background_spawn(async move { ai::models(&config) });
        self.fetching = Some(cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.fetching = None;
                match found {
                    Ok(models) => {
                        let empty = this.model.read(cx).value().trim().is_empty();
                        if let Some(first) = models.first().filter(|_| empty) {
                            let first = first.clone();
                            this.model
                                .update(cx, |input, cx| input.set_value(first, window, cx));
                        }
                        if models.is_empty() {
                            this.error = Some(tr!("ai.no_models"));
                        }
                        this.models = models;
                    }
                    Err(err) => this.error = Some(format!("{err:#}").into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        self.error = self.save(cx).err();
        cx.notify();
        self.error.is_none()
    }

    fn save(&mut self, cx: &mut Context<Self>) -> Result<(), SharedString> {
        let mut choice = self.choice(cx);
        if !(choice.url.starts_with("http://") || choice.url.starts_with("https://")) {
            return Err(tr!("ai.bad_url"));
        }
        if choice.model.is_empty() {
            return Err(tr!("ai.model_missing"));
        }
        if let Some(key) = self.typed_key(cx) {
            if self.vault.read(cx).status() != Status::Open {
                return Err(tr!("ai.unlock_first"));
            }
            let vault = self.vault.read(cx);
            // Silinmiş kaydın kimliği başkasına verilmiş olabilir; ancak kendi adıyla güncellenir.
            let name = tr!("ai.key_name", service = self.preset.label()).to_string();
            let id = choice
                .key
                .filter(|id| vault.secret(*id).is_some_and(|old| old.name == name))
                .unwrap_or(0);
            let secret = Secret {
                id,
                name,
                user: String::new(),
                password: key.to_string(),
            };
            let id = self
                .vault
                .update(cx, |vault, cx| vault.save(secret, cx))
                .map_err(|err| SharedString::from(format!("{err:#}")))?;
            choice.key = Some(id);
        }
        self.library.update(cx, |library, cx| {
            choice.save(library);
            cx.notify();
        });
        Ok(())
    }

    fn render_preset(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let current = self.preset.id;
        Button::new("ai-preset")
            .outline()
            .small()
            .label(self.preset.label())
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                PRESETS.iter().fold(menu, |menu, preset| {
                    let this = this.clone();
                    menu.item(
                        PopupMenuItem::new(preset.label())
                            .checked(preset.id == current)
                            .on_click(move |_, window, cx| {
                                let _ =
                                    this.update(cx, |this, cx| this.set_preset(preset, window, cx));
                            }),
                    )
                })
            })
    }

    /// Yalnız "Diğer" hizmette sorulur.
    fn render_kind(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, name: SharedString, kind: Kind, cx: &mut Context<Self>| {
            Button::new(id)
                .small()
                .label(name)
                .map(|b| {
                    if self.kind == kind {
                        b.primary()
                    } else {
                        b.outline()
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.kind = kind;
                    cx.notify();
                }))
        };
        h_flex()
            .gap_2()
            .child(button(
                "ai-kind-openai",
                tr!("ai.kind_openai"),
                Kind::OpenAi,
                cx,
            ))
            .child(button(
                "ai-kind-claude",
                tr!("ai.kind_claude"),
                Kind::Claude,
                cx,
            ))
    }

    fn render_model(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let models = self.models.clone();
        let fetching = self.fetching.is_some();
        h_flex()
            .gap_2()
            .child(div().flex_1().min_w_0().child(Input::new(&self.model)))
            .when(!models.is_empty(), |el| {
                el.child(
                    Button::new("ai-models")
                        .outline()
                        .label(tr!("ai.pick_model"))
                        .dropdown_caret(true)
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            models.iter().fold(
                                menu.scrollable(true).max_h(px(320.)),
                                |menu, name| {
                                    let (this, value) = (this.clone(), name.clone());
                                    menu.item(PopupMenuItem::new(name.clone()).on_click(
                                        move |_, window, cx| {
                                            let value = value.clone();
                                            let _ = this.update(cx, |this, cx| {
                                                this.model.update(cx, |input, cx| {
                                                    input.set_value(value, window, cx)
                                                })
                                            });
                                        },
                                    ))
                                },
                            )
                        }),
                )
            })
            .when(self.models.is_empty(), |el| {
                el.child(
                    Button::new("ai-fetch")
                        .outline()
                        .label(tr!("ai.fetch_models"))
                        .loading(fetching)
                        .disabled(fetching)
                        .on_click(cx.listener(|this, _, window, cx| this.fetch(window, cx))),
                )
            })
    }
}

impl Render for AiForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let hint = |text: SharedString| {
            div()
                .text_xs()
                .text_color(muted)
                .whitespace_normal()
                .child(text)
        };
        let key_hint = if self.saved_key(cx).is_some() {
            tr!("ai.key_saved")
        } else if self.preset.id == "claude" {
            tr!("ai.key_claude")
        } else {
            tr!("ai.key_hint")
        };
        v_flex()
            .gap_4()
            .child(hint(tr!("ai.privacy")))
            .child(
                label(tr!("ai.service"), cx)
                    .items_start()
                    .child(self.render_preset(cx)),
            )
            .when(self.preset.id == "custom", |el| {
                el.child(label(tr!("ai.kind"), cx).child(self.render_kind(cx)))
            })
            .child(label(tr!("ai.url"), cx).child(Input::new(&self.url)))
            .child(
                label(tr!("ai.key"), cx)
                    .child(Input::new(&self.key).mask_toggle())
                    .child(hint(key_hint)),
            )
            .when(self.needs_vault(cx), |el| {
                el.child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(hint(tr!("ai.key_in_vault")))
                        .child(self.gate.clone()),
                )
            })
            .child(label(tr!("ai.model"), cx).child(self.render_model(cx)))
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(danger)
                        .whitespace_normal()
                        .child(error),
                )
            })
    }
}
