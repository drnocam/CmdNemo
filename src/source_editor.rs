//! Komutun üç yazılış biçimi: düz metin, parametrik kod ve zincir. Komut formu ile
//! oluşturucu sekmesi aynı düzenleyiciyi kullanır.

use cmd_builder_core::{Chain, CommandSpec, Source, State};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::Button,
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    builder::param::{self, ParamChanged, ParamEditor},
    chain_editor::{ChainChanged, ChainEditor},
    i18n::{self, tr},
    library::Library,
    spec_editor, template,
    ui::{label, menu_row},
};

pub struct SourceChanged;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pane {
    Plain,
    Param,
    Chain,
}

const PANES: [Pane; 3] = [Pane::Plain, Pane::Param, Pane::Chain];

pub struct SourceEditor {
    library: Entity<Library>,
    pane: Pane,
    plain: Entity<TextareaState>,
    query: Entity<InputState>,
    /// Seçili parametrik tanımın düzenleyicisi.
    picked: Option<(Entity<ParamEditor>, Subscription)>,
    chain: Option<(Entity<ChainEditor>, Subscription)>,
    /// Üretilen komut burada da gösterilsin mi (oluşturucuda altta zaten duruyor).
    show_command: bool,
    _subs: [Subscription; 3],
}

impl EventEmitter<SourceChanged> for SourceEditor {}

impl SourceEditor {
    pub fn new(
        library: Entity<Library>,
        command: &str,
        source: &Source,
        show_command: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let plain = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("journalctl -f")
        });
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("form.param_search")));
        let _subs = [
            // Parametrik kodlar penceresinde eklenen tanım listede hemen görünsün.
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.subscribe(&plain, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.changed(cx);
                }
            }),
            cx.subscribe(&query, |_: &mut Self, _, event: &InputEvent, cx| {
                // Arama kutusu her değiştiğinde liste yeniden çizilsin.
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            library,
            pane: Pane::Plain,
            plain,
            query,
            picked: None,
            chain: None,
            show_command,
            _subs,
        };
        this.load(command, source, window, cx);
        this
    }

    /// Komutu kaynağına uyan sekmede açar; tanımı silinmiş parametrik kod düz metin olur.
    pub fn load(
        &mut self,
        command: &str,
        source: &Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match source {
            Source::Param { spec, state } if self.library.read(cx).spec(spec).is_some() => {
                let spec = self.library.read(cx).spec(spec).cloned();
                if let Some(spec) = spec {
                    self.pane = Pane::Param;
                    self.pick(spec, state.clone(), cx);
                }
            }
            Source::Chain { chain } => {
                self.pane = Pane::Chain;
                self.set_chain(chain.clone(), window, cx);
            }
            _ => {
                self.pane = Pane::Plain;
                let text = command.to_string();
                self.plain
                    .update(cx, |plain, cx| plain.set_value(text, window, cx));
            }
        }
        self.changed(cx);
    }

    /// Açık sekmeyi başlangıç durumuna döndürür; öbür sekmelere dokunmaz.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.pane {
            Pane::Plain => self
                .plain
                .update(cx, |plain, cx| plain.set_value("", window, cx)),
            Pane::Param => {
                if let Some((editor, _)) = &self.picked {
                    editor.update(cx, |editor, cx| {
                        let state = editor.spec().default_state();
                        editor.set_state(state, cx);
                    });
                }
            }
            Pane::Chain => self.set_chain(Chain::default(), window, cx),
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(SourceChanged);
        cx.notify();
    }

    fn set_chain(&mut self, chain: Chain, window: &mut Window, cx: &mut Context<Self>) {
        let library = self.library.clone();
        let show_command = self.show_command;
        let editor = cx.new(|cx| ChainEditor::new(library, chain, show_command, window, cx));
        let changes = cx.subscribe(&editor, |this: &mut Self, _, _: &ChainChanged, cx| {
            this.changed(cx)
        });
        self.chain = Some((editor, changes));
    }

    fn pick(&mut self, spec: CommandSpec, state: State, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| ParamEditor::new(spec, state, true, cx));
        let changes = cx.subscribe(&editor, |this: &mut Self, _, _: &ParamChanged, cx| {
            this.changed(cx)
        });
        self.picked = Some((editor, changes));
    }

    fn pick_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let spec = self.library.read(cx).spec(id).cloned();
        if let Some(spec) = spec {
            let state = spec.default_state();
            self.pick(spec, state, cx);
            self.changed(cx);
        }
    }

    fn set_pane(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        // Zincir düzenleyicisi ilk açılışta yaratılır.
        if pane == Pane::Chain && self.chain.is_none() {
            self.set_chain(Chain::default(), window, cx);
        }
        self.pane = pane;
        // Tıklanan sekme odağı aldıktan sonra doğrudan yazılabilsin.
        cx.defer_in(window, |this, window, cx| match this.pane {
            Pane::Plain => this.plain.update(cx, |plain, cx| plain.focus(window, cx)),
            Pane::Param if this.picked.is_none() => {
                this.query.update(cx, |query, cx| query.focus(window, cx))
            }
            _ => {}
        });
        self.changed(cx);
    }

    pub fn is_plain(&self) -> bool {
        self.pane == Pane::Plain
    }

    /// Düz komut boşsa pencere açılınca odaklanacak alan.
    pub fn empty_field(&self, cx: &App) -> Option<FocusHandle> {
        (self.is_plain() && self.plain.read(cx).value().is_empty())
            .then(|| self.plain.focus_handle(cx))
    }

    /// Açık parametrik kodun tanım kimliği ve seçimleri.
    pub fn param_state(&self, cx: &App) -> Option<(String, State)> {
        let (editor, _) = self.picked.as_ref().filter(|_| self.pane == Pane::Param)?;
        let editor = editor.read(cx);
        Some((editor.spec().id.clone(), editor.state().clone()))
    }

    /// Eksik olsa da o anki komut metni.
    pub fn command(&self, cx: &App) -> String {
        let command = match self.pane {
            Pane::Plain => self.plain.read(cx).value().to_string(),
            Pane::Param => match &self.picked {
                Some((editor, _)) => editor.read(cx).command(),
                None => String::new(),
            },
            Pane::Chain => match &self.chain {
                Some((chain, _)) => chain.read(cx).command(cx),
                None => String::new(),
            },
        };
        command.trim().to_string()
    }

    /// Komutu ve kaynağını üretir; eksikse uyarıyı döndürür.
    pub fn build(&self, cx: &App) -> Result<(String, Source, Option<CommandSpec>), SharedString> {
        let lang = i18n::current(cx);
        let command = self.command(cx);
        match self.pane {
            Pane::Plain if command.is_empty() => Err(tr!("form.missing")),
            Pane::Plain => Ok((command, Source::Plain, None)),
            Pane::Param => {
                let (editor, _) = self.picked.as_ref().ok_or_else(|| tr!("form.pick_first"))?;
                let editor = editor.read(cx);
                let names: Vec<&str> = editor
                    .spec()
                    .missing(editor.state())
                    .into_iter()
                    .map(|group| group.label.get(lang))
                    .collect();
                if !names.is_empty() {
                    return Err(tr!("form.missing_param", names = names.join(", ")));
                }
                let source = Source::Param {
                    spec: editor.spec().id.clone(),
                    state: editor.state().clone(),
                };
                Ok((command, source, Some(editor.spec().clone())))
            }
            Pane::Chain => match &self.chain {
                Some((chain, _)) if !command.is_empty() => {
                    let chain = chain.read(cx).chain().clone();
                    Ok((command, Source::Chain { chain }, None))
                }
                _ => Err(tr!("form.missing_chain")),
            },
        }
    }

    /// Düz komut, parametrik ve zincir sekmeleri.
    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let index = PANES
            .iter()
            .position(|pane| *pane == self.pane)
            .unwrap_or_default();
        TabBar::new("form-pane")
            .segmented()
            .small()
            .w_full()
            .selected_index(index)
            .child(Tab::new().flex_1().label(tr!("form.tab_plain")))
            .child(Tab::new().flex_1().label(tr!("form.tab_param")))
            .child(Tab::new().flex_1().label(tr!("form.tab_chain")))
            .on_click(cx.listener(|this, ix: &usize, window, cx| {
                this.set_pane(PANES[*ix], window, cx);
            }))
    }

    fn plain_pane(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let mono = cx.theme().mono_font_family.clone();
        let command = self.plain.read(cx).value();
        let fields = template::names(&command);
        // Komuta sık eklenen alan adları; düğmeleriyle tek tıkla eklenir.
        let field_names = tr!("form.field_names");
        let mut pane = label(tr!("form.command"), cx)
            .child(Textarea::new(&self.plain).font_family(mono))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("form.fields_hint")),
            )
            .child(
                h_flex()
                    .pt_1()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr!("form.add_field")),
                    )
                    .children(field_names.split(',').map(|name| {
                        let token = format!("{{{{{name}}}}}");
                        Button::new(SharedString::from(format!("field-{name}")))
                            .label(name.to_string())
                            .xsmall()
                            .outline()
                            // Odaktayken Enter düğmeyi değil formu onaylar.
                            .tab_stop(false)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let token = token.clone();
                                this.plain.update(cx, |state, cx| {
                                    state.insert(token, window, cx);
                                    state.focus(window, cx);
                                });
                                cx.notify();
                            }))
                    })),
            );
        if template::has_fields(&command) {
            pane = pane.child(
                div()
                    .text_xs()
                    .text_color(primary)
                    .child(tr!("form.fields", names = fields.join(", "))),
            );
        }
        pane
    }

    fn param_pane(&self, cx: &mut Context<Self>) -> Div {
        let body = match &self.picked {
            Some((editor, _)) => self.picked_view(editor, cx),
            None => self.param_search(cx),
        };
        v_flex().gap_3().child(self.param_note(cx)).child(body)
    }

    /// Tanımların nereden eklendiğini söyler ve o pencereyi açar.
    fn param_note(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("form.param_note")),
            )
            .child(
                Button::new("param-open")
                    .icon(Lucide::Terminal)
                    .label(tr!("form.param_open"))
                    .xsmall()
                    .outline()
                    .tab_stop(false)
                    .on_click(cx.listener(|this, _, window, cx| {
                        spec_editor::open(this.library.clone(), window, cx);
                    })),
            )
    }

    /// Arama kutusu ve eşleşen tanımlar.
    fn param_search(&self, cx: &mut Context<Self>) -> Div {
        let lang = i18n::current(cx);
        let muted = cx.theme().muted_foreground;
        let query = self.query.read(cx).value();
        let items: Vec<(String, String, String)> =
            spec_editor::filter(self.library.read(cx).specs(), &query, lang)
                .into_iter()
                .map(|spec| {
                    (
                        spec.id.clone(),
                        spec.name.get(lang).to_string(),
                        spec.help.get(lang).to_string(),
                    )
                })
                .collect();
        let empty = items.is_empty();
        let rows: Vec<Button> = items
            .into_iter()
            .map(|(id, name, help)| {
                menu_row(
                    SharedString::from(format!("spec-{id}")),
                    Icon::new(Lucide::SlidersHorizontal).small(),
                    name,
                    help,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick_id(&id, cx)))
            })
            .collect();
        v_flex()
            .gap_2()
            .child(Input::new(&self.query).prefix(Icon::new(Lucide::Search).small()))
            .child(
                v_flex()
                    .id("form-spec-list")
                    .gap_1()
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .when(empty, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(tr!("form.param_none")),
                        )
                    })
                    .children(rows),
            )
    }

    /// Seçili tanımın düzenleyicisi ve komut önizlemesi.
    fn picked_view(&self, editor: &Entity<ParamEditor>, cx: &mut Context<Self>) -> Div {
        let lang = i18n::current(cx);
        let name = editor.read(cx).spec().name.get(lang).to_string();
        let command = editor.read(cx).command();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(
                        Button::new("param-change")
                            .label(tr!("form.param_change"))
                            .xsmall()
                            .outline()
                            .tab_stop(false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                // Başka tanım seçmek için arama listesine döner.
                                this.picked = None;
                                this.changed(cx);
                            })),
                    ),
            )
            .child(editor.clone())
            .when(self.show_command, |el| {
                el.child(label(tr!("form.preview"), cx).child(param::command_text(&command, cx)))
            })
    }
}

impl Render for SourceEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = match self.pane {
            Pane::Plain => self.plain_pane(cx),
            Pane::Param => self.param_pane(cx),
            Pane::Chain => v_flex().children(self.chain.as_ref().map(|(chain, _)| chain.clone())),
        };
        v_flex().w_full().gap_4().child(self.tabs(cx)).child(pane)
    }
}
