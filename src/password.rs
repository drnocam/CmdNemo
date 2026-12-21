//! Parola soran küçük form: kasayı kurar ve açar, yedeği parolalar ve çözer.

use std::rc::Rc;

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        input::{Enter, Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::i18n::tr;

/// Yanlış parolada `false` döner; form uyarır ve açık kalır.
type Check = Rc<dyn Fn(String, &mut Window, &mut App) -> Task<anyhow::Result<bool>>>;
type Done = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct PasswordForm {
    hint: SharedString,
    action: SharedString,
    first: Entity<InputState>,
    /// Yeni parola iki kez yazdırılır.
    again: Option<Entity<InputState>>,
    /// Boş bırakılabilir.
    optional: bool,
    error: Option<SharedString>,
    busy: bool,
    check: Check,
    done: Done,
    _subscriptions: Vec<Subscription>,
}

impl PasswordForm {
    /// Var olan parolayı sorar.
    pub fn ask(
        hint: SharedString,
        action: SharedString,
        check: impl Fn(String, &mut Window, &mut App) -> Task<anyhow::Result<bool>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(hint, action, false, check, window, cx)
    }

    /// Yeni parola belirletir.
    pub fn choose(
        hint: SharedString,
        action: SharedString,
        check: impl Fn(String, &mut Window, &mut App) -> Task<anyhow::Result<bool>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(hint, action, true, check, window, cx)
    }

    fn new(
        hint: SharedString,
        action: SharedString,
        twice: bool,
        check: impl Fn(String, &mut Window, &mut App) -> Task<anyhow::Result<bool>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |placeholder: SharedString| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder(placeholder)
            })
        };
        let first = field(tr!("password.first"));
        let again = twice.then(|| field(tr!("password.again")));
        let subscriptions =
            std::iter::once(&first)
                .chain(&again)
                .map(|input| {
                    cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                        match event {
                            InputEvent::PressEnter { .. } => this.submit(window, cx),
                            InputEvent::Change if this.error.is_some() && !this.busy => {
                                this.error = None;
                                cx.notify();
                            }
                            _ => {}
                        }
                    })
                })
                .collect();
        Self {
            hint,
            action,
            first,
            again,
            optional: false,
            error: None,
            busy: false,
            check: Rc::new(check),
            done: Rc::new(|_, _| {}),
            _subscriptions: subscriptions,
        }
    }

    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let password = self.first.read(cx).value().to_string();
        let again = self.again.as_ref().map(|input| input.read(cx).value());
        self.error = if again.is_some_and(|again| again != password.as_str()) {
            Some(tr!("password.mismatch"))
        } else if password.is_empty() && !self.optional {
            Some(tr!("password.empty"))
        } else {
            None
        };
        cx.notify();
        if self.error.is_some() {
            return;
        }
        self.busy = true;
        let check = (self.check)(password, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let checked = check.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                cx.notify();
                match checked {
                    Ok(true) => {
                        for input in std::iter::once(&this.first).chain(&this.again) {
                            input.update(cx, |input, cx| input.set_value("", window, cx));
                        }
                        let done = this.done.clone();
                        window.defer(cx, move |window, cx| done(window, cx));
                    }
                    Ok(false) => this.error = Some(tr!("password.wrong")),
                    Err(err) => this.error = Some(format!("{err:#}").into()),
                }
            });
        })
        .detach();
    }
}

/// Formu pencerede açar. Parola kabul edilince pencere kapanır ve `done` çalışır.
pub fn open(
    title: SharedString,
    form: Entity<PasswordForm>,
    done: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    form.update(cx, |form, _| {
        form.done = Rc::new(move |window, cx| {
            window.close_dialog(cx);
            done(window, cx);
        })
    });
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            form.read(cx).first.focus_handle(cx).focus(window, cx);
        }
        let submitted = form.clone();
        dialog
            .title(title.clone())
            .w(px(420.))
            .on_ok(move |_, window, cx| {
                submitted.update(cx, |form, cx| form.submit(window, cx));
                false
            })
            .child(form.clone())
    });
}

impl Render for PasswordForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        v_flex()
            .w_full()
            .gap_2()
            // Enter bu formu gönderdi; içinde durduğu pencereyi de onaylamasın.
            .on_action(|_: &Enter, _, _| {})
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .whitespace_normal()
                    .child(self.hint.clone()),
            )
            .child(Input::new(&self.first).small().mask_toggle())
            .children(
                self.again
                    .as_ref()
                    .map(|again| Input::new(again).small().mask_toggle()),
            )
            .when_some(self.error.clone(), |el, error| {
                el.child(div().text_xs().text_color(danger).child(error))
            })
            .child(
                Button::new("password-ok")
                    .primary()
                    .small()
                    .label(self.action.clone())
                    .loading(self.busy)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
    }
}
