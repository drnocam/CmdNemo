//! Terminal çıktısında Ctrl+tık menüsünden açılan resmi gösteren pencere.

use std::path::PathBuf;

use gpui_kit::{
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        v_flex,
    },
    *,
};

use crate::i18n::tr;

pub fn open(path: PathBuf, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = SharedString::from(name);
    let folder = path
        .parent()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder = SharedString::from(folder);
    // Pencereyle birlikte bırakılır: dosya değişirse sonraki açılışta yeniden okunur.
    let cache = RetainAllImageCache::new(cx);
    window.open_dialog(cx, move |dialog, window, cx| {
        let muted = cx.theme().muted_foreground;
        let view = window.viewport_size();
        // Başlık, düğmeler ve pencere boşlukları dışında kalan yükseklik.
        let room = (view.height - px(300.)).max(px(120.));
        let (system, reveal) = (path.clone(), path.clone());
        dialog
            .title(
                // Sağdaki kapatma düğmesine yer kalsın.
                div().pr_6().truncate().child(name.clone()),
            )
            .w(px(1100.).min(view.width - px(48.)))
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(folder.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_h(px(120.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                img(path.clone())
                                    .image_cache(&cache)
                                    .id("image-view")
                                    .max_w_full()
                                    .max_h(room)
                                    .object_fit(ObjectFit::ScaleDown)
                                    .with_loading(|| {
                                        div().child(tr!("image.loading")).into_any_element()
                                    })
                                    .with_fallback(|| {
                                        div().child(tr!("image.failed")).into_any_element()
                                    }),
                            ),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("image-view-folder")
                            .outline()
                            .label(tr!("image.folder"))
                            .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                    )
                    .child(
                        Button::new("image-view-system")
                            .outline()
                            .label(tr!("image.system"))
                            .on_click(move |_, _, cx| cx.open_with_system(&system)),
                    )
                    .child(
                        Button::new("image-view-close")
                            .primary()
                            .label(tr!("image.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    });
}
