//! Arayüz dili. Metinler `locales/<kod>.yml` dosyalarındadır; yeni dil için dosyayı
//! ekleyip `LANGUAGES` listesine yazmak yeter. Kullanıcının kayıtları çevrilmez.

use gpui_kit::{App, Global};

/// Dil kodu ve dilin kendi adı.
pub const LANGUAGES: &[(&str, &str)] = &[("en", "English"), ("tr", "Türkçe")];

/// Seçili dilde metin: `tr!("form.save")`, `tr!("time.days", n = 3)`.
macro_rules! tr {
    ($($args:tt)*) => {
        ::gpui_kit::SharedString::from(::rust_i18n::t!($($args)*).into_owned())
    };
}
pub(crate) use tr;

/// Seçili dilin kodu. Çizim dışında tutulan metinler değişimini izler.
#[derive(Clone, Copy, PartialEq)]
pub struct Language(pub &'static str);

impl Global for Language {}

/// Pencere açılmadan önce gereken iletiler için sistem dilini uygular.
pub fn init() {
    rust_i18n::set_locale(system());
}

pub fn set(code: &str, cx: &mut App) {
    let code = known(code).unwrap_or_else(system);
    rust_i18n::set_locale(code);
    cx.set_global(Language(code));
    cx.refresh_windows();
}

pub fn current(cx: &App) -> &'static str {
    cx.try_global::<Language>()
        .map_or_else(system, |language| language.0)
}

fn known(code: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .map(|(known, _)| *known)
        .find(|known| *known == code)
}

fn system() -> &'static str {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    from_locale(&locale)
}

/// `tr_TR.UTF-8` → `tr`. Çevirisi olmayan diller İngilizce görünür.
fn from_locale(locale: &str) -> &'static str {
    let code = locale
        .split(['_', '.', '-', '@'])
        .next()
        .unwrap_or_default();
    known(code).unwrap_or("en")
}

#[cfg(test)]
mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::Path,
    };

    use super::*;

    #[test]
    fn language_follows_the_system_locale() {
        assert_eq!(from_locale("tr_TR.UTF-8"), "tr");
        assert_eq!(from_locale("en_US.UTF-8"), "en");
        for unknown in ["", "C", "C.UTF-8", "de_DE.UTF-8"] {
            assert_eq!(from_locale(unknown), "en");
        }
    }

    /// `bölüm.ad` → metindeki `%{değişken}` adları.
    fn catalog(code: &str) -> BTreeMap<String, BTreeSet<String>> {
        let text = fs::read_to_string(format!("locales/{code}.yml")).unwrap();
        let mut section = "";
        let mut out = BTreeMap::new();
        for line in text.lines().filter(|line| !line.starts_with('_')) {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            match name.strip_prefix("  ") {
                None => section = name,
                Some(name) => {
                    let variables = value
                        .split("%{")
                        .skip(1)
                        .filter_map(|rest| Some(rest.split_once('}')?.0.to_string()))
                        .collect();
                    out.insert(format!("{section}.{name}"), variables);
                }
            }
        }
        out
    }

    fn used_keys(dir: &Path, out: &mut BTreeSet<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                used_keys(&path, out);
            } else if !path.ends_with("i18n.rs") {
                let source = fs::read_to_string(&path).unwrap();
                // `include_str!(` de aynı harflerle biter.
                let source = source.replace("include_str!(", "");
                for call in source.split("tr!(").skip(1) {
                    let key = call.trim_start().strip_prefix('"');
                    let key = key.and_then(|rest| rest.split_once('"'));
                    out.insert(key.expect("anahtar düz metin olmalı").0.to_string());
                }
            }
        }
    }

    #[test]
    fn every_language_has_exactly_the_used_texts() {
        let mut used = BTreeSet::new();
        used_keys(Path::new("src"), &mut used);
        let english = catalog("en");
        assert_eq!(english.keys().cloned().collect::<BTreeSet<_>>(), used);
        for (code, _) in LANGUAGES {
            assert_eq!(catalog(code), english, "{code}");
        }
    }
}
