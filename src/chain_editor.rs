//! Zincir düzenleyici: girişten çıkışa doğru dizilen düğümler, bağlantı işleçleri
//! ve seçili düğümün denetçisi. Mantık `cmd_builder_core::Chain` üzerindedir.

use std::rc::Rc;

use cmd_builder_core::{
    Body, Chain, ChainWarning, CommandSpec, Link, Node, Redirect, State, Stderr, Stdout,
};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        popover::Popover,
        radio::Radio,
        tag::Tag,
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    builder::param::{self, ParamChanged, ParamEditor},
    fuzzy,
    i18n::{current, tr},
    library::Library,
    ui::{label, menu_row},
};

/// Dosya girdisinin yer tutucusu; komutta `< {{dosya}}` olarak görünür.
const INPUT_FILE: &str = "{{dosya}}";

// Tuvalin %100 yakınlıktaki ölçüleri.
const NODE_W: f32 = 168.;
const NODE_H: f32 = 58.;
/// Giriş ve çıkış düğümlerinin genişliği.
const END_W: f32 = 116.;
const LINK_W: f32 = 92.;
const RULE_W: f32 = 24.;
const EMPTY_W: f32 = 250.;
const PAD: f32 = 12.;
const CANVAS_H: f32 = 132.;

const ZOOM_MIN: f32 = 0.4;
const ZOOM_MAX: f32 = 1.6;
const ZOOM_STEP: f32 = 0.1;

pub struct ChainChanged;

/// Düzenleyicide seçili öğe.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Select {
    Input,
    Node(usize),
    Output,
}

/// Seçili düğümün denetçisi. Seçim ya da düğüm değişince yeniden kurulur.
enum Inspect {
    Param {
        node: usize,
        editor: Entity<ParamEditor>,
        _subscription: Subscription,
    },
    Plain {
        node: usize,
        editor: Entity<TextareaState>,
        _subscription: Subscription,
    },
}

pub struct ChainEditor {
    library: Entity<Library>,
    chain: Chain,
    selected: Select,
    search: Entity<InputState>,
    inspect: Option<Inspect>,
    canvas: ScrollHandle,
    /// Elle seçilen yakınlık; `None` ise düğümler tuvale sığdırılır.
    zoom: Option<f32>,
    /// Sığdırmadan önceki elle seçilmiş yakınlık.
    manual_zoom: f32,
    /// Tuvalde fareyle kaydırma: (basıldığı x, basıldığındaki tuval kaydırma konumu).
    pan: Option<(Pixels, Pixels)>,
    input_path: Entity<InputState>,
    output_path: Entity<InputState>,
    /// Üretilen komut burada da gösterilsin mi; uyarılar her durumda görünür.
    show_command: bool,
    _subs: [Subscription; 3],
}

impl EventEmitter<ChainChanged> for ChainEditor {}

/// Sürüklenen düğüm; imlecin yanındaki etiket.
#[derive(Clone)]
struct DragNode {
    from: usize,
    label: SharedString,
}

impl Render for DragNode {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().primary)
            .text_sm()
            .child(self.label.clone())
    }
}

#[derive(Clone, Copy)]
struct Colors {
    primary: Hsla,
    muted_fg: Hsla,
    border: Hsla,
    popover: Hsla,
    popover_fg: Hsla,
    warning: Hsla,
    canvas: Hsla,
    radius: Pixels,
}

impl Colors {
    fn of(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            primary: theme.primary,
            muted_fg: theme.muted_foreground,
            border: theme.border,
            popover: theme.popover,
            popover_fg: theme.popover_foreground,
            warning: theme.warning,
            canvas: theme.background.blend(theme.foreground.opacity(0.03)),
            radius: theme.radius,
        }
    }
}

/// Kartın içeriği; düğüm, girdi ve çıktı kartları aynı biçimi kullanır.
struct CardText {
    title: SharedString,
    body: SharedString,
    warn: Option<SharedString>,
    dot_in: bool,
    dot_out: bool,
    action: Option<AnyElement>,
}

impl ChainEditor {
    pub fn new(
        library: Entity<Library>,
        mut chain: Chain,
        show_command: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        chain.normalize();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("chain.search")));
        let path_field = |value: Option<String>, window: &mut Window, cx: &mut Context<Self>| {
            // Yer tutucu yol yazılmamış demektir; alan boş görünür.
            let value = value.filter(|path| path != INPUT_FILE).unwrap_or_default();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr!("chain.path_hint", field = INPUT_FILE))
                    .default_value(value)
            })
        };
        let input_path = path_field(chain.input.clone(), window, cx);
        let output_path = path_field(file_path(&chain.output), window, cx);
        let _subs = [
            cx.subscribe(&search, |_: &mut Self, _, event: &InputEvent, cx| {
                // Arama kutusu yazıldıkça açık ekleme listesi yeniden çizilsin.
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(
                &input_path,
                |this: &mut Self, field, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) && this.chain.input.is_some() {
                        this.chain.input = Some(path_text(&field, cx));
                        this.changed(cx);
                    }
                },
            ),
            cx.subscribe(
                &output_path,
                |this: &mut Self, field, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = path_text(&field, cx);
                        if let Stdout::File(path) | Stdout::Append(path) =
                            &mut this.chain.output.stdout
                        {
                            *path = text;
                            this.changed(cx);
                        }
                    }
                },
            ),
        ];
        let mut this = Self {
            library,
            chain,
            selected: Select::Input,
            search,
            inspect: None,
            canvas: ScrollHandle::new(),
            zoom: None,
            manual_zoom: 1.,
            pan: None,
            input_path,
            output_path,
            show_command,
            _subs,
        };
        this.rebuild(window, cx);
        this
    }

    pub fn chain(&self) -> &Chain {
        &self.chain
    }

    /// Üretilen tam komut.
    pub fn command(&self, cx: &App) -> String {
        self.chain.build(self.library.read(cx).specs())
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(ChainChanged);
        cx.notify();
    }

    fn select(&mut self, select: Select, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected == select {
            return;
        }
        self.selected = select;
        self.rebuild(window, cx);
        cx.notify();
    }

    /// Denetçiyi seçili düğüme göre kurar. Tanımı silinmiş düğümde denetçi yoktur.
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inspect = None;
        let Select::Node(ix) = self.selected else {
            return;
        };
        let Some(node) = self.chain.nodes.get(ix) else {
            return;
        };
        let body = node.body.clone();
        self.inspect = match body {
            Body::Param { spec, state } => {
                let def = self.library.read(cx).spec(&spec).cloned();
                def.map(|def| {
                    let editor = cx.new(|cx| ParamEditor::new(def, state, false, cx));
                    let _subscription = cx.subscribe(
                        &editor,
                        move |this: &mut Self, editor, _: &ParamChanged, cx| {
                            let state = editor.read(cx).state().clone();
                            this.set_param_state(ix, state, cx);
                        },
                    );
                    Inspect::Param {
                        node: ix,
                        editor,
                        _subscription,
                    }
                })
            }
            Body::Plain { command } => {
                let editor = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(1, 6)
                        .default_value(command)
                });
                let _subscription = cx.subscribe(
                    &editor,
                    move |this: &mut Self, editor, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let text = editor.read(cx).value().to_string();
                            this.set_plain(ix, text, cx);
                        }
                    },
                );
                Some(Inspect::Plain {
                    node: ix,
                    editor,
                    _subscription,
                })
            }
        };
    }

    fn set_param_state(&mut self, ix: usize, state: State, cx: &mut Context<Self>) {
        if let Some(Node {
            body: Body::Param { state: current, .. },
            ..
        }) = self.chain.nodes.get_mut(ix)
        {
            *current = state;
        }
        self.changed(cx);
    }

    fn set_plain(&mut self, ix: usize, text: String, cx: &mut Context<Self>) {
        if let Some(Node {
            body: Body::Plain { command },
            ..
        }) = self.chain.nodes.get_mut(ix)
        {
            *command = text;
        }
        self.changed(cx);
    }

    fn set_output(&mut self, redirect: Redirect, cx: &mut Context<Self>) {
        self.chain.output = redirect;
        // Dosya yeni seçildiyse alanda önceden yazılmış yol geçerli olsun.
        let path = path_text(&self.output_path, cx);
        if let Stdout::File(current) | Stdout::Append(current) = &mut self.chain.output.stdout {
            *current = path;
        }
        self.changed(cx);
    }

    /// `errors`: boruya stderr de verilir (`2>&1 |`).
    fn set_link(&mut self, ix: usize, link: Link, errors: bool, cx: &mut Context<Self>) {
        if let Some(node) = self.chain.nodes.get_mut(ix) {
            node.link = link;
            if errors {
                node.redirect.stderr = Stderr::WithStdout;
            } else if node.redirect.stderr == Stderr::WithStdout {
                node.redirect.stderr = Stderr::Screen;
            }
        }
        self.changed(cx);
    }

    fn set_input(&mut self, file: bool, cx: &mut Context<Self>) {
        self.chain.input = file.then(|| path_text(&self.input_path, cx));
        self.changed(cx);
    }

    /// Tuvalin %100 yakınlıktaki içerik genişliği.
    fn natural_width(&self) -> f32 {
        let count = self.chain.nodes.len() as f32;
        let middle = if self.chain.nodes.is_empty() {
            EMPTY_W
        } else {
            count * NODE_W + (count - 1.) * LINK_W
        };
        2. * (END_W + RULE_W + PAD) + middle
    }

    /// Geçerli yakınlık: elle seçilen ya da hepsini sığdıran.
    fn scale(&self) -> f32 {
        self.zoom.unwrap_or_else(|| {
            let width = f32::from(self.canvas.bounds().size.width);
            if width <= 0. {
                return 1.;
            }
            ((width - 2.) / self.natural_width()).clamp(ZOOM_MIN, 1.)
        })
    }

    fn zoom_by(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.zoom_to(self.scale() + delta, cx);
    }

    /// Tuvalin ortasındaki düğüm yerinde kalır.
    fn zoom_to(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let before = self.scale();
        let zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        let half = f32::from(self.canvas.bounds().size.width) / 2.;
        let x = f32::from(self.canvas.offset().x);
        let x = ((x - half) * zoom / before + half).min(0.);
        self.canvas.set_offset(point(px(x), px(0.)));
        self.zoom = Some(zoom);
        self.manual_zoom = zoom;
        cx.notify();
    }

    /// Sığdır açıksa elle yakınlığa döner; kapalıysa mevcut yakınlığı saklayıp sığdırır.
    fn toggle_fit(&mut self, cx: &mut Context<Self>) {
        match self.zoom {
            None => self.zoom_to(self.manual_zoom, cx),
            Some(zoom) => {
                self.manual_zoom = zoom;
                self.zoom = None;
                self.canvas.set_offset(point(px(0.), px(0.)));
                cx.notify();
            }
        }
    }

    fn add_node(&mut self, node: Node, window: &mut Window, cx: &mut Context<Self>) {
        self.chain.nodes.push(node);
        self.selected = Select::Node(self.chain.nodes.len() - 1);
        self.rebuild(window, cx);
        // Açılır liste kapandıktan sonra düz komuta doğrudan yazılabilsin.
        if let Some(Inspect::Plain { editor, .. }) = &self.inspect {
            let editor = editor.clone();
            cx.defer_in(window, move |_, window, cx| {
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            });
        }
        // Yeni düğüm şeridin sağında kalmasın.
        self.canvas.set_offset(point(px(-100_000.), px(0.)));
        self.changed(cx);
    }

    fn delete_node(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.chain.nodes.len() {
            return;
        }
        self.chain.nodes.remove(ix);
        self.chain.normalize();
        let len = self.chain.nodes.len();
        self.selected = match self.selected {
            Select::Node(s) if s == ix => {
                if len == 0 {
                    Select::Input
                } else {
                    Select::Node(ix.min(len - 1))
                }
            }
            Select::Node(s) if s > ix => Select::Node(s - 1),
            other => other,
        };
        self.rebuild(window, cx);
        self.changed(cx);
    }

    /// `from` düğümünü `to` konumuna taşır; seçim aynı düğümde kalır.
    fn move_node(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.chain.nodes.len();
        if from == to || from >= len || to >= len {
            return;
        }
        let node = self.chain.nodes.remove(from);
        self.chain.nodes.insert(to, node);
        self.chain.normalize();
        self.selected = match self.selected {
            Select::Node(s) if s == from => Select::Node(to),
            Select::Node(s) => {
                let s = if s > from { s - 1 } else { s };
                Select::Node(if s >= to { s + 1 } else { s })
            }
            other => other,
        };
        self.rebuild(window, cx);
        self.changed(cx);
    }

    fn render_canvas(
        &self,
        specs: &[CommandSpec],
        warnings: &[ChainWarning],
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = current(cx);
        let z = self.scale();
        let nodes = &self.chain.nodes;
        let input = CardText {
            title: tr!("chain.input"),
            body: match &self.chain.input {
                Some(path) => SharedString::from(format!("< {path}")),
                None => tr!("chain.input_none"),
            },
            warn: None,
            dot_in: false,
            dot_out: true,
            action: None,
        };
        let mut row = h_flex()
            .h_full()
            .min_w_full()
            .items_center()
            .justify_center()
            .px(px(PAD * z))
            .flex_shrink_0()
            .child(self.card(Select::Input, input, c, cx));
        if nodes.is_empty() {
            row = row
                .child(rule(c.muted_fg, z))
                .child(
                    div()
                        .w(px(EMPTY_W * z))
                        .flex_shrink_0()
                        .px(px(8. * z))
                        .text_size(px(12.5 * z))
                        .text_color(c.muted_fg)
                        .child(tr!("chain.empty")),
                )
                .child(rule(c.muted_fg, z));
        }
        for (ix, node) in nodes.iter().enumerate() {
            let connector = if ix == 0 {
                rule(c.muted_fg, z).into_any_element()
            } else {
                self.link_control(ix - 1, z, c, cx)
            };
            row = row.child(connector);

            let (title, missing) = match &node.body {
                Body::Param { spec, .. } => match specs.iter().find(|s| s.id == *spec) {
                    Some(def) => (SharedString::from(spec_name(def, lang)), false),
                    None => (SharedString::from(spec.clone()), true),
                },
                Body::Plain { .. } => (tr!("chain.plain"), false),
            };
            let command = node.command(specs);
            let body = if missing {
                tr!("chain.missing")
            } else if command.is_empty() {
                tr!("chain.plain_hint")
            } else {
                SharedString::from(command)
            };
            // Düğümde kalan eski yönlendirme (yalnız bu komuta uygulanır) metinde görünsün.
            let own = own_redirect(node);
            let body = if own.is_empty() {
                body
            } else {
                SharedString::from(format!("{body} {own}"))
            };
            let messages: Vec<String> = warnings
                .iter()
                .filter(|w| warning_index(w) == Some(ix))
                .map(|w| warning_text(w).to_string())
                .collect();
            let warn = (!messages.is_empty()).then(|| SharedString::from(messages.join("\n")));
            let action = Button::new(("chain-del", ix))
                .icon(Icon::new(Lucide::Trash).with_size(px(12. * z)))
                .ghost()
                .with_size(px(18. * z))
                .tooltip(tr!("chain.delete"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Silme düğmesi, kartın seçim tıklamasını tetiklemesin.
                    cx.stop_propagation();
                    this.delete_node(ix, window, cx);
                }))
                .into_any_element();
            let text = CardText {
                title: title.clone(),
                body,
                warn,
                dot_in: true,
                dot_out: true,
                action: Some(action),
            };
            let card = self
                .card(Select::Node(ix), text, c, cx)
                .on_drag(
                    DragNode {
                        from: ix,
                        label: title,
                    },
                    |dragged, _, _, cx| cx.new(|_| dragged.clone()),
                )
                .drag_over::<DragNode>(move |style, _, _, _| style.border_color(c.primary))
                .on_drop(cx.listener(move |this, drag: &DragNode, window, cx| {
                    this.move_node(drag.from, ix, window, cx);
                }));
            row = row.child(card);
        }
        if !nodes.is_empty() {
            row = row.child(rule(c.muted_fg, z));
        }
        let output = CardText {
            title: tr!("chain.output"),
            body: output_text(&self.chain),
            warn: warnings
                .contains(&ChainWarning::SudoRedirect)
                .then(|| warning_text(&ChainWarning::SudoRedirect)),
            dot_in: true,
            dot_out: false,
            action: None,
        };
        row = row.child(self.card(Select::Output, output, c, cx));

        // Kaydırma sürerken pencere düzeyinde dinle; fare tuvalden çıksa da sürsün.
        let pan_layer = self.pan.map(|(start_x, start_offset)| {
            let moving = cx.entity();
            let ending = moving.clone();
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        // Tuş bırakıldıysa (pencere dışında da olsa) kaydırmayı bitir.
                        if event.pressed_button.is_none() {
                            moving.update(cx, |this, cx| {
                                this.pan = None;
                                cx.notify();
                            });
                            return;
                        }
                        cx.stop_propagation();
                        let delta = f32::from(event.position.x - start_x);
                        moving.update(cx, |this, cx| {
                            let max = f32::from(this.canvas.max_offset().x);
                            let x = (f32::from(start_offset) + delta).clamp(-max, 0.);
                            this.canvas.set_offset(point(px(x), px(0.)));
                            cx.notify();
                        });
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && matches!(event.button, MouseButton::Middle | MouseButton::Left)
                        {
                            ending.update(cx, |this, cx| {
                                this.pan = None;
                                cx.notify();
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });

        h_flex()
            .id("chain-canvas")
            .w_full()
            .h(px(CANVAS_H))
            .overflow_x_scroll()
            .track_scroll(&self.canvas)
            .when(self.pan.is_some(), |el| el.cursor(CursorStyle::ClosedHand))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                // Orta tuş ya da Ctrl+sol tuş: kart seçimini ve sürüklemeyi engelle, tuvali kaydır.
                let pan = event.button == MouseButton::Middle
                    || (event.button == MouseButton::Left && event.modifiers.control);
                if pan {
                    this.pan = Some((event.position.x, this.canvas.offset().x));
                    cx.stop_propagation();
                    window.prevent_default();
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if event.modifiers.control {
                    cx.stop_propagation();
                    let up = event.delta.pixel_delta(px(20.)).y > px(0.);
                    this.zoom_by(if up { ZOOM_STEP } else { -ZOOM_STEP }, cx);
                }
            }))
            .rounded(c.radius)
            .border_1()
            .border_color(c.border)
            .bg(c.canvas)
            .child(row)
            .when_some(pan_layer, |el, layer| el.child(layer))
            .into_any_element()
    }

    fn card(
        &self,
        select: Select,
        text: CardText,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let z = self.scale();
        let selected = self.selected == select;
        let end = !matches!(select, Select::Node(_));
        let dot = |on: bool| {
            div()
                .size(px(7. * z))
                .flex_shrink_0()
                .rounded_full()
                .bg(c.primary)
                .when(!on, |d| d.invisible())
        };
        let mut head = h_flex().gap(px(4. * z)).items_center().child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13. * z))
                .line_height(px(18. * z))
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(text.title),
        );
        if let Some(tip) = text.warn {
            head = head.child(
                div()
                    .id(SharedString::from(format!("warn-{select:?}")))
                    .flex_shrink_0()
                    .child(
                        Icon::new(Lucide::TriangleAlert)
                            .with_size(px(13. * z))
                            .text_color(c.warning),
                    )
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)),
            );
        }
        if let Some(action) = text.action {
            head = head.child(action);
        }
        let content = v_flex().flex_1().min_w_0().child(head).child(
            div()
                .text_size(px(11.5 * z))
                .line_height(px(16. * z))
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(c.muted_fg)
                .truncate()
                .child(text.body),
        );
        h_flex()
            .id(SharedString::from(format!("chain-{select:?}")))
            .w(px(if end { END_W } else { NODE_W } * z))
            .h(px(NODE_H * z))
            .flex_shrink_0()
            .px(px(5. * z))
            .gap(px(5. * z))
            .items_center()
            .rounded(c.radius)
            .border_1()
            .border_color(if selected { c.primary } else { c.border })
            .when(end, |el| el.border_dashed())
            .bg(if selected {
                c.popover.blend(c.primary.opacity(0.16))
            } else {
                c.popover
            })
            .text_color(c.popover_fg)
            .cursor_pointer()
            .child(dot(text.dot_in))
            .child(content)
            .child(dot(text.dot_out))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select(select, window, cx);
            }))
    }

    /// İki düğüm arasındaki işleç: çizgi, ortada işleç düğmesi ve açıklamalı menü.
    fn link_control(&self, k: usize, z: f32, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let node = &self.chain.nodes[k];
        let (link, errors) = (node.link, node.redirect.stderr == Stderr::WithStdout);
        let color = if link == Link::Pipe {
            c.primary
        } else {
            c.muted_fg
        };
        let line = || div().flex_1().h(px((2. * z).max(1.))).bg(color);
        let this = cx.entity();
        h_flex()
            .w(px(LINK_W * z))
            .flex_shrink_0()
            .items_center()
            .child(line())
            .child(
                Popover::new(("chain-link", k))
                    .anchor(Anchor::TopCenter)
                    .trigger(
                        Button::new(("chain-link-btn", k))
                            .outline()
                            .h(px(22. * z))
                            .px(px(7. * z))
                            .accessibility_label(link_symbol(link, errors))
                            .child(
                                div()
                                    .text_size(px(12. * z))
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .child(link_symbol(link, errors)),
                            )
                            .tooltip(tr!("chain.link_title")),
                    )
                    .content(move |_, _, cx| {
                        let popover = cx.entity();
                        let options = [
                            (Link::Pipe, false, tr!("chain.link_pipe")),
                            (Link::Pipe, true, tr!("chain.link_pipe_errors")),
                            (Link::And, false, tr!("chain.link_and")),
                            (Link::Or, false, tr!("chain.link_or")),
                            (Link::Then, false, tr!("chain.link_then")),
                        ];
                        let rows: Vec<Button> = options
                            .into_iter()
                            .enumerate()
                            .map(|(ix, (option, merge, hint))| {
                                let (this, popover) = (this.clone(), popover.clone());
                                menu_row(
                                    SharedString::from(format!("chain-link-{k}-{ix}")),
                                    link_symbol(option, merge),
                                    hint,
                                    "",
                                    cx,
                                )
                                .selected(option == link && merge == errors)
                                .on_click(move |_, window, cx| {
                                    popover.update(cx, |state, cx| state.dismiss(window, cx));
                                    this.update(cx, |this, cx| this.set_link(k, option, merge, cx));
                                })
                            })
                            .collect();
                        v_flex().w(px(380.)).gap_1().children(rows)
                    }),
            )
            .child(line())
            .into_any_element()
    }

    /// "Düğüm ekle": arama kutulu liste. Düz komut ya da tanımlı parametrik komut eklenir.
    fn render_add(&self, specs: &[CommandSpec], cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let search = self.search.clone();
        let specs = specs.to_vec();
        let lang = current(cx);
        Popover::new("chain-add")
            .anchor(Anchor::TopLeft)
            .trigger(
                Button::new("chain-add")
                    .icon(Lucide::Plus)
                    .label(tr!("chain.add"))
                    .small()
                    .outline(),
            )
            .content(move |_, _, cx| {
                let popover = cx.entity();
                let query = search.read(cx).value().to_string();
                let names: Vec<String> = specs.iter().map(|s| spec_name(s, lang)).collect();
                let tags: Vec<String> = specs.iter().map(|s| s.tags.join(" ")).collect();
                let helps: Vec<String> =
                    specs.iter().map(|s| s.help.get(lang).to_string()).collect();
                let order: Vec<usize> = if query.trim().is_empty() {
                    (0..specs.len()).collect()
                } else {
                    fuzzy::search(
                        &query,
                        specs.iter().enumerate().map(|(i, s)| {
                            vec![
                                fuzzy::Field {
                                    text: &names[i],
                                    weight: 3,
                                },
                                fuzzy::Field {
                                    text: &s.id,
                                    weight: 2,
                                },
                                fuzzy::Field {
                                    text: &tags[i],
                                    weight: 2,
                                },
                                fuzzy::Field {
                                    text: &helps[i],
                                    weight: 1,
                                },
                            ]
                        }),
                    )
                    .into_iter()
                    .map(|m| m.index)
                    .collect()
                };

                let plain = {
                    let (this, popover) = (this.clone(), popover.clone());
                    menu_row(
                        "chain-add-plain",
                        Icon::new(Lucide::SquareTerminal).small(),
                        tr!("chain.plain"),
                        tr!("chain.plain_add_hint"),
                        cx,
                    )
                    .on_click(move |_, window, cx| {
                        popover.update(cx, |state, cx| state.dismiss(window, cx));
                        this.update(cx, |this, cx| this.add_node(Node::plain(""), window, cx));
                    })
                };
                let items: Vec<AnyElement> = order
                    .into_iter()
                    .take(40)
                    .map(|ix| {
                        let def = specs[ix].clone();
                        let (this, popover) = (this.clone(), popover.clone());
                        menu_row(
                            SharedString::from(format!("chain-pick-{}", def.id)),
                            Icon::new(Lucide::SlidersHorizontal).small(),
                            names[ix].clone(),
                            helps[ix].clone(),
                            cx,
                        )
                        .on_click(move |_, window, cx| {
                            popover.update(cx, |state, cx| state.dismiss(window, cx));
                            this.update(cx, |this, cx| {
                                this.add_node(Node::param(&def), window, cx)
                            });
                        })
                        .into_any_element()
                    })
                    .collect();
                let empty = !query.trim().is_empty() && items.is_empty();

                v_flex()
                    .w(px(380.))
                    .gap_2()
                    .child(plain)
                    .child(div().w_full().h(px(1.)).bg(cx.theme().border))
                    .child(Input::new(&search).prefix(Icon::new(Lucide::Search).small()))
                    .child(
                        v_flex()
                            .id("chain-add-list")
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .gap_1()
                            .children(items),
                    )
                    .when(empty, |el| {
                        el.child(div().text_xs().child(tr!("chain.no_results")))
                    })
            })
            .into_any_element()
    }

    fn render_inspector(
        &self,
        specs: &[CommandSpec],
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match self.selected {
            Select::Input => self.render_input_choice(cx),
            Select::Output => self.render_output_choice(c, cx),
            Select::Node(ix) => self.render_node_inspector(ix, specs, c, cx),
        };
        v_flex()
            .gap_2()
            .p_3()
            .rounded(c.radius)
            .border_1()
            .border_color(c.border)
            .child(body)
            .into_any_element()
    }

    fn render_input_choice(&self, cx: &mut Context<Self>) -> AnyElement {
        let file = self.chain.input.is_some();
        v_flex()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("chain.input")),
            )
            .child(muted(tr!("chain.input_hint"), Colors::of(cx)))
            .child(
                Radio::new("chain-input-none")
                    .checked(!file)
                    .label(tr!("chain.input_none"))
                    .on_click(cx.listener(|this, _, _, cx| this.set_input(false, cx))),
            )
            .child(
                Radio::new("chain-input-file")
                    .checked(file)
                    .label(tr!("chain.input_file"))
                    .on_click(cx.listener(|this, _, _, cx| this.set_input(true, cx))),
            )
            .when(file, |el| {
                el.child(label(tr!("chain.path"), cx).child(Input::new(&self.input_path)))
            })
            .into_any_element()
    }

    /// Çıkış düğümü: zincirin bütününün çıktısı nereye gidecek.
    fn render_output_choice(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let output = &self.chain.output;
        let this = cx.entity();
        let on_change = Rc::new(move |redirect: Redirect, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.set_output(redirect, cx));
        });
        let this = cx.entity();
        v_flex()
            .gap_3()
            .child(param::redirect_view("chain-output", output, on_change, cx))
            .when(output.writes_file(), |el| {
                el.child(label(tr!("chain.path"), cx).child(Input::new(&self.output_path)))
                    .child(param::sudo_row(
                        "chain-output-sudo",
                        tr!("chain.output_sudo"),
                        tr!("chain.output_sudo_hint"),
                        self.chain.output_sudo,
                        move |on, _, cx| {
                            this.update(cx, |this, cx| {
                                this.chain.output_sudo = on;
                                this.changed(cx);
                            })
                        },
                        cx,
                    ))
            })
            .child(muted(tr!("chain.output_hint"), c))
            .into_any_element()
    }

    fn render_node_inspector(
        &self,
        ix: usize,
        specs: &[CommandSpec],
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(node) = self.chain.nodes.get(ix) else {
            return muted(tr!("chain.inspector_empty"), c);
        };
        let lang = current(cx);
        let title = match &node.body {
            Body::Param { spec, .. } => specs
                .iter()
                .find(|s| s.id == *spec)
                .map_or_else(|| spec.clone(), |def| spec_name(def, lang)),
            Body::Plain { .. } => tr!("chain.plain").to_string(),
        };
        let header = h_flex()
            .gap_1()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(format!("{}. {title}", ix + 1)),
            )
            .child(
                Button::new("chain-left")
                    .icon(Lucide::ArrowLeft)
                    .ghost()
                    .small()
                    .tooltip(tr!("chain.move_left"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if ix > 0 {
                            this.move_node(ix, ix - 1, window, cx);
                        }
                    })),
            )
            .child(
                Button::new("chain-right")
                    .icon(Lucide::ArrowRight)
                    .ghost()
                    .small()
                    .tooltip(tr!("chain.move_right"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if ix + 1 < this.chain.nodes.len() {
                            this.move_node(ix, ix + 1, window, cx);
                        }
                    })),
            );

        let mut panel = v_flex().gap_2().child(header);
        match &self.inspect {
            Some(Inspect::Param {
                node: at, editor, ..
            }) if *at == ix => {
                panel = panel.child(editor.clone());
            }
            Some(Inspect::Plain {
                node: at, editor, ..
            }) if *at == ix => {
                panel = panel.child(Textarea::new(editor));
            }
            _ => {
                return panel
                    .child(muted(tr!("chain.missing"), c))
                    .child(muted(tr!("chain.missing_hint"), c))
                    .into_any_element();
            }
        }

        let own = own_redirect(node);
        panel
            .when(!own.is_empty(), |el| {
                el.child(
                    h_flex()
                        .gap_2()
                        .child(Tag::secondary().child(own))
                        .child(muted(tr!("chain.own_redirect"), c))
                        .child(
                            Button::new("chain-own-clear")
                                .xsmall()
                                .outline()
                                .label(tr!("chain.own_redirect_clear"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(node) = this.chain.nodes.get_mut(ix) {
                                        node.redirect = Redirect::default();
                                    }
                                    this.changed(cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_preview(
        &self,
        command: &str,
        warnings: &[ChainWarning],
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = if command.is_empty() {
            muted(tr!("chain.preview_empty"), c)
        } else {
            param::command_text(command, cx)
        };
        v_flex()
            .gap_2()
            .when(self.show_command, |el| {
                el.child(muted(tr!("chain.preview"), c))
                    .child(div().p_2().rounded(c.radius).bg(c.canvas).child(text))
            })
            .children(warnings.iter().map(|w| self.warning_row(w, c, cx)))
            .into_any_element()
    }

    fn warning_row(&self, warning: &ChainWarning, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let row = h_flex()
            .gap_2()
            .items_center()
            .child(
                Icon::new(Lucide::TriangleAlert)
                    .small()
                    .text_color(c.warning),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .child(warning_text(warning)),
            );
        match *warning {
            ChainWarning::SudoRedirect => row
                .child(
                    Button::new("chain-apply")
                        .small()
                        .outline()
                        .label(tr!("chain.warn_apply"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chain.output_sudo = true;
                            this.changed(cx);
                        })),
                )
                .into_any_element(),
            _ => row.into_any_element(),
        }
    }

    /// Tuvalin üstündeki satır: düğüm ekle ve yakınlık.
    fn render_toolbar(&self, specs: &[CommandSpec], cx: &mut Context<Self>) -> AnyElement {
        let z = self.scale();
        let hint = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_xs()
            .text_color(Colors::of(cx).muted_fg)
            .text_right()
            .child(tr!("chain.pan_hint"));
        h_flex()
            .w_full()
            .gap_1()
            .justify_between()
            .child(self.render_add(specs, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .gap_1()
                    .child(hint)
                    .child(
                        Button::new("chain-zoom-out")
                            .icon(Lucide::ZoomOut)
                            .small()
                            .ghost()
                            .tooltip(tr!("chain.zoom_out"))
                            .disabled(z <= ZOOM_MIN)
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_by(-ZOOM_STEP, cx))),
                    )
                    .child(
                        Button::new("chain-zoom-reset")
                            .label(format!("%{:.0}", z * 100.))
                            .small()
                            .ghost()
                            .tooltip(tr!("chain.zoom_reset"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.zoom_to(1., cx);
                            })),
                    )
                    .child(
                        Button::new("chain-zoom-in")
                            .icon(Lucide::ZoomIn)
                            .small()
                            .ghost()
                            .tooltip(tr!("chain.zoom_in"))
                            .disabled(z >= ZOOM_MAX)
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, cx))),
                    )
                    .child(
                        Button::new("chain-zoom-fit")
                            .icon(Lucide::Maximize)
                            .label(tr!("chain.zoom_fit"))
                            .small()
                            .outline()
                            .tooltip(if self.zoom.is_none() {
                                tr!("chain.zoom_fit_off")
                            } else {
                                tr!("chain.zoom_fit_on")
                            })
                            .selected(self.zoom.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_fit(cx))),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ChainEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Tuvalin genişliği çizimden sonra belli olur; sığdırma bir sonraki karede düzelir.
        if self.zoom.is_none() {
            let before = self.scale();
            cx.on_next_frame(window, move |this, _, cx| {
                if this.zoom.is_none() && (this.scale() - before).abs() > 0.001 {
                    cx.notify();
                }
            });
        }
        let specs = self.library.read(cx).specs().to_vec();
        let c = Colors::of(cx);
        let command = self.chain.build(&specs);
        let warnings = self.chain.warnings(&specs);
        v_flex()
            .gap_3()
            .child(self.render_toolbar(&specs, cx))
            .child(self.render_canvas(&specs, &warnings, c, cx))
            .when(self.show_command || !warnings.is_empty(), |el| {
                el.child(self.render_preview(&command, &warnings, c, cx))
            })
            .child(self.render_inspector(&specs, c, cx))
    }
}

fn rule(color: Hsla, z: f32) -> Div {
    div()
        .w(px(RULE_W * z))
        .h(px((2. * z).max(1.)))
        .flex_shrink_0()
        .bg(color)
}

fn muted(text: SharedString, c: Colors) -> AnyElement {
    div()
        .text_xs()
        .text_color(c.muted_fg)
        .child(text)
        .into_any_element()
}

fn spec_name(spec: &CommandSpec, lang: &str) -> String {
    let name = spec.name.get(lang);
    if name.is_empty() {
        spec.id.clone()
    } else {
        name.to_string()
    }
}

fn link_symbol(link: Link, errors: bool) -> String {
    if link == Link::Pipe && errors {
        format!("2>&1 {}", link.symbol())
    } else {
        link.symbol().to_string()
    }
}

/// Düğümün kendi yönlendirmesi; bağlantıda görünen `2>&1 |` dışında.
fn own_redirect(node: &Node) -> String {
    let mut redirect = node.redirect.clone();
    if redirect.stdout == Stdout::Screen && redirect.stderr == Stderr::WithStdout {
        redirect.stderr = Stderr::Screen;
    }
    redirect.suffix(false).trim().to_string()
}

fn file_path(redirect: &Redirect) -> Option<String> {
    match &redirect.stdout {
        Stdout::File(path) | Stdout::Append(path) => Some(path.clone()),
        _ => None,
    }
}

/// Alandaki yol; boşsa konsolda doldurulacak yer tutucu.
fn path_text(field: &Entity<InputState>, cx: &App) -> String {
    match field.read(cx).value().trim() {
        "" => INPUT_FILE.to_string(),
        path => path.to_string(),
    }
}

fn output_text(chain: &Chain) -> SharedString {
    match chain.output.suffix(false).trim() {
        "" => tr!("chain.output_screen"),
        text => SharedString::from(text.to_string()),
    }
}

fn warning_index(warning: &ChainWarning) -> Option<usize> {
    match *warning {
        ChainWarning::Empty(ix) | ChainWarning::PipeTakesLast(ix) => Some(ix),
        ChainWarning::SudoRedirect => None,
    }
}

fn warning_text(warning: &ChainWarning) -> SharedString {
    match *warning {
        ChainWarning::Empty(ix) => tr!("chain.warn_empty", n = ix + 1),
        ChainWarning::SudoRedirect => tr!("chain.warn_sudo"),
        ChainWarning::PipeTakesLast(ix) => tr!("chain.warn_pipe", n = ix + 1),
    }
}
