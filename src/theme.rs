//! Tema ve yazı tipi seçimi. Terminal, ayrı bir tema seçilmedikçe arayüzün
//! temasını kullanır.

use std::collections::HashSet;

use gpui_kit::{
    Anchor, App, Global, Hsla, Pixels, Rgba, SharedString,
    component::{ActiveTheme as _, Theme, ThemeRegistry},
    px,
};

use crate::{i18n::tr, terminal::Palette};

struct TerminalTheme {
    /// `None` ise arayüzle aynı.
    name: Option<SharedString>,
    palette: Palette,
}

impl Global for TerminalTheme {}

/// Kullanıcının seçtiği yazı tipleri; `None` varsayılandır.
#[derive(Clone, Default)]
pub struct Fonts {
    pub interface: Option<SharedString>,
    pub console: Option<SharedString>,
}

impl Global for Fonts {}

/// GPUI'nin sistem arayüz yazı tipine çözdüğü ad.
const SYSTEM_FONT: &str = ".SystemUIFont";

pub const DEFAULT: &str = "Tokyo Night";
pub const DEFAULT_FONT_SIZE: f32 = 14.;

const BUNDLED: &[&str] = &[
    include_str!("../themes/tokyonight.json"),
    include_str!("../themes/catppuccin.json"),
    include_str!("../themes/gruvbox.json"),
    include_str!("../themes/ayu.json"),
];

/// Simge içeren Nerd Font'lar önce denenir; kabuk istemleri bunları kullanır.
const MONO_FONTS: &[&str] = &[
    "JetBrainsMono Nerd Font Mono",
    "JetBrainsMono Nerd Font",
    "FiraCode Nerd Font Mono",
    "FiraCode Nerd Font",
    "Hack Nerd Font Mono",
    "Hack Nerd Font",
    "JetBrains Mono",
    "Fira Code",
    "Hack",
    "DejaVu Sans Mono",
];

pub fn init(cx: &mut App) {
    for json in BUNDLED {
        if let Err(err) = ThemeRegistry::global_mut(cx).load_themes_from_str(json) {
            eprintln!("{}", tr!("error.theme", error = format!("{err:#}")));
        }
    }
}

pub fn names(cx: &App) -> Vec<SharedString> {
    ThemeRegistry::global(cx)
        .sorted_themes()
        .into_iter()
        .map(|theme| theme.name.clone())
        .collect()
}

pub fn apply(name: &str, font_size: Pixels, cx: &mut App) {
    let registry = ThemeRegistry::global(cx);
    let config = registry
        .themes()
        .get(name)
        .unwrap_or_else(|| registry.default_dark_theme())
        .clone();
    Theme::update(cx, |theme| {
        theme.mode = config.mode;
        if config.mode.is_dark() {
            theme.dark_theme = config.clone();
        } else {
            theme.light_theme = config.clone();
        }
        theme.apply_config(&config);
        theme.mono_font_size = font_size;
        adjust(theme);
        // Sağ üstteki bildirim arama kutusunu örterdi.
        theme.notification.placement = Anchor::BottomRight;
    });
    // Tema dosyası yazı tipi belirtmiş olabilir: kullanıcının seçimi üstün gelir.
    set_fonts(fonts(cx), cx);
    let terminal = terminal_name(cx);
    set_terminal(terminal, cx);
}

pub fn fonts(cx: &App) -> Fonts {
    cx.try_global::<Fonts>().cloned().unwrap_or_default()
}

/// Yazı tiplerini uygular. Artık kurulu olmayan seçim varsayılana döner.
pub fn set_fonts(fonts: Fonts, cx: &mut App) {
    let installed = cx.text_system().all_font_names();
    let known = |name: &str| installed.iter().any(|font| font == name);
    let fonts = Fonts {
        interface: fonts.interface.filter(|name| known(name)),
        console: fonts.console.filter(|name| known(name)),
    };
    let interface = fonts.interface.clone().unwrap_or(SYSTEM_FONT.into());
    let console = fonts.console.clone().or_else(|| {
        let font = MONO_FONTS.iter().find(|font| known(font))?;
        Some((*font).into())
    });
    cx.set_global(fonts);
    Theme::update(cx, |theme| {
        theme.font_family = interface;
        if let Some(console) = console {
            theme.mono_font_family = console;
        }
    });
    cx.refresh_windows();
}

/// Arayüz için seçilebilecek kurulu yazı tipleri.
pub fn font_names(cx: &App) -> Vec<SharedString> {
    let mut names = cx.text_system().all_font_names();
    // Noktayla başlayanlar sistemin iç adlarıdır.
    names.retain(|name| !name.starts_with('.'));
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.into_iter().map(Into::into).collect()
}

/// `names` içindeki eş aralıklı yazı tipleri; konsol ızgarası başkasıyla bozulur.
pub fn monospaced(names: &[SharedString]) -> Vec<SharedString> {
    // Fontları tek tek yükleyip ölçmek yavaş: fontconfig varsa ona sorulur,
    // işaretlenmemiş olanlar (ve Windows) için ada bakılır.
    let listed = std::process::Command::new("fc-list")
        .args([":spacing=100", "family"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    let listed: HashSet<&str> = listed
        .lines()
        .flat_map(|line| line.split(','))
        .map(str::trim)
        .collect();
    names
        .iter()
        .filter(|name| listed.contains(name.as_ref()) || looks_monospaced(name))
        .cloned()
        .collect()
}

fn looks_monospaced(name: &str) -> bool {
    !name.contains("Propo")
        && name.split([' ', '-']).any(|word| {
            word.ends_with("Mono")
                || word.ends_with("Code")
                || matches!(
                    word,
                    "Consolas" | "Courier" | "Hack" | "Menlo" | "Monaco" | "Terminal"
                )
        })
}

/// Hazır temaların ikincil metni, kenarlıkları ve kapalı anahtarları zeminden zor
/// ayrılıyor; gereken karşıtlığa kadar ana metin rengine yaklaştırılır.
fn adjust(theme: &mut Theme) {
    let (back, fore) = (theme.background, theme.foreground);
    let dark = theme.mode.is_dark();
    theme.muted_foreground = lift(fore.opacity(0.72), back, fore, 4.5);
    theme.border = lift(theme.border, back, fore, 1.5);
    theme.input = lift(theme.input, back, fore, 2.);
    theme.switch = lift(theme.switch, back, fore, 3.);
    theme.switch_thumb = back;
    if dark {
        // Açılır pencereler altındaki formla aynı renkteydi.
        theme.popover = back.blend(fore.opacity(0.1));
    }
    theme.popover_foreground = lift(theme.popover_foreground, theme.popover, fore, 4.5);
    theme.secondary_foreground = lift(theme.secondary_foreground, theme.secondary, fore, 4.5);
    theme.accent_foreground = lift(theme.accent_foreground, theme.accent, fore, 4.5);
    // Açık sekme, öbürlerinden metniyle de ayrılsın.
    theme.tab_foreground = theme.muted_foreground;
    theme.overlay = gpui_kit::black().opacity(if dark { 0.55 } else { 0.3 });
}

/// `color`u `back` üzerinde en az `target` karşıtlığa ulaşana dek `fore`a yaklaştırır.
fn lift(color: Hsla, back: Hsla, fore: Hsla, target: f32) -> Hsla {
    let color = back.blend(color);
    (0..=20)
        .map(|step| color.blend(fore.opacity(step as f32 / 20.)))
        .find(|mixed| contrast(*mixed, back) >= target)
        .unwrap_or(fore)
}

/// WCAG karşıtlık oranı (1–21).
fn contrast(a: Hsla, b: Hsla) -> f32 {
    let luminance = |color: Hsla| {
        let color = Rgba::from(color);
        let linear = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Terminalin kendi teması; arayüzü izliyorsa `None`.
pub fn terminal_name(cx: &App) -> Option<SharedString> {
    cx.try_global::<TerminalTheme>()
        .and_then(|terminal| terminal.name.clone())
}

pub fn set_terminal(name: Option<SharedString>, cx: &mut App) {
    // Artık bulunmayan bir tema saklanmış olabilir.
    let name = name.filter(|name| ThemeRegistry::global(cx).themes().contains_key(name));
    let palette = match &name {
        Some(name) => palette_of(name, cx),
        None => Palette::new(cx.theme()),
    };
    cx.set_global(TerminalTheme { name, palette });
    cx.refresh_windows();
}

/// Terminalin etkin renkleri.
pub fn palette(cx: &App) -> &Palette {
    &cx.global::<TerminalTheme>().palette
}

/// Adı verilen temanın terminal renkleri.
pub fn palette_of(name: &str, cx: &App) -> Palette {
    let mut theme = cx.theme().clone();
    if let Some(config) = ThemeRegistry::global(cx).themes().get(name) {
        theme.mode = config.mode;
        theme.apply_config(config);
        adjust(&mut theme);
    }
    Palette::new(&theme)
}

pub fn set_font_size(size: f32, cx: &mut App) -> f32 {
    let size = size.clamp(8., 32.);
    Theme::update(cx, |theme| theme.mono_font_size = px(size));
    cx.refresh_windows();
    size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_is_readable() {
        for json in BUNDLED {
            let set: gpui_kit::component::ThemeSet = serde_json::from_str(json).unwrap();
            for config in set.themes {
                let name = config.name.clone();
                let mut theme = Theme::default();
                theme.mode = config.mode;
                theme.apply_config(&std::rc::Rc::new(config));
                adjust(&mut theme);
                let back = theme.background;
                for (what, color, ground, least) in [
                    ("ikincil metin", theme.muted_foreground, back, 4.5),
                    (
                        "açılır pencere",
                        theme.popover_foreground,
                        theme.popover,
                        4.5,
                    ),
                    (
                        "ikincil düğme",
                        theme.secondary_foreground,
                        theme.secondary,
                        4.5,
                    ),
                    ("seçili satır", theme.accent_foreground, theme.accent, 4.5),
                    ("kapalı anahtar", theme.switch, back, 3.),
                    ("kenarlık", theme.border, back, 1.5),
                ] {
                    let ground = back.blend(ground);
                    let ratio = contrast(ground.blend(color), ground);
                    assert!(ratio >= least - 0.05, "{name}: {what} {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn console_fonts_are_recognised_by_name() {
        for name in [
            "JetBrainsMono Nerd Font",
            "Fira Code",
            "Cascadia Mono",
            "Courier New",
        ] {
            assert!(looks_monospaced(name), "{name}");
        }
        for name in [
            "Noto Sans",
            "Monotype Corsiva",
            "Libre Barcode 39",
            "Hack Nerd Font Propo",
        ] {
            assert!(!looks_monospaced(name), "{name}");
        }
    }
}
