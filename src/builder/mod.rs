//! Builder kartı: hazır şablonlar, oluşturucu ve son komutlar.

mod composer;
pub mod param;
mod runs;
mod templates;

use std::rc::Rc;

use cmd_builder_core::{Source, State};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        Sizable as _, WindowExt as _,
        button::{Button, ButtonVariant, ButtonVariants as _},
        h_flex,
        notification::Notification,
        tab::{Tab, TabBar},
        v_flex,
    },
    *,
};

use crate::{
    cards::{CardDetail, CardRun, RUN_LIMIT, Template},
    db::SavedCommand,
    form::{self, Target},
    i18n::tr,
    library::{self, Library},
    source_editor::{SourceChanged, SourceEditor},
    template,
};

/// Builder kartının sekmeleri; dışarıdan yalnız `Templates` ile açılır.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BuilderTab {
    Templates,
    Builder,
    Runs,
}

/// Komutu etkin konsola yollar; `bool` ise çalıştırır.
pub type SendCommand = Rc<dyn Fn(String, bool, &mut Window, &mut App)>;

pub fn open(
    library: Entity<Library>,
    card_id: i64,
    send: SendCommand,
    window: &mut Window,
    cx: &mut App,
) {
    let rx = library.read(cx).load_card(card_id);
    window
        .spawn(cx, async move |cx| {
            // Kart yoksa ya da kanal kapandıysa diyalog açılmaz.
            let Ok(Some(detail)) = rx.recv().await else {
                return;
            };
            let _ = cx.update(|window, cx| {
                // Çift tıklama ikinci pencere açmasın.
                if window.has_active_dialog(cx) {
                    return;
                }
                let view = cx.new(|cx| BuilderView::new(library, detail, send, window, cx));
                window.open_dialog(cx, move |dialog, window, _| {
                    let width = px(form::WIDTH).min(window.viewport_size().width - px(48.));
                    dialog.w(width).child(view.clone())
                });
            });
        })
        .detach();
}

pub struct BuilderView {
    library: Entity<Library>,
    card: SavedCommand,
    templates: Vec<Template>,
    runs: Vec<CardRun>,
    editor: Entity<SourceEditor>,
    /// Oluşturucuda açılmış kalıp; "Kalıbı güncelle" onu değiştirir.
    editing: Option<i64>,
    tab: BuilderTab,
    send: SendCommand,
    /// Yeni eklenen ya da vurgulanan kalıp (~2 sn).
    highlight: Option<i64>,
    _subs: [Subscription; 2],
}

impl BuilderView {
    fn new(
        library: Entity<Library>,
        detail: CardDetail,
        send: SendCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Parametrik kart son seçimleriyle, öbürleri ilk kalıbıyla açılır.
        let first = detail.templates.first();
        let (command, source) = match library.read(cx).spec(&detail.card.spec) {
            Some(spec) => {
                let state = serde_json::from_str::<State>(&detail.card.state)
                    .unwrap_or_else(|_| spec.default_state());
                let spec = spec.id.clone();
                (String::new(), Source::Param { spec, state })
            }
            None => first
                .map(|template| (template.command.clone(), template.source.clone()))
                .unwrap_or_default(),
        };
        let editor = {
            let library = library.clone();
            cx.new(|cx| SourceEditor::new(library, &command, &source, false, window, cx))
        };
        let _subs = [
            cx.observe(&library, |this, _, cx| this.reload(cx)),
            cx.subscribe(&editor, |this, _, _: &SourceChanged, cx| {
                this.save_state(cx);
                cx.notify();
            }),
        ];
        Self {
            library,
            card: detail.card,
            templates: detail.templates,
            runs: detail.runs,
            editor,
            editing: None,
            tab: BuilderTab::Templates,
            send,
            highlight: None,
            _subs,
        }
    }

    /// Kart değişince detay yenilenir; oluşturucudaki anlık seçim ezilmez.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let rx = self.library.read(cx).load_card(self.card.id);
        cx.spawn(async move |this, cx| {
            let Ok(Some(detail)) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.apply_detail(detail, cx));
        })
        .detach();
    }

    fn apply_detail(&mut self, detail: CardDetail, cx: &mut Context<Self>) {
        self.card = detail.card;
        self.templates = detail.templates;
        self.runs = detail.runs;
        cx.notify();
    }

    fn save_state(&mut self, cx: &mut Context<Self>) {
        // Başka tanım ya da başka sekme açıksa kartın kendi durumu korunur.
        let Some((_, state)) = self
            .editor
            .read(cx)
            .param_state(cx)
            .filter(|(spec, _)| *spec == self.card.spec)
        else {
            return;
        };
        let id = self.card.id;
        self.library
            .update(cx, |library, _| library.put_state(id, &state));
    }

    /// Komutu oluşturucuda açar; `template` verilirse o kalıp güncellenebilir.
    fn load_source(
        &mut self,
        command: &str,
        source: &Source,
        template: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .update(cx, |editor, cx| editor.load(command, source, window, cx));
        self.editing = template;
        self.tab = BuilderTab::Builder;
        cx.notify();
    }

    /// Kopyala: çalıştırmadan konsola yapıştırır, geçmişe ekler; panoya dokunmaz.
    fn copy(
        &mut self,
        command: String,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.push_notification(Notification::success(tr!("command.copied")), cx);
        let run = CardRun {
            command,
            source,
            last_used: library::now(),
            copied: true,
        };
        let command = run.command.clone();
        self.push_run(run.clone());
        let id = self.card.id;
        self.library
            .update(cx, |library, cx| library.record_run(id, run, cx));
        let send = self.send.clone();
        send(command, false, window, cx);
        window.close_dialog(cx);
    }

    /// Çalıştır: yer tutucuysuz komut çalışır; yer tutuculuysa yalnız konsola yapıştırılır.
    fn run(
        &mut self,
        command: String,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let send = self.send.clone();
        if template::has_fields(&command) {
            send(command, false, window, cx);
        } else {
            let id = self.card.id;
            let run = CardRun {
                command: command.clone(),
                source,
                last_used: library::now(),
                copied: false,
            };
            self.push_run(run.clone());
            self.library.update(cx, |library, cx| {
                library.record_run(id, run, cx);
                library.mark_used(id, cx);
            });
            send(command, true, window, cx);
        }
        window.close_dialog(cx);
    }

    /// Geçmişe yeni kaydı bellekte de en üste alır; aynı komut tekrar edilmez.
    /// Kopya, çalıştırılmış kaydı silmez (db ile aynı kural).
    fn push_run(&mut self, run: CardRun) {
        if run.copied
            && self
                .runs
                .iter()
                .any(|old| !old.copied && old.command == run.command)
        {
            return;
        }
        self.runs.retain(|old| old.command != run.command);
        self.runs.insert(0, run);
        self.runs.truncate(RUN_LIMIT);
    }

    /// Onaylı işlem diyaloğu.
    fn confirm(
        window: &mut Window,
        cx: &mut App,
        title: SharedString,
        body: SharedString,
        on_ok: impl Fn(&mut Window, &mut App) + 'static,
    ) {
        let on_ok = Rc::new(on_ok);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let on_ok = on_ok.clone();
            dialog
                .title(title.clone())
                .description(body.clone())
                .ok_text(tr!("builder.delete_ok"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    on_ok(window, cx);
                    true
                })
        });
    }

    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let favorite = self.card.favorite;
        let title = self.card.title.clone();
        let me = cx.entity();

        h_flex()
            .w_full()
            .pr_8()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                Button::new("builder-favorite")
                    .small()
                    .ghost()
                    .icon(if favorite {
                        Lucide::StarOff
                    } else {
                        Lucide::Star
                    })
                    .tooltip(if favorite {
                        tr!("builder.unfavorite")
                    } else {
                        tr!("builder.favorite")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let id = this.card.id;
                        this.library
                            .update(cx, |library, cx| library.toggle_favorite(id, cx));
                    })),
            )
            .child(
                Button::new("builder-edit")
                    .small()
                    .ghost()
                    .icon(Lucide::Pencil)
                    .tooltip(tr!("form.edit"))
                    .on_click(move |_, window, cx| {
                        let library = me.read(cx).library.clone();
                        form::open(library, Target::Card(me.read(cx).card.clone()), window, cx);
                    }),
            )
            .into_any_element()
    }
}

impl Render for BuilderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let max_h = window.viewport_size().height * 0.8;
        let selected = match self.tab {
            BuilderTab::Templates => 0,
            BuilderTab::Builder => 1,
            BuilderTab::Runs => 2,
        };
        let tabs = TabBar::new("builder-tabs")
            .underline()
            .selected_index(selected)
            .child(Tab::new().label(tr!("builder.tab_templates")))
            .child(Tab::new().label(tr!("builder.tab_builder")))
            .child(Tab::new().label(tr!("builder.tab_runs")))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.tab = match ix {
                    0 => BuilderTab::Templates,
                    1 => BuilderTab::Builder,
                    _ => BuilderTab::Runs,
                };
                cx.notify();
            }));
        let body = match self.tab {
            BuilderTab::Templates => self.render_templates(cx),
            BuilderTab::Builder => self.editor.clone().into_any_element(),
            BuilderTab::Runs => self.render_runs(cx),
        };
        let footer = (self.tab == BuilderTab::Builder).then(|| self.render_composer_footer(cx));
        v_flex()
            .w_full()
            .max_h(max_h)
            .overflow_hidden()
            .gap_3()
            .child(self.render_header(cx))
            .child(tabs)
            .child(
                div()
                    .id("builder-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .children(footer)
    }
}
