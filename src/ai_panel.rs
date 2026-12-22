//! Sağ panelin yapay zekâ sekmesi: saklanan sohbetlerin listesi, açık sohbet, soru
//! kutusu ve komut kartları. Komutlar kendiliğinden çalıştırılmaz.

use std::{ops::Range, path::PathBuf, rc::Rc};

use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        scroll::ScrollableElement as _,
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    ai::{self, Choice, Part},
    ai_form, chat_form,
    chats::{self, Chat, Message},
    form,
    i18n::{self, Language, tr},
    library::{Library, now},
    notice::{self, Notification},
    template,
    vault::Vault,
    vault_view::Gate,
};

pub enum AiEvent {
    Send { command: String, run: bool },
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    List,
    /// Henüz sorusu olmayan sohbet; ilk soruyla kaydedilir.
    New,
    Chat(i64),
}

/// Bir sorunun yeri: sohbet kimliği ve sorulma zamanı.
type Place = (i64, i64);
type Folder = Box<dyn Fn(&App) -> Option<PathBuf>>;

pub struct AiPanel {
    library: Entity<Library>,
    vault: Entity<Vault>,
    gate: Entity<Gate>,
    /// Etkin terminalin klasörü.
    folder: Folder,
    input: Entity<TextareaState>,
    search: Entity<InputState>,
    view: View,
    /// Listede görünen sohbetler; arama ya da kayıtlar değişince yenilenir.
    found: Vec<i64>,
    /// Yanıtı beklenen soru. Görev düşünce gelen yanıt atılır.
    waiting: Option<(Place, Task<()>)>,
    /// Son hata ve ait olduğu soru; saklanmaz.
    error: Option<(Place, SharedString)>,
    scroll: ScrollHandle,
    list_scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<AiEvent> for AiPanel {}

impl AiPanel {
    pub fn new(
        library: Entity<Library>,
        vault: Entity<Vault>,
        folder: impl Fn(&App) -> Option<PathBuf> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(true)
                .placeholder(tr!("ai.ask_hint"))
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("ai.search")));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                    this.ask(window, cx);
                }
            }),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh(cx);
                }
            }),
            cx.observe(&library, |this, _, cx| this.refresh(cx)),
            cx.observe(&vault, |_, _, cx| cx.notify()),
            cx.observe_global_in::<Language>(window, |this, window, cx| {
                this.input.update(cx, |input, cx| {
                    input.set_placeholder(tr!("ai.ask_hint"), window, cx)
                });
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(tr!("ai.search"), window, cx)
                });
            }),
        ];
        let mut this = Self {
            gate: cx.new(|cx| Gate::new(vault.clone(), window, cx)),
            library,
            vault,
            folder: Box::new(folder),
            input,
            search,
            view: View::List,
            found: Vec::new(),
            waiting: None,
            error: None,
            scroll: ScrollHandle::new(),
            list_scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    /// Listeyi yeniler; silinmiş sohbet açık kalmaz, yanıtı da beklenmez.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let library = self.library.read(cx);
        let exists = |(id, asked): Place| {
            library
                .chat(id)
                .is_some_and(|chat| chat.message(asked).is_some())
        };
        if matches!(self.view, View::Chat(id) if library.chat(id).is_none()) {
            self.view = View::List;
        }
        if self.waiting.as_ref().is_some_and(|(at, _)| !exists(*at)) {
            self.waiting = None;
        }
        self.found = chats::found(library.chats(), &self.search.read(cx).value());
        cx.notify();
    }

    fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(View::New, cx);
        self.input.focus_handle(cx).focus(window, cx);
    }

    fn is_ready(&self, cx: &App) -> bool {
        Choice::load(self.library.read(cx))
            .is_some_and(|choice| choice.config(self.vault.read(cx)).is_some())
    }

    /// Kutudaki soruyu açık sohbete ekler; açık sohbet yoksa yenisini başlatır.
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.input.read(cx).value().trim().to_string();
        if question.is_empty() || self.waiting.is_some() || !self.is_ready(cx) {
            return;
        }
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let mut chat = match self.view {
            View::Chat(id) => self.library.read(cx).chat(id).cloned(),
            _ => None,
        }
        .unwrap_or_default();
        // Zaman kimlik yerine geçtiği için saat geri alınsa da artar.
        let last = chat.messages.last().map_or(0, |message| message.asked);
        let asked = now().max(last + 1);
        chat.updated = asked;
        chat.messages.push(Message {
            asked,
            question,
            ..Default::default()
        });
        let id = self
            .library
            .update(cx, |library, cx| library.save_chat(chat, cx));
        self.show(View::Chat(id), cx);
        self.request((id, asked), cx);
    }

    /// Kayıtlı soruyu, sohbette ondan önce gelenlerle birlikte modele gönderir.
    fn request(&mut self, at: Place, cx: &mut Context<Self>) {
        if self.waiting.is_some() {
            return;
        }
        self.vault.update(cx, |vault, cx| vault.touch(cx));
        let library = self.library.read(cx);
        let config = Choice::load(library).and_then(|choice| choice.config(self.vault.read(cx)));
        let (Some(config), Some(chat)) = (config, library.chat(at.0)) else {
            return;
        };
        let turns = chat.turns(at.1);
        let model = config.model.clone();

        let shell = std::env::var("SHELL").unwrap_or_default();
        let shell = shell.rsplit('/').next().filter(|name| !name.is_empty());
        let folder = (self.folder)(cx);
        let folder = folder.as_ref().map(|folder| folder.to_string_lossy());
        let system = ai::system_prompt(shell.unwrap_or("sh"), folder.as_deref(), i18n::current(cx));
        let work = cx.background_spawn(async move { ai::ask(&config, &system, &turns) });
        let task = cx.spawn(async move |this, cx| {
            let answered = work.await;
            let _ = this.update(cx, |this, cx| {
                this.waiting = None;
                match answered {
                    Ok(answer) => this.keep_answer(at, answer, model, cx),
                    Err(err) => this.error = Some((at, format!("{err:#}").into())),
                }
                if this.view == View::Chat(at.0) {
                    this.scroll.scroll_to_bottom();
                }
                cx.notify();
            });
        });
        self.error = None;
        self.waiting = Some((at, task));
        cx.notify();
    }

    fn keep_answer(
        &mut self,
        (id, asked): Place,
        answer: String,
        model: String,
        cx: &mut Context<Self>,
    ) {
        // Beklerken düzenlenmiş olabilir; güncel kayda yazılır.
        let Some(mut chat) = self.library.read(cx).chat(id).cloned() else {
            return;
        };
        let Some(message) = chat.messages.iter_mut().find(|m| m.asked == asked) else {
            return;
        };
        message.answer = answer;
        message.answered = now();
        message.model = model;
        chat.updated = message.answered;
        self.library
            .update(cx, |library, cx| library.save_chat(chat, cx));
    }

    /// Beklemeyi bırakır; gönderilmiş istek arka planda biter ve yanıtı atılır.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some((at, _)) = self.waiting.take() {
            self.error = Some((at, tr!("ai.stopped")));
        }
        cx.notify();
    }

    fn delete_chat(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.library.read(cx).chat(id).cloned() else {
            return;
        };
        self.library
            .update(cx, |library, cx| library.delete_chat(id, cx));
        self.notify_undo(tr!("ai.chat_deleted"), window, cx, move |library, cx| {
            library.save_chat(chat.clone(), cx);
        });
    }

    fn delete_message(&mut self, (id, asked): Place, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.library.read(cx).chat(id).cloned() else {
            return;
        };
        let Some(message) = chat.message(asked).cloned() else {
            return;
        };
        self.library
            .update(cx, |library, cx| library.delete_message(id, asked, cx));
        self.notify_undo(tr!("ai.message_deleted"), window, cx, move |library, cx| {
            library.restore_message(&chat, message.clone(), cx)
        });
    }

    fn notify_undo(
        &self,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
        undo: impl Fn(&mut Library, &mut Context<Library>) + 'static,
    ) {
        let (library, undo) = (self.library.clone(), Rc::new(undo));
        notice::push(
            window,
            Notification::info(text).toast(|toast| {
                toast
                    .action(move |_, _, cx| {
                        let (library, undo) = (library.clone(), undo.clone());
                        Button::new("undo")
                            .label(tr!("command.undo"))
                            .small()
                            .outline()
                            .on_click(cx.listener(move |toast, _, window, cx| {
                                library.update(cx, |library, cx| undo(library, cx));
                                toast.dismiss(window, cx);
                            }))
                    })
                    .autohide(true)
            }),
            cx,
        );
    }

    fn render_command(&self, ix: (i64, usize), command: &str, cx: &mut Context<Self>) -> Div {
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

    fn render_message(&self, id: i64, message: &Message, cx: &mut Context<Self>) -> AnyElement {
        let (muted, danger, accent) = (
            cx.theme().muted_foreground,
            cx.theme().danger,
            cx.theme().list_active,
        );
        let at = (id, message.asked);
        let name = |name: &str| SharedString::from(format!("ai-{name}-{}", at.1));
        let waiting = self.waiting.as_ref().is_some_and(|(place, _)| *place == at);
        let error = self.error.as_ref().filter(|(place, _)| *place == at);
        let error = error.map(|(_, text)| text.clone());
        let unanswered = message.answer.is_empty() && !waiting;
        v_flex()
            .gap_2()
            .child(
                v_flex()
                    .p_2()
                    .gap_1()
                    .rounded_md()
                    .bg(accent)
                    .child(
                        div()
                            .text_sm()
                            .whitespace_normal()
                            .child(message.question.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(muted)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(chats::date(message.asked)),
                            )
                            .child(
                                Button::new(name("edit"))
                                    .icon(Lucide::Pencil)
                                    .ghost()
                                    .xsmall()
                                    .tooltip(tr!("ai.edit"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let library = this.library.clone();
                                        let chat = library.read(cx).chat(at.0);
                                        let message = chat.and_then(|chat| chat.message(at.1));
                                        if let Some(message) = message.cloned() {
                                            chat_form::edit(library, at.0, &message, window, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new(name("delete"))
                                    .icon(Lucide::Trash)
                                    .ghost()
                                    .xsmall()
                                    .tooltip(tr!("ai.delete"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.delete_message(at, window, cx)
                                    })),
                            ),
                    ),
            )
            .children(
                ai::parts(&message.answer)
                    .into_iter()
                    .enumerate()
                    .map(|(ix, part)| match part {
                        Part::Text(text) => div()
                            .text_sm()
                            .whitespace_normal()
                            .child(text)
                            .into_any_element(),
                        Part::Command(command) => self
                            .render_command((at.1, ix), &command, cx)
                            .into_any_element(),
                    }),
            )
            .when(!message.answer.is_empty(), |el| {
                let date = chats::date(message.answered);
                el.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(format!("{date} · {}", message.model)),
                )
            })
            .when(waiting, |el| {
                el.child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(muted)
                        .child(Spinner::new().small())
                        .child(tr!("ai.waiting")),
                )
            })
            .when(unanswered, |el| {
                let color = if error.is_some() { danger } else { muted };
                el.child(
                    div()
                        .text_sm()
                        .text_color(color)
                        .whitespace_normal()
                        .child(error.unwrap_or_else(|| tr!("ai.unanswered"))),
                )
                .child(
                    h_flex().child(
                        Button::new(name("retry"))
                            .icon(Lucide::RefreshCw)
                            .label(tr!("ai.retry"))
                            .outline()
                            .xsmall()
                            .disabled(self.waiting.is_some() || !self.is_ready(cx))
                            .on_click(cx.listener(move |this, _, _, cx| this.request(at, cx))),
                    ),
                )
            })
            .into_any_element()
    }

    /// Listenin bir satırı. Satırlar eşit yükseklikte olmalı.
    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = *self.found.get(ix)?;
        let library = self.library.read(cx);
        let chat: &Chat = library.chat(id)?;
        let waiting = self.waiting.as_ref().is_some_and(|((at, _), _)| *at == id);
        let (title, date) = (chat.name().to_string(), chats::date(chat.updated));
        let count = tr!("ai.count", count = chat.messages.len());
        let command = chat.last_command().unwrap_or_default();
        let command = command.lines().next().unwrap_or_default().to_string();
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let row = v_flex()
            .id(("ai-chat", id as u64))
            .w_full()
            .px_3()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(theme.sidebar_border)
            .cursor_pointer()
            .hover(move |el| el.bg(hover))
            .child(
                h_flex()
                    .h_6()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(waiting, |el| el.child(Spinner::new().small()))
                    .child(
                        Button::new(("ai-rename", id as u64))
                            .icon(Lucide::Pencil)
                            .ghost()
                            .xsmall()
                            .tooltip(tr!("ai.rename"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                // Tıklama satıra geçip sohbeti açmasın.
                                cx.stop_propagation();
                                this.rename(id, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("ai-delete-chat", id as u64))
                            .icon(Lucide::Trash)
                            .ghost()
                            .xsmall()
                            .tooltip(tr!("ai.delete"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.delete_chat(id, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .h_5()
                    .truncate()
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .child(command),
            )
            .child(
                h_flex()
                    .h_5()
                    .justify_between()
                    .text_xs()
                    .text_color(muted)
                    .child(date)
                    .child(count),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.show(View::Chat(id), cx)));
        Some(row.into_any_element())
    }

    fn rename(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.library.read(cx).chat(id).cloned() {
            chat_form::rename(self.library.clone(), &chat, window, cx);
        }
    }

    fn setup_button(&self, id: &'static str) -> Button {
        let (library, vault) = (self.library.clone(), self.vault.clone());
        Button::new(id).small().on_click(move |_, window, cx| {
            ai_form::open(library.clone(), vault.clone(), window, cx)
        })
    }

    fn render_header(&self, view: View, cx: &mut Context<Self>) -> Div {
        let library = self.library.read(cx);
        let has_chats = !library.chats().is_empty();
        let title: SharedString = match view {
            View::List => SharedString::default(),
            View::New => tr!("ai.new_title"),
            View::Chat(id) => library
                .chat(id)
                .map(|chat| chat.name().to_string())
                .unwrap_or_default()
                .into(),
        };
        h_flex()
            .flex_none()
            .p_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().sidebar_border)
            .when(view != View::List && has_chats, |el| {
                el.child(
                    Button::new("ai-back")
                        .icon(Lucide::ArrowLeft)
                        .ghost()
                        .small()
                        .tooltip(tr!("ai.back"))
                        .on_click(cx.listener(|this, _, _, cx| this.show(View::List, cx))),
                )
            })
            .child(match view {
                View::List => div().flex_1().min_w_0().child(
                    Input::new(&self.search)
                        .small()
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small()),
                ),
                _ => div().flex_1().min_w_0().truncate().text_sm().child(title),
            })
            .when_some(
                match view {
                    View::Chat(id) => Some(id),
                    _ => None,
                },
                |el, id| {
                    el.child(
                        Button::new("ai-rename-open")
                            .icon(Lucide::Pencil)
                            .ghost()
                            .small()
                            .tooltip(tr!("ai.rename"))
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.rename(id, window, cx)),
                            ),
                    )
                },
            )
            .when(view != View::New, |el| {
                el.child(
                    Button::new("ai-new")
                        .icon(IconName::Plus)
                        .label(tr!("ai.new"))
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.start_new(window, cx))),
                )
            })
            .child(
                self.setup_button("ai-settings")
                    .icon(Lucide::SlidersHorizontal)
                    .ghost()
                    .tooltip(tr!("ai.setup_title")),
            )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.found.is_empty() {
            return div()
                .p_6()
                .text_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(tr!("ai.no_match"))
                .into_any_element();
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                uniform_list(
                    "ai-chats",
                    self.found.len(),
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range
                            .filter_map(|ix| this.render_row(ix, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.list_scroll)
                .size_full(),
            )
            .vertical_scrollbar(&self.list_scroll)
            .into_any_element()
    }

    fn render_input(&self, model: String, view: View, cx: &mut Context<Self>) -> Div {
        // Başka sohbetteki yanıt beklenirken soru sorulmaz ama o buradan durdurulmaz.
        let waiting = self.waiting.as_ref().map(|((id, _), _)| View::Chat(*id));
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(model),
                    )
                    .child(if waiting == Some(view) {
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
                            .disabled(waiting.is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.ask(window, cx)))
                    }),
            )
    }
}

impl Render for AiPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let library = self.library.read(cx);
        let choice = Choice::load(library);
        let has_chats = !library.chats().is_empty();
        let muted = cx.theme().muted_foreground;
        let panel = v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground);
        if choice.is_none() && !has_chats {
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
        }
        // Liste boşken doğrudan soru sorulabilir.
        let view = match self.view {
            View::List if !has_chats => View::New,
            view => view,
        };
        let panel = panel.child(self.render_header(view, cx));
        if view == View::List {
            return panel.child(self.render_list(cx));
        }
        let chat = match view {
            View::Chat(id) => self.library.read(cx).chat(id).cloned(),
            _ => None,
        }
        .unwrap_or_default();
        let messages: Vec<AnyElement> = chat
            .messages
            .iter()
            .map(|message| self.render_message(chat.id, message, cx))
            .collect();
        let ready = self.is_ready(cx);
        let locked = choice.is_some() && !ready;
        panel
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
                            .gap_4()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .when(messages.is_empty() && ready, |el| {
                                el.child(
                                    div()
                                        .p_4()
                                        .text_center()
                                        .text_sm()
                                        .text_color(muted)
                                        .child(tr!("ai.empty")),
                                )
                            })
                            .children(messages)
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
            .map(|el| match choice {
                Some(choice) if ready => el.child(self.render_input(choice.model, view, cx)),
                Some(_) => el,
                None => el.child(
                    h_flex().p_2().justify_center().child(
                        self.setup_button("ai-setup")
                            .primary()
                            .label(tr!("ai.setup")),
                    ),
                ),
            })
    }
}
