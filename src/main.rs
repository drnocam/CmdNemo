// Programın adı, üretilen dosyanın adıyla aynı: CmdNemo.
#![allow(non_snake_case)]

mod about;
mod ai;
mod ai_form;
mod ai_panel;
mod backup;
mod backup_view;
mod builder;
mod cards;
mod chain_editor;
mod chat_form;
mod chats;
mod crypto;
mod db;
mod form;
mod fuzzy;
mod help;
mod i18n;
mod image_view;
mod instance;
mod layout;
mod library;
mod man_import;
mod note_form;
mod notes;
mod notes_panel;
mod notice;
mod panel;
mod password;
mod seed;
mod settings;
mod shell;
mod sound;
mod source_editor;
mod spec_editor;
mod spec_form;
mod template;
mod terminal;
mod theme;
mod ui;
mod update;
mod vault;
mod vault_view;
mod workspace;

use std::{borrow::Cow, path::Path, sync::Arc};

use gpui_kit::{
    assets::{Assets, icon_assets},
    component::TitleBar,
    *,
};

use crate::{
    db::Store, i18n::tr, library::Library, notice::Notification, shell::Integration, vault::Vault,
    workspace::Workspace,
};

rust_i18n::i18n!("locales", fallback = "en");

icon_assets!(
    ExtraIcons,
    [
        Archive,
        ArchiveRestore,
        Bell,
        BookmarkPlus,
        ClipboardPaste,
        Columns2,
        ExternalLink,
        FolderClosed,
        FolderOpen,
        FolderSearch,
        Grid2x2,
        GripVertical,
        Import,
        Inbox,
        KeyRound,
        LayoutGrid,
        ListFilter,
        ListTodo,
        Lock,
        Paperclip,
        StickyNote,
        Pencil,
        Power,
        Rows2,
        Send,
        SlidersHorizontal,
        Sparkles,
        SquareArrowOutUpRight,
        Terminal,
        Trash,
        TriangleAlert,
        Ungroup,
        X,
        ZoomIn,
        ZoomOut
    ]
);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names = Assets.list(path)?;
        names.extend(ExtraIcons.list(path)?);
        Ok(names)
    }
}

fn main() {
    // Güncelleyici, indirdiği programın bu bilgisayarda açıldığını bununla sınar.
    if std::env::args().nth(1).as_deref() == Some("--version") {
        return println!("CmdNemo {}", env!("CARGO_PKG_VERSION"));
    }
    i18n::init();
    // Grafik ortam hiç başlatılmadan bak: program zaten açıksa pencere titremesin.
    let database = match db::default_path() {
        Ok(path) => path,
        Err(err) => return eprintln!("{}", tr!("app.no_data_path", error = format!("{err:#}"))),
    };
    let reopened = match instance::claim(&database) {
        Ok(Some(reopened)) => reopened,
        Ok(None) => return println!("{}", tr!("app.already_running")),
        Err(err) => {
            eprintln!("{err:#}");
            std::process::exit(1);
        }
    };
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            terminal::init(cx);
            panel::init(cx);
            workspace::init(cx);
            if let Err(err) = open(&database, reopened, cx) {
                eprintln!("{}", tr!("app.start_failed", error = format!("{err:#}")));
                cx.quit();
            }
        });
}

/// X11 pencere simgesi. Wayland simgeyi .desktop dosyasından, Windows .exe'den alır.
fn window_icon() -> Option<Arc<image::RgbaImage>> {
    let png = include_bytes!("../assets/icon/128.png");
    let icon = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    Some(Arc::new(icon.into_rgba8()))
}

fn open(
    database: &Path,
    reopened: async_channel::Receiver<()>,
    cx: &mut App,
) -> anyhow::Result<()> {
    let (errors_tx, errors) = async_channel::unbounded();
    let mut adopted = false;
    let opened = db::adopt_old(database).and_then(|copied| {
        adopted = copied;
        Store::open(Some(database), errors_tx.clone())
    });
    // Veritabanı açılamazsa (ör. bozuk dosya) konsollar yine çalışsın.
    let ((store, mut snapshot), warning) = match opened {
        Ok(opened) => (opened, None),
        Err(err) => (Store::open(None, errors_tx)?, Some(format!("{err:#}"))),
    };
    let sessions = (
        std::mem::take(&mut snapshot.sessions),
        std::mem::take(&mut snapshot.terminals),
    );
    let sealed = snapshot.vault.take();
    let library = cx.new(|_| Library::new(store, snapshot));
    let vault = cx.new(|_| Vault::new(library.clone(), sealed));

    let settings = library.read(cx);
    let name = settings
        .setting("theme")
        .unwrap_or(theme::DEFAULT)
        .to_string();
    let font_size = settings
        .setting("font_size")
        .and_then(|size| size.parse().ok())
        .unwrap_or(theme::DEFAULT_FONT_SIZE);
    let terminal = settings
        .setting("terminal_theme")
        .filter(|name| !name.is_empty())
        .map(|name| name.to_string().into());
    let font = |key| {
        let name = settings.setting(key).filter(|name| !name.is_empty())?;
        Some(name.to_string().into())
    };
    let fonts = theme::Fonts {
        interface: font("interface_font"),
        console: font("console_font"),
    };
    theme::set_fonts(fonts, cx);
    theme::apply(&name, px(font_size), cx);
    theme::set_terminal(terminal, cx);

    if adopted {
        // Eski sürüm yalnız Türkçeydi; kullanıcının dili kendiliğinden değişmesin.
        library.update(cx, |library, _| library.set_setting("language", "tr"));
    }
    let language = library.read(cx).setting("language").map(str::to_string);
    i18n::set(language.as_deref().unwrap_or_default(), cx);

    update::init(library.clone(), cx);

    let integration = Integration::install()
        .inspect_err(|err| eprintln!("{}", tr!("app.hooks_failed", error = format!("{err:#}"))))
        .ok();

    let flushing = library.clone();
    let lock = (database.to_path_buf(), reopened.clone());
    cx.on_app_quit(move |cx| {
        flushing.update(cx, |library, _| library.flush());
        instance::release(&lock.0, &lock.1);
        async {}
    })
    .detach();
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(800.)), cx)),
        window_min_size: Some(size(px(720.), px(420.))),
        app_id: Some("CmdNemo".into()),
        icon: window_icon(),
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title("CmdNemo");
        if let Some(warning) = warning {
            window.defer(cx, move |window, cx| {
                notice::push(
                    window,
                    Notification::warning(tr!("app.not_saving", reason = warning))
                        .title(tr!("app.database_failed"))
                        .toast(|toast| toast.autohide(false)),
                    cx,
                );
            });
        }
        window
            .spawn(cx, async move |cx| {
                while let Ok(error) = errors.recv().await {
                    let shown = cx.update(|window, cx| {
                        notice::push(
                            window,
                            Notification::error(error).title(tr!("app.save_failed")),
                            cx,
                        )
                    });
                    if shown.is_err() {
                        break;
                    }
                }
            })
            .detach();
        window
            .spawn(cx, async move |cx| {
                while reopened.recv().await.is_ok() {
                    if cx.update(|window, _| window.activate_window()).is_err() {
                        break;
                    }
                }
            })
            .detach();
        cx.new(|cx| Workspace::new(library, vault, integration, sessions, window, cx))
    })
    .detach_and_log_err(cx);
    Ok(())
}
