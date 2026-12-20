//! Parametrik komutun seçenekleri; builder, form ve zincirde ortak kullanılır.

use std::ops::Range;
use std::rc::Rc;

use cmd_builder_core::{
    Availability, CommandSpec, Group, Opt, Redirect, Select, State, Stderr, Stdout, Text,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _,
        alert::Alert,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        radio::Radio,
        switch::Switch,
        tag::Tag,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::i18n::{self, tr};
use crate::template;
use crate::ui::label;

pub struct ParamChanged;

/// Dosyaya yönlendirmede yol yazılmamışsa konsolda doldurulacak alanlar.
const OUT_FIELD: &str = "{{dosya}}";
const ERR_FIELD: &str = "{{hata}}";

/// Yazı alanının neyi doldurduğu.
#[derive(Clone, Debug, PartialEq)]
enum Slot {
    /// Seçeneğin değerindeki yer tutucu, adıyla.
    Value(String),
    Stdout,
    Stderr,
}

struct Field {
    slot: Slot,
    input: Entity<InputState>,
    _change: Subscription,
}

pub struct ParamEditor {
    spec: CommandSpec,
    state: State,
    show_redirect: bool,
    /// Üzerine gelinen seçenek; bilgi kartı onu, yoksa klavye odağındakini gösterir.
    hovered: Option<String>,
    /// Seçenek satırlarının odağı, `spec.options` sırasıyla.
    rows: Vec<FocusHandle>,
    /// Değer alanları; ilk çizimde, durum dışarıdan değişince yeniden kurulur.
    fields: Option<Vec<Field>>,
}

impl EventEmitter<ParamChanged> for ParamEditor {}

impl ParamEditor {
    /// `show_redirect`: "Çıktı yönlendirme" grubu gösterilsin mi (zincirde düğüm gösterir).
    pub fn new(
        spec: CommandSpec,
        state: State,
        show_redirect: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let rows = spec.options.iter().map(|_| cx.focus_handle()).collect();
        Self {
            spec,
            state,
            show_redirect,
            hovered: None,
            rows,
            fields: None,
        }
    }

    pub fn spec(&self) -> &CommandSpec {
        &self.spec
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Durumu dışarıdan değiştirir; yazı alanları yeni değerlerle kurulur.
    pub fn set_state(&mut self, state: State, cx: &mut Context<Self>) {
        self.fields = None;
        self.apply(state, cx);
    }

    fn apply(&mut self, state: State, cx: &mut Context<Self>) {
        self.state = state;
        cx.emit(ParamChanged);
        cx.notify();
    }

    /// Üretilen tam komut.
    pub fn command(&self) -> String {
        self.spec.build(&self.state)
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut state = self.state.clone();
        self.spec.toggle(&mut state, id);
        self.apply(state, cx);
    }

    fn build_fields(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Field> {
        let mut slots: Vec<Slot> = Vec::new();
        for name in self
            .spec
            .options
            .iter()
            .flat_map(|o| template::names(&o.arg))
        {
            let slot = Slot::Value(name);
            if !slots.contains(&slot) {
                slots.push(slot);
            }
        }
        if self.show_redirect {
            slots.extend([Slot::Stdout, Slot::Stderr]);
        }
        slots
            .into_iter()
            .map(|slot| {
                let (field, value) = match &slot {
                    Slot::Value(name) => (
                        format!("{{{{{name}}}}}"),
                        self.state.values.get(name).cloned(),
                    ),
                    Slot::Stdout => (
                        OUT_FIELD.to_string(),
                        match &self.state.redirect.stdout {
                            Stdout::File(path) | Stdout::Append(path) => Some(path.clone()),
                            _ => None,
                        },
                    ),
                    Slot::Stderr => (
                        ERR_FIELD.to_string(),
                        match &self.state.redirect.stderr {
                            Stderr::File(path) => Some(path.clone()),
                            _ => None,
                        },
                    ),
                };
                // Yer tutucunun kendisi "yazılmamış" demektir; alan boş görünür.
                let value = value.filter(|value| *value != field).unwrap_or_default();
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr!("builder.value_hint", field = field))
                        .default_value(value)
                });
                let target = slot.clone();
                let _change = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = input.read(cx).value().trim().to_string();
                        this.write(&target, text, cx);
                    }
                });
                Field {
                    slot,
                    input,
                    _change,
                }
            })
            .collect()
    }

    /// Alana yazılan kesin değer; boşsa yer tutucu komutta kalır.
    fn write(&mut self, slot: &Slot, text: String, cx: &mut Context<Self>) {
        let mut state = self.state.clone();
        match slot {
            Slot::Value(name) if text.is_empty() => {
                state.values.remove(name);
            }
            Slot::Value(name) => {
                state.values.insert(name.clone(), text);
            }
            Slot::Stdout | Slot::Stderr => self.fill_paths(&mut state.redirect, cx),
        }
        self.apply(state, cx);
    }

    fn input(&self, slot: &Slot) -> Option<&Entity<InputState>> {
        let field = self.fields.iter().flatten().find(|f| f.slot == *slot)?;
        Some(&field.input)
    }

    /// Dosyaya yönlendirmelerin yolunu yazı alanlarından alır.
    fn fill_paths(&self, redirect: &mut Redirect, cx: &App) {
        let text = |slot: Slot, field: &str| {
            let text = self
                .input(&slot)
                .map(|input| input.read(cx).value().trim().to_string())
                .unwrap_or_default();
            if text.is_empty() {
                field.to_string()
            } else {
                text
            }
        };
        if let Stdout::File(path) | Stdout::Append(path) = &mut redirect.stdout {
            *path = text(Slot::Stdout, OUT_FIELD);
        }
        if let Stderr::File(path) = &mut redirect.stderr {
            *path = text(Slot::Stderr, ERR_FIELD);
        }
    }

    /// Açık seçeneğin değer alanları. Aynı adı kullanan seçeneklerin değeri ortaktır;
    /// alan yalnız ilk açık olanda çizilir.
    fn value_inputs(&self, opt: &Opt) -> Vec<Input> {
        if !self.spec.is_on(&self.state, &opt.id) {
            return Vec::new();
        }
        template::names(&opt.arg)
            .into_iter()
            .filter(|name| {
                self.spec
                    .options
                    .iter()
                    .find(|o| {
                        self.spec.is_on(&self.state, &o.id)
                            && template::names(&o.arg).contains(name)
                    })
                    .is_some_and(|first| first.id == opt.id)
            })
            .filter_map(|name| self.input(&Slot::Value(name)))
            .map(|input| Input::new(input).small().cleanable(true))
            .collect()
    }

    fn redirect_handler(&self, cx: &mut Context<Self>) -> OnRedirect {
        let weak = cx.entity().downgrade();
        Rc::new(move |redirect: Redirect, _: &mut Window, cx: &mut App| {
            weak.update(cx, |this, cx| {
                let mut state = this.state.clone();
                state.redirect = redirect;
                this.fill_paths(&mut state.redirect, cx);
                this.apply(state, cx);
            })
            .ok();
        })
    }

    fn group_view(&self, group: &Group, lang: &str, cx: &mut Context<Self>) -> AnyElement {
        let mut head = h_flex().gap_2().items_center().child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(group.label.get(lang).to_string()),
        );
        if group.required {
            head = head.child(
                Tag::warning()
                    .outline()
                    .small()
                    .child(tr!("builder.required")),
            );
        }
        let mut body = v_flex().gap_1();
        if group.select == Select::One && !group.required {
            body = body.child(self.none_row(group, cx));
        }
        for opt in self.spec.options_in(&group.id) {
            body = body.child(self.option_row(opt, group.select, lang, cx));
        }
        v_flex()
            .w_full()
            .gap_1()
            .child(head)
            .child(body)
            .into_any_element()
    }

    /// Tek seçimli, zorunlu olmayan gruplarda "Yok" radyosu.
    fn none_row(&self, group: &Group, cx: &mut Context<Self>) -> AnyElement {
        let none_on = !self
            .spec
            .options_in(&group.id)
            .any(|opt| self.spec.is_on(&self.state, &opt.id));
        let id = group.id.clone();
        Radio::new(SharedString::from(format!("param-none-{}", group.id)))
            .checked(none_on)
            .label(tr!("builder.none"))
            .on_click(cx.listener(move |this, _: &bool, _, cx| {
                let mut state = this.state.clone();
                this.spec.clear_group(&mut state, &id);
                this.apply(state, cx);
            }))
            .into_any_element()
    }

    fn option_row(
        &self,
        opt: &Opt,
        select: Select,
        lang: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let availability = self.spec.availability(&self.state, &opt.id);
        let on = self.spec.is_on(&self.state, &opt.id);
        let open = availability == Availability::Open;
        let mark_id = SharedString::from(format!("param-mark-{}", opt.id));
        let text = h_flex()
            .gap_2()
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(opt.flags()),
            )
            .child(opt.label.get(lang).to_string());
        let id = opt.id.clone();
        let click = cx.listener(move |this, _: &bool, _, cx| this.toggle(&id, cx));
        let mark = match select {
            Select::One => Radio::new(mark_id)
                .checked(on)
                .disabled(!open)
                .child(text)
                .on_click(click)
                .into_any_element(),
            Select::Many => Checkbox::new(mark_id)
                .checked(on)
                .disabled(!open)
                .child(text)
                .on_click(click)
                .into_any_element(),
        };
        let hover_id = opt.id.clone();
        let hover_change = cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.hovered = Some(hover_id.clone());
            } else if this.hovered.as_ref() == Some(&hover_id) {
                this.hovered = None;
            }
            cx.notify();
        });
        let row = self
            .spec
            .options
            .iter()
            .position(|known| known.id == opt.id);
        // Devre dışı seçenekte de üzerine gelince bilgi çıkar: dinleyici sarmalayıcıda.
        div()
            .id(SharedString::from(format!("param-wrap-{}", opt.id)))
            .w_full()
            .when_some(row.and_then(|ix| self.rows.get(ix)), |el, focus| {
                el.track_focus(focus)
            })
            .on_hover(hover_change)
            .child(mark)
            .children(
                self.value_inputs(opt)
                    .into_iter()
                    .map(|input| div().pl_6().pt_1().pb_1().child(input)),
            )
            .into_any_element()
    }

    /// Seçeneğin bilgi kartı; yerleşim zıplamasın diye yüksekliği sabittir.
    fn info_card(&self, lang: &str, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (muted, mono, warning, border) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.mono_font_family.clone(),
                theme.warning,
                theme.border,
            )
        };
        let card = v_flex()
            .w_full()
            .h(px(132.))
            .overflow_hidden()
            .gap_1()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(border)
            .text_sm();
        let focused = || {
            let ix = self
                .rows
                .iter()
                .position(|row| row.contains_focused(window, cx))?;
            self.spec.options.get(ix)
        };
        let hovered = self.hovered.as_deref().and_then(|id| self.spec.option(id));
        let Some(opt) = hovered.or_else(focused) else {
            return card
                .child(div().text_color(muted).child(tr!("builder.info_idle")))
                .into_any_element();
        };
        let mut card = card.child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(opt.label.get(lang).to_string()),
                )
                .child(div().font_family(mono).text_color(muted).child(opt.flags())),
        );
        let help = opt.help.get(lang);
        if !help.is_empty() {
            card = card.child(div().child(help.to_string()));
        }
        let note = opt.note.get(lang);
        if !note.is_empty() {
            card = card.child(div().text_color(muted).child(note.to_string()));
        }
        let reason: Option<&Text> = match self.spec.availability(&self.state, &opt.id) {
            Availability::Open => None,
            Availability::Required(text) | Availability::Disabled(text) => Some(text),
        };
        if let Some(reason) = reason {
            let text = reason.get(lang);
            if !text.is_empty() {
                card = card.child(div().text_color(warning).child(text.to_string()));
            }
        }
        card.into_any_element()
    }
}

impl Render for ParamEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.fields.is_none() {
            self.fields = Some(self.build_fields(window, cx));
        }
        let lang = i18n::current(cx);
        // Dar yerde gruplar alt alta, geniş yerde iki sütun.
        let mut groups = h_flex().w_full().flex_wrap().items_start().gap_3();
        for group in &self.spec.groups {
            let view = self.group_view(group, lang, cx);
            groups = groups.child(div().flex_1().min_w(px(290.)).child(view));
        }
        let mut root = v_flex().w_full().gap_3();
        if self.spec.sudo {
            let weak = cx.entity().downgrade();
            root = root.child(sudo_row(
                "param-sudo",
                tr!("builder.sudo"),
                tr!("builder.sudo_hint"),
                self.state.sudo,
                move |on, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        let mut state = this.state.clone();
                        state.sudo = on;
                        this.apply(state, cx);
                    });
                },
                cx,
            ));
        }
        root = root.child(groups);
        root = root.child(self.info_card(lang, window, cx));
        for (ix, warning) in self.spec.warnings(&self.state).into_iter().enumerate() {
            root = root.child(Alert::warning(
                ("param-warning", ix),
                warning.get(lang).to_string(),
            ));
        }
        if self.show_redirect {
            root = root.child(redirect_view(
                "param-redirect",
                &self.state.redirect,
                self.redirect_handler(cx),
                cx,
            ));
            let paths = [
                (
                    Slot::Stdout,
                    tr!("builder.stdout"),
                    self.state.redirect.writes_file(),
                ),
                (
                    Slot::Stderr,
                    tr!("builder.stderr"),
                    matches!(self.state.redirect.stderr, Stderr::File(_)),
                ),
            ];
            for (slot, title, shown) in paths {
                if let Some(input) = self.input(&slot).filter(|_| shown) {
                    let field = label(
                        SharedString::from(format!("{title}: {}", tr!("chain.path"))),
                        cx,
                    );
                    root = root.child(field.child(Input::new(input).small().cleanable(true)));
                }
            }
        }
        root
    }
}

type Apply<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;
pub type OnRedirect = Apply<Redirect>;

/// stdout/stderr seçicileri, yan yana.
pub fn redirect_view(
    id: &'static str,
    redirect: &Redirect,
    on_change: OnRedirect,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    // Dosya yolu, "yaz" ile "ekle" arasında geçince korunur.
    let file = match &redirect.stdout {
        Stdout::File(path) | Stdout::Append(path) => path.clone(),
        _ => OUT_FIELD.to_string(),
    };
    let err_file = match &redirect.stderr {
        Stderr::File(path) => path.clone(),
        _ => ERR_FIELD.to_string(),
    };

    let stdout_items = vec![
        (Stdout::Screen, tr!("builder.out_screen"), String::new()),
        (
            Stdout::File(file.clone()),
            tr!("builder.out_file"),
            format!("> {file}"),
        ),
        (
            Stdout::Append(file.clone()),
            tr!("builder.out_append"),
            format!(">> {file}"),
        ),
        (
            Stdout::Null,
            tr!("builder.out_null"),
            ">/dev/null".to_string(),
        ),
    ];
    let base = redirect.clone();
    let on_out = on_change.clone();
    let stdout_apply: Apply<Stdout> = Rc::new(move |value, window, cx| {
        let mut next = base.clone();
        next.stdout = value;
        on_out(next, window, cx);
    });
    let stdout_row = choice_row(id, "out", stdout_items, &redirect.stdout, stdout_apply, cx);

    let stderr_items = vec![
        (Stderr::Screen, tr!("builder.out_screen"), String::new()),
        (
            Stderr::WithStdout,
            tr!("builder.err_with_out"),
            "2>&1".to_string(),
        ),
        (
            Stderr::File(err_file.clone()),
            tr!("builder.out_file"),
            format!("2> {err_file}"),
        ),
        (
            Stderr::Null,
            tr!("builder.out_null"),
            "2>/dev/null".to_string(),
        ),
    ];
    let base = redirect.clone();
    let on_err = on_change.clone();
    let stderr_apply: Apply<Stderr> = Rc::new(move |value, window, cx| {
        let mut next = base.clone();
        next.stderr = value;
        on_err(next, window, cx);
    });
    let stderr_row = choice_row(id, "err", stderr_items, &redirect.stderr, stderr_apply, cx);

    let silence = Button::new(SharedString::from(format!("{id}-silent")))
        .small()
        .outline()
        .label(tr!("builder.silence"))
        .on_click(move |_, window, cx| on_change(Redirect::silent(), window, cx));

    let column = |title: SharedString, row: AnyElement| {
        v_flex()
            .flex_1()
            .min_w(px(260.))
            .gap_1()
            .child(div().text_sm().text_color(muted).child(title))
            .child(row)
    };
    v_flex()
        .w_full()
        .gap_2()
        .child(
            h_flex()
                .justify_between()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tr!("builder.redirect_title")),
                )
                .child(silence),
        )
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_start()
                .gap_3()
                .child(column(tr!("builder.stdout"), stdout_row))
                .child(column(tr!("builder.stderr"), stderr_row)),
        )
        .into_any_element()
}

/// Tek seçimli yönlendirme radyoları: açıklama ve karşılığı olan kabuk yazımı.
fn choice_row<T: Clone + PartialEq + 'static>(
    id: &'static str,
    group: &'static str,
    items: Vec<(T, SharedString, String)>,
    current: &T,
    apply: Apply<T>,
    cx: &App,
) -> AnyElement {
    let mut col = v_flex().gap_1();
    for (ix, (value, label, code)) in items.into_iter().enumerate() {
        let checked = value == *current;
        let apply = apply.clone();
        let text = h_flex().gap_2().child(label).child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .child(code),
        );
        col = col.child(
            Radio::new(SharedString::from(format!("{id}-{group}-{ix}")))
                .checked(checked)
                .child(text)
                .on_click(move |_, window, cx| apply(value.clone(), window, cx)),
        );
    }
    col.into_any_element()
}

/// "sudo" anahtarı: çerçeveli satırda adı ve ne yaptığı.
pub fn sudo_row(
    id: &'static str,
    title: SharedString,
    hint: SharedString,
    on: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .w_full()
        .gap_3()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .border_1()
        .border_color(if on { theme.warning } else { theme.border })
        .child(
            v_flex().flex_1().min_w_0().child(title.clone()).child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            ),
        )
        .child(
            Switch::new(id)
                .accessibility_label(title)
                .checked(on)
                .on_click(move |on, window, cx| on_change(*on, window, cx)),
        )
        .into_any_element()
}

/// Yer tutucuları vurgulanmış, tek aralıklı komut metni.
pub fn command_text(command: &str, cx: &App) -> AnyElement {
    let style = field_highlight(cx);
    let highlights: Vec<(Range<usize>, HighlightStyle)> = template::fields(command)
        .into_iter()
        .map(|range| (range, style))
        .collect();
    div()
        .font_family(cx.theme().mono_font_family.clone())
        .child(StyledText::new(command.to_string()).with_highlights(highlights))
        .into_any_element()
}

/// Doldurulacak alanların vurgusu (panel.rs ile aynı).
fn field_highlight(cx: &App) -> HighlightStyle {
    let theme = cx.theme();
    HighlightStyle {
        color: Some(theme.warning),
        background_color: Some(theme.warning.opacity(0.25)),
        ..Default::default()
    }
}
