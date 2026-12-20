//! Son komutlar sekmesi: en yeni üstte; kopyala, çalıştır, yapıştır, kalıp olarak sakla.

use chrono::TimeZone as _;
use cmd_builder_core::Source;
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        tag::Tag,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{BuilderView, param::command_text};
use crate::{cards::CardRun, i18n, i18n::tr};

impl BuilderView {
    pub(super) fn render_runs(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut list = v_flex().w_full().gap_1();
        if self.runs.is_empty() {
            list = list.child(div().text_color(muted).child(tr!("builder.runs_empty")));
        }
        for (ix, run) in self.runs.iter().enumerate() {
            list = list.child(self.run_row(ix, run, cx));
        }
        let clear = Button::new("runs-clear")
            .small()
            .outline()
            .label(tr!("builder.runs_clear"))
            .on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                let me = cx.entity();
                BuilderView::confirm(
                    window,
                    cx,
                    tr!("builder.runs_clear_title"),
                    tr!("builder.runs_clear_body"),
                    move |_, cx| me.update(cx, |this, cx| this.clear_runs(cx)),
                );
            }));
        v_flex()
            .w_full()
            .gap_3()
            .when(!self.runs.is_empty(), |el| {
                el.child(h_flex().justify_end().child(clear))
            })
            .child(list)
            .into_any_element()
    }

    fn run_row(&self, ix: usize, run: &CardRun, cx: &mut Context<Self>) -> AnyElement {
        let lang = i18n::current(cx);
        let (muted, border) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.border)
        };
        let when = chrono::Local
            .timestamp_millis_opt(run.last_used)
            .single()
            .map(|time| time.format("%d.%m.%Y %H:%M").to_string())
            .unwrap_or_default();
        let kind = if run.copied {
            Tag::info().child(tr!("builder.copied_kind"))
        } else {
            Tag::primary().child(tr!("builder.ran_kind"))
        };
        let param = match &run.source {
            Source::Param { spec, state } => self
                .library
                .read(cx)
                .spec(spec)
                .map(|spec| (spec.clone(), state.clone())),
            _ => None,
        };
        let suggested = match &param {
            Some((spec, state)) => spec.suggest_name(state, lang),
            None => self.card.title.clone(),
        };

        let (cmd, src) = (run.command.clone(), run.source.clone());
        let again = Button::new(SharedString::from(format!("run-again-{ix}")))
            .small()
            .ghost()
            .icon(Lucide::Play)
            .tooltip(tr!("builder.run"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.run(cmd.clone(), src.clone(), window, cx)
            }));

        let (cmd, src) = (run.command.clone(), run.source.clone());
        let copy = Button::new(SharedString::from(format!("run-copy-{ix}")))
            .small()
            .ghost()
            .icon(Lucide::Copy)
            .tooltip(tr!("command.copy"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.copy(cmd.clone(), src.clone(), window, cx)
            }));

        let (cmd, src) = (run.command.clone(), run.source.clone());
        let paste = Button::new(SharedString::from(format!("run-paste-{ix}")))
            .small()
            .ghost()
            .icon(Lucide::ClipboardPaste)
            .tooltip(tr!("builder.paste"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.load_source(&cmd, &src, None, window, cx);
            }));

        let (cmd, src) = (run.command.clone(), run.source.clone());
        let save = Button::new(SharedString::from(format!("run-save-{ix}")))
            .small()
            .ghost()
            .icon(Lucide::BookmarkPlus)
            .tooltip(tr!("builder.save_as"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_save_dialog(cmd.clone(), src.clone(), suggested.clone(), window, cx)
            }));

        h_flex()
            .id(SharedString::from(format!("run-row-{ix}")))
            .w_full()
            .gap_2()
            .items_center()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(border)
            .child(div().text_sm().text_color(muted).child(when))
            .child(kind)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .child(command_text(&run.command, cx)),
            )
            .child(again)
            .child(copy)
            .child(paste)
            .child(save)
            .into_any_element()
    }

    pub(super) fn clear_runs(&mut self, cx: &mut Context<Self>) {
        self.runs.clear();
        let id = self.card.id;
        self.library
            .update(cx, |library, cx| library.clear_runs(id, cx));
        cx.notify();
    }
}
