//! Hakkında penceresi.

use std::sync::{Arc, LazyLock};

use gpui_kit::{
    assets::IconName as Lucide,
    component::{ActiveTheme as _, Sizable as _, WindowExt as _, button::Button, h_flex, v_flex},
    *,
};

use crate::{i18n::tr, update};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let png = include_bytes!("../assets/icon/256.png");
    Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec()))
});

pub fn open(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let updater = update::shared(cx);
    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        dialog.title(tr!("about.title")).w(px(420.)).child(
            v_flex()
                .gap_3()
                .items_center()
                .text_center()
                .text_sm()
                .child(img(ICON.clone()).size(px(88.)))
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("CmdNemo"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr!("about.version", version = env!("CARGO_PKG_VERSION"))),
                )
                .child(updater.clone())
                .child(tr!("about.tagline"))
                .child(div().text_color(muted).child(tr!("about.summary")))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("about-source")
                                .outline()
                                .small()
                                .icon(Lucide::ExternalLink)
                                .label(tr!("about.source"))
                                .on_click(|_, _, cx| cx.open_url(REPOSITORY)),
                        )
                        .child(
                            Button::new("about-issues")
                                .outline()
                                .small()
                                .icon(Lucide::ExternalLink)
                                .label(tr!("about.issues"))
                                .on_click(|_, _, cx| cx.open_url(&format!("{REPOSITORY}/issues"))),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr!("about.built_with")),
                ),
        )
    });
}
