//! Sağ panelin yapay zekâ sekmesi: soru kutusu, yazışma ve komut kartları.
//! Yazışma yalnız bellektedir. Komutlar kendiliğinden çalıştırılmaz.

use std::path::PathBuf;

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputEvent, Textarea, TextareaState},
        scroll::ScrollableElement as _,
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    ai::{self, Choice, Part, Turn},
    ai_form, form,
    i18n::{self, Language, tr},
    library::Library,
    template,
    terminal::Output,
    vault::Vault,
    vault_view::Gate,
};

/// Eklenen terminal çıktısının en fazla satır ve karakter sayısı.
const OUTPUT_LINES: usize = 100;
const OUTPUT_CHARS: usize = 12_000;

pub enum AiEvent {
    Send { command: String, run: bool },
}

/// Soru sorulurken etkin olan terminal.
#[derive(Clone, Default)]
pub struct Around {
    pub folder: Option<PathBuf>,
    pub output: Option<Output>,
}

enum Entry {
    Question { text: SharedString, attached: bool },
    Answer(Vec<Part>),
    Error(SharedString),
}

pub struct AiPanel {
    library: Entity<Library>,
    vault: Entity<Vault>,
    gate: Entity<Gate>,
    around: Box<dyn Fn(&App) -> Around>,
    input: Entity<TextareaState>,
    /// Gösterilen yazışma.
    entries: Vec<Entry>,
    /// Modele gönderilen yazışma; yanıtsız kalan soru burada durmaz.
    turns: Vec<Turn>,
    /// Sonraki soruyla gidecek terminal çıktısı.
    attached: Option<String>,
    waiting: Option<Task<()>>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<AiEvent> for AiPanel {}

impl AiPanel {
    pub fn new(
        library: Entity<Library>,
        vault: Entity<Vault>,
        around: impl Fn(&App) -> Around + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(true)
                .placeholder(tr!("ai.ask_hint"))
        });
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                    this.ask(window, cx);
                }
            }),
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.observe(&vault, |_, _, cx| cx.notify()),
            cx.observe_global_in::<Language>(window, |this, window, cx| {
                this.input.update(cx, |input, cx| {
                    input.set_placeholder(tr!("ai.ask_hint"), window, cx)
                });
            }),
        ];
        Self {
            gate: cx.new(|cx| Gate::new(vault.clone(), window, cx)),
            library,
            vault,
            around: Box::new(around),
            input,
            entries: Vec::new(),
            turns: Vec::new(),
            attached: None,
            waiting: None,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.input.read(cx).value().trim().to_string();
        if question.is_empty() || self.waiting.is_some() {
            return;
        }
        let choice = Choice::load(self.library.read(cx));
        let Some(config) = choice.and_then(|choice| choice.config(self.vault.read(cx))) else {
            return;
        };
        self.vault.update(cx, |vault, cx| vault.touch(cx));
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));

        let attached = self.attached.take();
        self.entries.push(Entry::Question {
            text: question.clone().into(),
            attached: attached.is_some(),
        });
        let text = match attached {
            Some(output) => format!("{question}\n\nTerminal output:\n```text\n{output}\n```"),
            None => question,
        };
        let mut turns = self.turns.clone();
        turns.push(Turn { user: true, text });

        let shell = std::env::var("SHELL").unwrap_or_default();
        let shell = shell.rsplit('/').next().filter(|name| !name.is_empty());
        let folder = (self.around)(cx).folder;
        let folder = folder.as_ref().map(|folder| folder.to_string_lossy());
        let system = ai::system_prompt(shell.unwrap_or("sh"), folder.as_deref(), i18n::current(cx));
        let work = cx.background_spawn(async move {
            let answer = ai::ask(&config, &system, &turns)?;
            turns.push(Turn {
                user: false,
                text: answer.clone(),
            });
            anyhow::Ok((turns, answer))
        });
        self.waiting = Some(cx.spawn(async move |this, cx| {
            let answered = work.await;
            let _ = this.update(cx, |this, cx| {
                this.waiting = None;
                match answered {
                    Ok((turns, answer)) => {
                        this.turns = turns;
                        this.entries.push(Entry::Answer(ai::parts(&answer)));
                    }
                    Err(err) => this.entries.push(Entry::Error(format!("{err:#}").into())),
                }
                this.scroll.scroll_to_bottom();
                cx.notify();
            });
        }));
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Beklemeyi bırakır; gönderilmiş istek arka planda biter ve yanıtı atılır.
    fn stop(&mut self, cx: &mut Context<Self>) {
        self.waiting = None;
        self.entries.push(Entry::Error(tr!("ai.stopped")));
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.waiting = None;
        self.entries.clear();
        self.turns.clear();
        self.attached = None;
        cx.notify();
    }

    /// Terminaldeki seçimi, yoksa son satırları sonraki soruya ekler.
    fn attach(&mut self, cx: &mut Context<Self>) {
        self.attached = (self.around)(cx)
            .output
            .map(|output| output.recent(OUTPUT_LINES, OUTPUT_CHARS))
            .filter(|text| !text.trim().is_empty());
        cx.notify();
    }

    fn render_command(&self, ix: (usize, usize), command: &str, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let risky = ai::is_risky(command);
        let fields = template::has_fields(command);
        let id = |name: &str| SharedString::from(format!("ai-{name}-{}-{}", ix.0, ix.1));
        let panel = cx.entity();
        let send = |run: bool| {
            let (panel, command) = (panel.clone(), command.to_string());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let command = command.clone();
                panel.update(cx, |_, cx| cx.emit(AiEvent::Send { command, run }));
            }
        };
        let kept = command.to_string();
        let library = self.library.clone();
        v_flex()
            .w_full()
            .rounded_md()
            .border_1()
            .border_color(if risky { theme.danger } else { theme.border })
            .bg(theme.background)
            .child(
                div()
                    .p_2()
                    .text_sm()
                    .font_family(theme.mono_font_family.clone())
                    .whitespace_normal()
                    .child(command.to_string()),
            )
            .child(
                h_flex()
                    .px_1()
                    .pb_1()
                    .gap_1()
                    .child(div().flex_1().min_w_0().when(risky, |el| {
                        el.child(
                            h_flex()
                                .px_1()
                                .gap_1()
                                .text_xs()
                                .text_color(theme.danger)
                                .child(Icon::new(Lucide::TriangleAlert).xsmall())
                                .child(tr!("ai.risky")),
                        )
                    }))
                    .child(
                        Button::new(id("keep"))
                            .icon(Lucide::BookmarkPlus)
                            .ghost()
                            .xsmall()
                            .tooltip(tr!("command.keep"))
                            .on_click(move |_, window, cx| {
                                let target = form::Target::NewCard {
                                    command: kept.clone(),
                                    category: String::new(),
                                };
                                form::open(library.clone(), target, window, cx);
                            }),
                    )
                    .child(
                        Button::new(id("paste"))
                            .icon(Lucide::ClipboardPaste)
                            .ghost()
                            .xsmall()
                            .tooltip(tr!("command.paste_hint"))
                            .on_click(send(false)),
                    )
                    // Riskli ya da eksik alanlı komutu kullanıcı terminalde kendisi başlatır.
                    .when(!risky && !fields, |el| {
                        el.child(
                            Button::new(id("run"))
                                .icon(Icon::new(Lucide::Play).text_color(cx.theme().success))
                                .ghost()
                                .xsmall()
                                .tooltip(tr!("command.run_hint"))
                                .on_click(send(true)),
                        )
                    }),
            )
    }

    fn render_entry(&self, ix: usize, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let (muted, danger, accent) = (
            cx.theme().muted_foreground,
            cx.theme().danger,
            cx.theme().list_active,
        );
        match entry {
            Entry::Question { text, attached } => v_flex()
                .p_2()
                .gap_1()
                .rounded_md()
                .bg(accent)
                .text_sm()
                .child(div().whitespace_normal().child(text.clone()))
                .when(*attached, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr!("ai.with_output")),
                    )
                })
                .into_any_element(),
            Entry::Answer(parts) => v_flex()
                .gap_2()
                .children(parts.iter().enumerate().map(|(part_ix, part)| {
                    match part {
                        Part::Text(text) => div()
                            .text_sm()
                            .whitespace_normal()
                            .child(text.clone())
                            .into_any_element(),
                        Part::Command(command) => self
                            .render_command((ix, part_ix), command, cx)
                            .into_any_element(),
                    }
                }))
                .into_any_element(),
            Entry::Error(text) => div()
                .text_sm()
                .text_color(danger)
                .whitespace_normal()
                .child(text.clone())
                .into_any_element(),
        }
    }

    fn setup_button(&self, id: &'static str) -> Button {
        let (library, vault) = (self.library.clone(), self.vault.clone());
        Button::new(id).small().on_click(move |_, window, cx| {
            ai_form::open(library.clone(), vault.clone(), window, cx)
        })
    }

    fn render_input(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let waiting = self.waiting.is_some();
        let attached = self.attached.as_ref().map(|text| text.lines().count());
        v_flex()
            .flex_none()
            .p_2()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().sidebar_border)
            .child(Textarea::new(&self.input))
            .child(
                h_flex()
                    .gap_1()
                    .child(match attached {
                        Some(lines) => Button::new("ai-detach")
                            .icon(IconName::Close)
                            .label(tr!("ai.attached", count = lines))
                            .outline()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attached = None;
                                cx.notify();
                            })),
                        None => Button::new("ai-attach")
                            .icon(Lucide::Paperclip)
                            .label(tr!("ai.attach"))
                            .ghost()
                            .xsmall()
                            .tooltip(tr!("ai.attach_hint"))
                            .on_click(cx.listener(|this, _, _, cx| this.attach(cx))),
                    })
                    .child(div().flex_1())
                    .child(if waiting {
                        Button::new("ai-stop")
                            .label(tr!("ai.stop"))
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                    } else {
                        Button::new("ai-ask")
                            .icon(Lucide::Send)
                            .label(tr!("ai.ask"))
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.ask(window, cx)))
                    }),
            )
    }
}

impl Render for AiPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let choice = Choice::load(self.library.read(cx));
        let muted = cx.theme().muted_foreground;
        let panel = v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground);
        let Some(choice) = choice else {
            return panel
                .p_6()
                .gap_3()
                .items_center()
                .text_center()
                .text_sm()
                .text_color(muted)
                .child(Icon::new(Lucide::Sparkles))
                .child(tr!("ai.intro"))
                .child(tr!("ai.privacy"))
                .child(
                    self.setup_button("ai-setup")
                        .primary()
                        .label(tr!("ai.setup")),
                );
        };
        let locked = choice.config(self.vault.read(cx)).is_none();
        let empty = self.entries.is_empty();
        let entries: Vec<AnyElement> = self
            .entries
            .iter()
            .enumerate()
            .map(|(ix, entry)| self.render_entry(ix, entry, cx))
            .collect();
        panel
            .child(
                h_flex()
                    .flex_none()
                    .p_2()
                    .gap_1()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(choice.model.clone()),
                    )
                    .child(
                        Button::new("ai-clear")
                            .icon(Lucide::Trash)
                            .ghost()
                            .small()
                            .disabled(empty)
                            .tooltip(tr!("ai.clear"))
                            .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                    )
                    .child(
                        self.setup_button("ai-settings")
                            .icon(Lucide::SlidersHorizontal)
                            .ghost()
                            .tooltip(tr!("ai.setup_title")),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("ai-entries")
                            .size_full()
                            .p_2()
                            .gap_3()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .when(empty && !locked, |el| {
                                el.child(
                                    div()
                                        .p_4()
                                        .text_center()
                                        .text_sm()
                                        .text_color(muted)
                                        .child(tr!("ai.empty")),
                                )
                            })
                            .children(entries)
                            .when(self.waiting.is_some(), |el| {
                                el.child(
                                    h_flex()
                                        .gap_2()
                                        .text_sm()
                                        .text_color(muted)
                                        .child(Spinner::new().small())
                                        .child(tr!("ai.waiting")),
                                )
                            })
                            .when(locked, |el| {
                                el.child(
                                    v_flex()
                                        .gap_2()
                                        .p_2()
                                        .text_sm()
                                        .child(tr!("ai.locked"))
                                        .child(self.gate.clone()),
                                )
                            }),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
            .when(!locked, |el| el.child(self.render_input(cx)))
    }
}
