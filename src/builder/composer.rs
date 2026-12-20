//! Oluşturucu sekmesinin altı: canlı komut ve düğmeler. Üstünde düz, parametrik ve
//! zincir kodun ortak düzenleyicisi durur.

use cmd_builder_core::Source;
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{BuilderView, param::command_text};
use crate::{i18n, i18n::tr, template};

impl BuilderView {
    /// Seçenekler kayarken yerinde durur.
    pub(super) fn render_composer_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let lang = i18n::current(cx);
        let (built, command, plain) = {
            let editor = self.editor.read(cx);
            (editor.build(cx), editor.command(cx), editor.is_plain())
        };
        let (source, spec, missing) = match built {
            Ok((_, source, spec)) => (source, spec, None),
            Err(message) => (Source::Plain, None, Some(message)),
        };
        let blocked = missing.is_some();
        let (border, warning) = {
            let theme = cx.theme();
            (theme.border, theme.warning)
        };
        let hint = if template::has_fields(&command) {
            tr!("command.paste_and_fill")
        } else {
            tr!("builder.run")
        };

        let (cmd, src) = (command.clone(), source.clone());
        let run = Button::new("composer-run")
            .primary()
            .small()
            .label(tr!("builder.run"))
            .tooltip(hint)
            .disabled(blocked)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.run(cmd.clone(), src.clone(), window, cx)
            }));

        let (cmd, src) = (command.clone(), source.clone());
        let copy = Button::new("composer-copy")
            .small()
            .outline()
            .icon(Lucide::Copy)
            .label(tr!("builder.copy"))
            .tooltip(tr!("command.copy"))
            .disabled(blocked)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.copy(cmd.clone(), src.clone(), window, cx)
            }));

        let suggested = match (&spec, &source) {
            (Some(spec), Source::Param { state, .. }) => spec.suggest_name(state, lang),
            _ => command.lines().next().unwrap_or_default().to_string(),
        };
        let (cmd, src) = (command.clone(), source.clone());
        let save = Button::new("composer-save")
            .small()
            .outline()
            .label(tr!("builder.save_as"))
            .disabled(blocked)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_save_dialog(cmd.clone(), src.clone(), suggested.clone(), window, cx)
            }));

        // Kalıp bu arada silinmiş olabilir.
        let editing = self
            .editing
            .and_then(|id| self.templates.iter().find(|known| known.id == id))
            .cloned();
        let update = editing.map(|template| {
            let title = template.title.clone();
            let (cmd, src) = (command.clone(), source.clone());
            Button::new("composer-update")
                .small()
                .outline()
                .label(tr!("builder.update"))
                .tooltip(tr!("builder.update_hint", name = title))
                .disabled(blocked)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.update_template(template.clone(), cmd.clone(), src.clone(), window, cx)
                }))
        });

        let editor = self.editor.clone();
        let reset = Button::new("composer-reset")
            .small()
            .ghost()
            .label(tr!("builder.reset"))
            .on_click(move |_, window, cx| {
                editor.update(cx, |editor, cx| editor.reset(window, cx));
            });

        v_flex()
            .w_full()
            .flex_none()
            .gap_3()
            .when(!plain && !command.is_empty(), |el| {
                el.child(
                    div()
                        .w_full()
                        .p_3()
                        .rounded_md()
                        .border_1()
                        .border_color(border)
                        .child(command_text(&command, cx)),
                )
            })
            .when_some(missing, |el, message| {
                el.child(div().text_sm().text_color(warning).child(message))
            })
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(run)
                    .child(copy)
                    .children(update)
                    .child(save)
                    .child(reset),
            )
            .into_any_element()
    }
}
