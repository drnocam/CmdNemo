//! Parametrik kodlar sayfası: tanımlar ve kategoriler.

use std::rc::Rc;

use cmd_builder_core::{CommandSpec, builtin_specs};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    builder::param::{self, ParamEditor},
    fuzzy::{self, Field},
    i18n::{self, tr},
    library::Library,
    man_import, seed,
    spec_form::{SpecForm, SpecFormChanged},
};

/// Yeni tanımın başlangıç metni; geçerli, bir grup ve bir seçenek içerir.
const SAMPLE: &str = r#"{
  "id": "yeni-tanim",
  "program": "ornek",
  "name": { "tr": "Yeni tanım", "en": "New definition" },
  "groups": [
    { "id": "secenek", "label": { "tr": "Seçenek", "en": "Option" }, "select": "many" }
  ],
  "options": [
    { "id": "ornek-secenek", "group": "secenek", "short": "-x", "label": { "tr": "Seçenek", "en": "Option" }, "place": "middle" }
  ]
}"#;

#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Defs,
    Cats,
}

/// Tanımın sağdaki görünümü.
#[derive(Clone, Copy, PartialEq)]
enum View {
    Form,
    Preview,
    Source,
}

const VIEWS: [View; 3] = [View::Form, View::Preview, View::Source];

/// Onaydan sonra gidilecek tanım ya da yeni tanım.
#[derive(Clone)]
enum Next {
    New,
    Man,
    Spec(String),
}

/// Onaylanan işlem.
type Action = Rc<dyn Fn(&mut SpecPage, &mut Window, &mut Context<SpecPage>)>;

pub struct SpecPage {
    library: Entity<Library>,
    pane: Pane,
    query: Entity<InputState>,
    view: View,
    form: Entity<SpecForm>,
    /// Tanımın JSON metni; görsel düzenleyici de kaynak alanı da bunu yazar.
    source: String,
    /// Kaynak alanı; yalnız açılırken metinle eşitlenir.
    json: Entity<TextareaState>,
    /// Kaydedilmiş (ya da açılan) metin; bundan farklıysa değişiklik vardır.
    baseline: String,
    /// Yüklü metnin tanımı; kaydedilmemiş yeni tanımda None.
    selected: Option<String>,
    preview: Option<Entity<ParamEditor>>,
    error: Option<SharedString>,
    category: Entity<InputState>,
    category_error: Option<SharedString>,
    _subs: Vec<Subscription>,
}

pub fn open(library: Entity<Library>, window: &mut Window, cx: &mut App) {
    let page = cx.new(|cx| SpecPage::new(library, window, cx));
    window.open_dialog(cx, move |dialog, window, _| {
        // Liste ve tanım kendi içinde kayar; düğmeler hep görünür.
        let size = window.viewport_size();
        dialog
            .title(tr!("spec.title"))
            .w(px(1000.).min(size.width - px(48.)))
            .overlay_closable(false)
            .child(
                div()
                    .h((size.height - px(230.)).max(px(280.)))
                    .child(page.clone()),
            )
            .footer(
                DialogFooter::new().child(
                    Button::new("spec-close")
                        .outline()
                        .label(tr!("spec.close"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

/// Arama metniyle eşleşen tanımlar; boş sorguda hepsi, sırasıyla.
pub fn filter<'a>(specs: &'a [CommandSpec], query: &str, lang: &str) -> Vec<&'a CommandSpec> {
    if query.trim().is_empty() {
        return specs.iter().collect();
    }
    let rows: Vec<[String; 4]> = specs
        .iter()
        .map(|spec| {
            [
                spec.name.get(lang).to_string(),
                spec.tags.join(" "),
                spec.category.clone(),
                spec.help.get(lang).to_string(),
            ]
        })
        .collect();
    fuzzy::search(
        query,
        rows.iter().map(|row| {
            vec![
                Field {
                    text: &row[0],
                    weight: 3,
                },
                Field {
                    text: &row[1],
                    weight: 2,
                },
                Field {
                    text: &row[2],
                    weight: 2,
                },
                Field {
                    text: &row[3],
                    weight: 1,
                },
            ]
        }),
    )
    .into_iter()
    .map(|found| &specs[found.index])
    .collect()
}

/// Silme durumu: `None` silinemez; `Some(true)` yerleşiğe döner; `Some(false)` silinir.
fn removal_of(library: &Library, id: &str) -> Option<bool> {
    match builtin_specs().into_iter().find(|builtin| builtin.id == id) {
        None => Some(false),
        Some(builtin) if library.spec(id) != Some(&builtin) => Some(true),
        Some(_) => None,
    }
}

/// Onay penceresi; `on_ok` seçili onaylanınca sayfada çalışır.
fn ask(
    page: Entity<SpecPage>,
    title: SharedString,
    text: SharedString,
    ok: SharedString,
    action: Action,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, _, _| {
        let confirm = page.clone();
        let action = action.clone();
        dialog
            .title(title.clone())
            .overlay_closable(false)
            .child(text.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("ask-cancel")
                            .outline()
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("ask-ok").primary().label(ok.clone()).on_click(
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            confirm.update(cx, |page, cx| action(page, window, cx));
                        },
                    )),
            )
    });
}

impl SpecPage {
    fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("spec.search")));
        let json = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(12, 24)
                .placeholder(tr!("spec.json"))
        });
        let category = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("spec.cat_name")));
        let form = {
            let library = library.clone();
            cx.new(|cx| SpecForm::new(library, window, cx))
        };
        let subs = vec![
            cx.subscribe(&json, |this: &mut Self, json, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && this.view == View::Source {
                    this.source = json.read(cx).value().to_string();
                    this.refresh(cx);
                }
            }),
            cx.subscribe(&form, |this: &mut Self, form, _: &SpecFormChanged, cx| {
                this.source = form.read(cx).draft().to_json();
                this.refresh(cx);
            }),
            cx.subscribe(&query, |_: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &category,
                window,
                |this: &mut Self, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.add_category(window, cx);
                    }
                },
            ),
        ];
        let first = library.read(cx).specs().first().cloned();
        let mut page = Self {
            library,
            pane: Pane::Defs,
            query,
            view: View::Form,
            form,
            source: String::new(),
            json,
            baseline: String::new(),
            selected: None,
            preview: None,
            error: None,
            category,
            category_error: None,
            _subs: subs,
        };
        match first {
            Some(spec) => page.load(&spec, window, cx),
            None => page.new_spec(window, cx),
        }
        page
    }

    /// Tanımı dışarıdan değiştirir; açık görünüm yeni metni gösterir.
    fn set_source(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.source = text;
        self.sync_view(window, cx);
        self.refresh(cx);
    }

    /// Açık görünümü metinden kurar. Okunamayan metin yalnız kaynakta düzeltilebilir.
    fn sync_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view != View::Source {
            match CommandSpec::read(&self.source) {
                Ok(spec) => {
                    let fresh = self.selected.is_none();
                    self.form
                        .update(cx, |form, cx| form.load(spec, fresh, window, cx));
                    return;
                }
                Err(_) => self.view = View::Source,
            }
        }
        let text = self.source.clone();
        self.json
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    fn set_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.view == View::Source || view == View::Source;
        self.view = view;
        // Görsel ile önizleme arasında açık öğe kapanmasın.
        if source {
            self.sync_view(window, cx);
        }
        self.refresh(cx);
    }

    fn dirty(&self) -> bool {
        self.source != self.baseline
    }

    /// Metni tanımdan yükler; kaydedilmiş sayılır.
    fn load(&mut self, spec: &CommandSpec, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(spec.id.clone());
        self.baseline = spec.to_json();
        self.set_source(self.baseline.clone(), window, cx);
    }

    /// Yeni, henüz kaydedilmemiş tanım. Kayıt farkı boş tutulur, böylece değişiklik sayılır.
    fn new_spec(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut spec = CommandSpec::parse(SAMPLE).unwrap_or_default();
        spec.id = self.library.read(cx).fresh_spec_id(&spec.id);
        self.draft_spec(&spec, window, cx);
    }

    /// Henüz kaydedilmemiş tanımı açar.
    fn draft_spec(&mut self, spec: &CommandSpec, window: &mut Window, cx: &mut Context<Self>) {
        self.baseline = String::new();
        self.selected = None;
        self.set_source(spec.to_json(), window, cx);
    }

    /// Man sayfasından yeni tanım üretir ya da (`update`) açık tanımı günceller.
    fn open_man(&mut self, update: bool, window: &mut Window, cx: &mut Context<Self>) {
        let base = match CommandSpec::parse(&self.source) {
            Ok(spec) if update => Some(spec),
            _ if update => return,
            _ => None,
        };
        let page = cx.entity();
        man_import::open(
            self.library.clone(),
            base,
            move |spec, window, cx| {
                page.update(cx, |page, cx| {
                    if update {
                        page.set_source(spec.to_json(), window, cx);
                    } else {
                        page.draft_spec(&spec, window, cx);
                    }
                });
            },
            window,
            cx,
        );
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(mut spec) = CommandSpec::parse(&self.source) else {
            return;
        };
        let base = format!("{}-kopya", spec.id);
        spec.id = self.library.read(cx).fresh_spec_id(&base);
        self.draft_spec(&spec, window, cx);
    }

    /// Metni canlı çözümler: geçerliyse önizleme, değilse hata.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        match CommandSpec::parse(&self.source) {
            Ok(spec) => {
                let state = spec.default_state();
                self.error = None;
                self.preview = (self.view == View::Preview)
                    .then(|| cx.new(|cx| ParamEditor::new(spec, state, true, cx)));
            }
            Err(err) => {
                self.error = Some(tr!("spec.invalid", error = err));
                self.preview = None;
            }
        }
        cx.notify();
    }

    /// Kaydedilmemiş değişiklik varsa önce sorar.
    fn request(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        if self.dirty() {
            let action: Action = Rc::new(
                move |page: &mut SpecPage, window: &mut Window, cx: &mut Context<SpecPage>| {
                    page.go(next.clone(), window, cx);
                },
            );
            ask(
                cx.entity(),
                tr!("spec.unsaved_title"),
                tr!("spec.unsaved_text"),
                tr!("spec.discard"),
                action,
                window,
                cx,
            );
        } else {
            self.go(next, window, cx);
        }
    }

    fn go(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        match next {
            Next::New => self.new_spec(window, cx),
            Next::Man => self.open_man(false, window, cx),
            Next::Spec(id) => {
                let spec = self.library.read(cx).spec(&id).cloned();
                if let Some(spec) = spec {
                    self.load(&spec, window, cx);
                }
            }
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(spec) = CommandSpec::parse(&self.source) else {
            return;
        };
        let id = spec.id.clone();
        self.library
            .update(cx, |library, cx| library.save_spec(spec, cx));
        let first = self.selected.replace(id).is_none();
        self.baseline = self.source.clone();
        // Kaydedilen tanımın kimliği artık komut adıyla değişmez.
        if first {
            self.sync_view(window, cx);
        }
        cx.notify();
    }

    /// Silinir ya da yerleşik tanımın üzerine yazılmışsa yerleşiğe döner.
    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        self.library
            .update(cx, |library, cx| library.delete_spec(&id, cx));
        let spec = self.library.read(cx).spec(&id).cloned();
        match spec {
            Some(spec) => self.load(&spec, window, cx),
            None => self.new_spec(window, cx),
        }
        cx.notify();
    }

    fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        let lang = i18n::current(cx);
        let overwritten = removal_of(self.library.read(cx), &id) == Some(true);
        let name = self
            .library
            .read(cx)
            .spec(&id)
            .map_or_else(|| id.clone(), |spec| spec.name.get(lang).to_string());
        let (title, text, ok) = if overwritten {
            (
                tr!("spec.reset_title", name = name),
                tr!("spec.reset_text"),
                tr!("spec.reset"),
            )
        } else {
            (
                tr!("spec.delete_title", name = name),
                tr!("spec.delete_text"),
                tr!("spec.delete"),
            )
        };
        let action: Action = Rc::new(
            |page: &mut SpecPage, window: &mut Window, cx: &mut Context<SpecPage>| {
                page.remove(window, cx);
            },
        );
        ask(cx.entity(), title, text, ok, action, window, cx);
    }

    /// Kategori düğmesi: tanımın `category` alanını değiştirir.
    fn set_category(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(mut spec) = CommandSpec::read(&self.source) else {
            return;
        };
        spec.category = name;
        self.set_source(spec.to_json(), window, cx);
    }

    fn store_categories(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        self.library
            .update(cx, |library, cx| library.set_category_names(names, cx));
    }

    fn add_category(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.category.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.category_error = Some(tr!("spec.cat_empty_name"));
            cx.notify();
            return;
        }
        let mut names = self.library.read(cx).category_names().to_vec();
        if names.contains(&name) {
            self.category_error = Some(tr!("spec.cat_duplicate"));
            cx.notify();
            return;
        }
        names.push(name);
        self.store_categories(names, cx);
        self.category
            .update(cx, |state, cx| state.set_value(String::new(), window, cx));
        self.category_error = None;
        cx.notify();
    }

    /// Sıra değiştirir; `up` yönünde ya da aşağı.
    fn move_category(&mut self, index: usize, up: bool, cx: &mut Context<Self>) {
        let mut names = self.library.read(cx).category_names().to_vec();
        let other = if up {
            index.checked_sub(1)
        } else {
            Some(index + 1)
        };
        if let Some(other) = other.filter(|other| *other < names.len() && index < names.len()) {
            names.swap(index, other);
            self.store_categories(names, cx);
        }
        cx.notify();
    }

    fn delete_category(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut names = self.library.read(cx).category_names().to_vec();
        if index < names.len() {
            names.remove(index);
            self.store_categories(names, cx);
        }
        cx.notify();
    }

    fn defs_pane(&self, cx: &mut Context<Self>) -> Div {
        let lang = i18n::current(cx);
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let mono = cx.theme().mono_font_family.clone();
        let query = self.query.read(cx).value();
        let builtins = builtin_specs();
        let rows: Vec<(String, String, String, bool)> = {
            let library = self.library.read(cx);
            spec_editor_rows(library.specs(), &query, lang, &builtins)
        };
        let list = v_flex()
            .id("spec-list")
            .gap_1()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(rows.into_iter().map(|(id, name, category, builtin)| {
                let active = self.selected.as_deref() == Some(id.as_str());
                let target = Next::Spec(id.clone());
                let kind = if builtin {
                    tr!("spec.builtin")
                } else {
                    tr!("spec.custom")
                };
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(
                        Button::new(SharedString::from(format!("spec-{id}")))
                            .label(name)
                            .xsmall()
                            .map(|b| if active { b.primary() } else { b.outline() })
                            .tab_stop(false)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request(target.clone(), window, cx);
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(if category.is_empty() {
                                kind.to_string()
                            } else {
                                format!("{category} · {kind}")
                            }),
                    )
            }));
        let left = v_flex()
            .w(px(230.))
            .h_full()
            .flex_shrink_0()
            .gap_2()
            .child(Input::new(&self.query))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("spec-new")
                            .label(tr!("spec.new"))
                            .xsmall()
                            .outline()
                            .tab_stop(false)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.request(Next::New, window, cx);
                            })),
                    )
                    .child(
                        Button::new("spec-duplicate")
                            .label(tr!("spec.duplicate"))
                            .xsmall()
                            .outline()
                            .tab_stop(false)
                            .disabled(self.error.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.duplicate(window, cx);
                            })),
                    ),
            )
            .child(
                Button::new("spec-from-man")
                    .icon(Lucide::BookOpen)
                    .label(tr!("spec.from_man"))
                    .small()
                    .outline()
                    .tab_stop(false)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.request(Next::Man, window, cx);
                    })),
            )
            .child(list);

        // Yerleşik ve üzerine yazılmamışsa silinemez; üzerine yazılmışsa yerleşiğe döner.
        let removal = self
            .selected
            .as_deref()
            .and_then(|id| removal_of(self.library.read(cx), id));
        let remove_label = if removal == Some(true) {
            tr!("spec.reset")
        } else {
            tr!("spec.delete")
        };
        let invalid = self.error.is_some();
        let current_category = CommandSpec::read(&self.source)
            .map(|spec| seed::tag(&spec.category, i18n::current(cx)))
            .unwrap_or_default();
        let categories = self.library.read(cx).category_names().to_vec();
        let category_row = h_flex()
            .gap_1()
            .flex_wrap()
            .child(caption(tr!("spec.category"), cx))
            .children(categories.into_iter().map(|name| {
                let active = current_category == name;
                let target = name.clone();
                Button::new(SharedString::from(format!("spec-cat-{name}")))
                    .label(name)
                    .xsmall()
                    .tab_stop(false)
                    .map(|b| if active { b.primary() } else { b.outline() })
                    .disabled(invalid)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_category(target.clone(), window, cx);
                    }))
            }));
        let preview = self.preview.clone().map(|editor| {
            let command = editor.read(cx).command();
            v_flex()
                .gap_2()
                .child(editor)
                .child(caption(tr!("spec.preview"), cx))
                .child(param::command_text(&command, cx))
        });
        let view = VIEWS
            .iter()
            .position(|view| *view == self.view)
            .unwrap_or_default();
        let tabs = TabBar::new("spec-view")
            .segmented()
            .small()
            .selected_index(view)
            .child(Tab::new().label(tr!("spec.view_form")))
            .child(Tab::new().label(tr!("spec.preview")))
            .child(Tab::new().label(tr!("spec.view_source")))
            .on_click(cx.listener(|this, ix: &usize, window, cx| {
                this.set_view(VIEWS[*ix], window, cx);
            }));
        let actions = h_flex()
            .gap_2()
            .child(
                Button::new("spec-update-man")
                    .icon(Lucide::RefreshCw)
                    .label(tr!("spec.update_man"))
                    .small()
                    .ghost()
                    .disabled(invalid)
                    .on_click(cx.listener(|this, _, window, cx| this.open_man(true, window, cx))),
            )
            .child(
                Button::new("spec-remove")
                    .outline()
                    .label(remove_label)
                    .small()
                    .disabled(removal.is_none())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.confirm_remove(window, cx);
                    })),
            )
            .child(
                Button::new("spec-save")
                    .primary()
                    .label(tr!("spec.save"))
                    .small()
                    .disabled(invalid || !self.dirty())
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            );
        let body = match self.view {
            View::Form => v_flex()
                .gap_3()
                .child(category_row)
                .child(self.form.clone()),
            View::Preview => v_flex().children(preview),
            View::Source => v_flex().child(Textarea::new(&self.json).font_family(mono)),
        };
        // Düğmeler yerinde durur, yalnız tanımın içeriği kayar.
        let right = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .justify_between()
                    .child(tabs)
                    .child(actions),
            )
            .when_some(self.error.clone(), |el, error| {
                el.child(div().text_xs().text_color(danger).child(error))
            })
            .child(
                div()
                    .id("spec-view-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pr_3()
                    .child(body),
            );
        h_flex()
            .h_full()
            .items_start()
            .gap_4()
            .child(left)
            .child(right)
    }

    fn cats_pane(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let names = self.library.read(cx).category_names().to_vec();
        let last = names.len().saturating_sub(1);
        let empty = names.is_empty();
        let rows = names.into_iter().enumerate().map(|(index, name)| {
            h_flex()
                .gap_2()
                .justify_between()
                .child(div().text_sm().child(name))
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new(SharedString::from(format!("cat-up-{index}")))
                                .label(tr!("spec.up"))
                                .xsmall()
                                .outline()
                                .tab_stop(false)
                                .disabled(index == 0)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_category(index, true, cx);
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("cat-down-{index}")))
                                .label(tr!("spec.down"))
                                .xsmall()
                                .outline()
                                .tab_stop(false)
                                .disabled(index == last)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_category(index, false, cx);
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("cat-delete-{index}")))
                                .label(tr!("spec.delete"))
                                .xsmall()
                                .outline()
                                .tab_stop(false)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.delete_category(index, cx);
                                })),
                        ),
                )
        });
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .id("cat-list")
                    .gap_1()
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .when(empty, |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(tr!("spec.cat_empty")),
                        )
                    })
                    .children(rows),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.category)))
                    .child(
                        Button::new("cat-add")
                            .primary()
                            .label(tr!("spec.cat_add"))
                            .xsmall()
                            .tab_stop(false)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_category(window, cx);
                            })),
                    ),
            )
            .when_some(self.category_error.clone(), |el, error| {
                el.child(div().text_xs().text_color(danger).child(error))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("spec.cat_delete_hint")),
            )
    }
}

impl Render for SpecPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = TabBar::new("spec-pane")
            .segmented()
            .small()
            .w_full()
            .selected_index(usize::from(self.pane == Pane::Cats))
            .child(Tab::new().flex_1().label(tr!("spec.tab_defs")))
            .child(Tab::new().flex_1().label(tr!("spec.tab_cats")))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.pane = if *ix == 0 { Pane::Defs } else { Pane::Cats };
                cx.notify();
            }));
        let body = match self.pane {
            Pane::Defs => self.defs_pane(cx).into_any_element(),
            Pane::Cats => self.cats_pane(cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .gap_3()
            .child(tabs)
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// Liste satırları: (kimlik, ad, kategori, yerleşik mi).
fn spec_editor_rows(
    specs: &[CommandSpec],
    query: &str,
    lang: &str,
    builtins: &[CommandSpec],
) -> Vec<(String, String, String, bool)> {
    filter(specs, query, lang)
        .into_iter()
        .map(|spec| {
            (
                spec.id.clone(),
                spec.name.get(lang).to_string(),
                spec.category.clone(),
                builtins.iter().any(|builtin| builtin.id == spec.id),
            )
        })
        .collect()
}

fn caption(text: SharedString, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    div().text_xs().text_color(muted).child(text)
}
