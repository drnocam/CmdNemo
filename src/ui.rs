//! Birkaç ekranda ortak kullanılan küçük öğeler.

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

/// Alan başlığı; altına denetimler eklenir.
pub fn label(text: SharedString, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    v_flex()
        .gap_1()
        .child(div().text_sm().text_color(muted).child(text))
}

/// Listede sola yaslı seçenek: öndeki simge, ad ve altında açıklaması.
pub fn menu_row(
    id: impl Into<ElementId>,
    lead: impl IntoElement,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    let (title, hint) = (title.into(), hint.into());
    Button::new(id)
        .ghost()
        .small()
        .accessibility_label(title.clone())
        .w_full()
        .h_auto()
        .px_2()
        .py_1()
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .items_center()
                .child(
                    div()
                        .w(px(60.))
                        .flex_shrink_0()
                        .flex()
                        .justify_center()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().primary)
                        .child(lead),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(div().text_sm().child(title))
                        .when(!hint.is_empty(), |el| {
                            el.child(
                                div()
                                    .w_full()
                                    .text_xs()
                                    .text_color(muted)
                                    .whitespace_normal()
                                    .child(hint),
                            )
                        }),
                ),
        )
}
