//! Yedek alma ve geri yükleme akışı: dosya penceresi, onay ve bildirimler.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use zeroize::Zeroizing;

use crate::{
    backup::{Backup, EXTENSION, File, Locked},
    db::{self, RestoreMode},
    i18n::tr,
    library::Library,
    notice::{self, Notification},
    password::{self, PasswordForm},
};

/// Yedek alır. `everything` oturumları, geçmişi ve ayarları da katar; o zaman önce
/// isteğe bağlı bir parola sorulur.
pub fn save(library: Entity<Library>, everything: bool, window: &mut Window, cx: &mut App) {
    if !everything {
        return save_as(library, false, None, window, cx);
    }
    let chosen = Rc::new(RefCell::new(None));
    let choose = chosen.clone();
    let form = cx.new(|cx| {
        PasswordForm::choose(
            tr!("backup.password_hint"),
            tr!("backup.password_next"),
            move |password, _, _| {
                *choose.borrow_mut() = Some(Zeroizing::new(password)).filter(|p| !p.is_empty());
                Task::ready(Ok(true))
            },
            window,
            cx,
        )
        .optional()
    });
    password::open(
        tr!("backup.password_title"),
        form,
        move |window, cx| {
            let password = chosen.borrow_mut().take();
            save_as(library.clone(), true, password, window, cx)
        },
        window,
        cx,
    );
}

/// Yeri sorup yedeği yazar.
fn save_as(
    library: Entity<Library>,
    everything: bool,
    password: Option<Zeroizing<String>>,
    window: &mut Window,
    cx: &mut App,
) {
    let dir = dirs::document_dir()
        .filter(|dir| dir.is_dir())
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("/"));
    let kind = if everything { "full" } else { "commands" };
    let picked = cx.prompt_for_new_path(&dir, Some(&file_name(kind)));
    window
        .spawn(cx, async move |cx| {
            // Kanal yanıtsız kapanırsa pencere vazgeçilmiş sayılır.
            let Ok(picked) = picked.await else { return };
            let written = async {
                let Some(mut path) = picked? else {
                    return anyhow::Ok(None);
                };
                if path.extension().is_none() {
                    path.set_extension(EXTENSION);
                }
                let rx = cx.update(|_, cx| library.read(cx).export(everything))?;
                let backup = rx.recv().await??;
                let count = backup.command_count();
                cx.background_executor()
                    .spawn(async move {
                        backup.write(&path, password.as_ref().map(|text| text.as_str()))
                    })
                    .await?;
                Ok(Some(count))
            }
            .await;
            let _ = cx.update(|window, cx| match written {
                Ok(None) => {}
                Ok(Some(count)) => notice::push(
                    window,
                    Notification::success(tr!("backup.saved", count = count)),
                    cx,
                ),
                Err(err) => fail(tr!("backup.save_failed"), &err, window, cx),
            });
        })
        .detach();
}

/// Yedek dosyasını seçtirir, okur ve ne yapılacağını sorar.
pub fn load(library: Entity<Library>, window: &mut Window, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr!("backup.pick")),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(picked) = picked.await else { return };
            let read = async {
                let Some(path) = picked?.and_then(|paths| paths.into_iter().next()) else {
                    return anyhow::Ok(None);
                };
                let backup = cx
                    .background_executor()
                    .spawn(async move { Backup::read(&path) })
                    .await?;
                Ok(Some(backup))
            }
            .await;
            let _ = cx.update(|window, cx| match read {
                Ok(None) => {}
                Ok(Some(File::Open(backup))) => ask(library, *backup, window, cx),
                Ok(Some(File::Locked(locked))) => unlock(library, locked, window, cx),
                Err(err) => fail(tr!("backup.read_failed"), &err, window, cx),
            });
        })
        .detach();
}

/// Parolalı yedeğin parolasını sorar, doğruysa ne yapılacağını sormaya geçer.
fn unlock(library: Entity<Library>, locked: Locked, window: &mut Window, cx: &mut App) {
    let opened = Rc::new(RefCell::new(None));
    let slot = opened.clone();
    let form = cx.new(|cx| {
        PasswordForm::ask(
            tr!("backup.unlock_hint"),
            tr!("backup.unlock"),
            move |password, _, cx| {
                let (locked, slot) = (locked.clone(), slot.clone());
                let password = Zeroizing::new(password);
                let work = cx.background_spawn(async move { locked.open(&password) });
                cx.spawn(async move |_| {
                    let backup = work.await?;
                    let correct = backup.is_some();
                    *slot.borrow_mut() = backup;
                    Ok(correct)
                })
            },
            window,
            cx,
        )
    });
    password::open(
        tr!("backup.restore_title"),
        form,
        move |window, cx| {
            if let Some(backup) = opened.borrow_mut().take() {
                ask(library.clone(), backup, window, cx);
            }
        },
        window,
        cx,
    );
}

fn ask(library: Entity<Library>, backup: Backup, window: &mut Window, cx: &mut App) {
    let full = backup.personal.is_some();
    let summary = tr!(
        "backup.summary",
        cards = backup.cards.len(),
        count = backup.command_count()
    );
    window.open_dialog(cx, move |dialog, _, cx| {
        let action = |replace: bool| {
            let (library, backup) = (library.clone(), backup.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                apply(library.clone(), backup.clone(), replace, window, cx);
            }
        };
        let muted = cx.theme().muted_foreground;
        let replace_text = if full {
            tr!("backup.replace_all_text")
        } else {
            tr!("backup.replace_text")
        };
        dialog
            .title(tr!("backup.restore_title"))
            .w(px(480.))
            .child(
                v_flex()
                    .gap_3()
                    .text_sm()
                    .child(summary.clone())
                    .when(full, |el| el.child(tr!("backup.summary_full")))
                    .child(div().text_color(muted).child(tr!("backup.merge_text")))
                    .child(div().text_color(muted).child(replace_text)),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("backup-cancel")
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("backup-replace")
                            .danger()
                            .label(tr!("backup.replace"))
                            .on_click(action(true)),
                    )
                    .child(
                        Button::new("backup-merge")
                            .primary()
                            .label(tr!("backup.merge"))
                            .on_click(action(false)),
                    ),
            )
    });
}

fn apply(
    library: Entity<Library>,
    backup: Backup,
    replace: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let mode = if replace {
        match db::default_path() {
            Ok(path) => RestoreMode::Replace(safety_path(&path)),
            Err(err) => return fail(tr!("backup.restore_failed"), &err, window, cx),
        }
    } else {
        RestoreMode::Merge
    };
    // Oturumlar ve ayarlar yalnız açılışta okunur.
    let restart = replace && backup.personal.is_some();
    let rx = library.update(cx, |library, _| library.restore(backup, mode));
    window
        .spawn(cx, async move |cx| {
            let Ok(restored) = rx.recv().await else {
                return;
            };
            let _ = cx.update(|window, cx| match restored {
                Ok(_) if restart => cx.restart(),
                Ok(restored) => {
                    let count = restored.added;
                    library.update(cx, |library, cx| library.restored(restored.snapshot, cx));
                    let text = if replace {
                        tr!("backup.replaced", count = count)
                    } else {
                        tr!("backup.merged", count = count)
                    };
                    notice::push(window, Notification::success(text), cx);
                }
                Err(err) => fail(tr!("backup.restore_failed"), &err, window, cx),
            });
        })
        .detach();
}

/// Değiştirmeden önceki kayıtların saklandığı dosya, veritabanının yanında.
fn safety_path(database: &Path) -> PathBuf {
    let time = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    database.with_file_name(format!("{}{time}.{EXTENSION}", db::SAFETY_PREFIX))
}

fn file_name(kind: &str) -> String {
    format!(
        "cmdnemo-{kind}-{}.{EXTENSION}",
        chrono::Local::now().format("%Y-%m-%d")
    )
}

fn fail(title: SharedString, err: &anyhow::Error, window: &mut Window, cx: &mut App) {
    notice::push(
        window,
        Notification::error(format!("{err:#}")).title(title),
        cx,
    );
}
