//! Komut metnindeki doldurulacak alanlar (`{{ad}}`).
//!
//! Go/docker şablonları (`{{.Names}}`, `{{json .}}`) alan sayılmaz; ad harf
//! ya da `_` ile başlar, harf, rakam, `_`, `-` ve boşluk içerebilir.

use std::ops::Range;

/// Metindeki alanların bayt aralıkları (süslü parantezler dahil).
pub fn fields(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = text[from..].find("{{") {
        let start = from + rel;
        let body = start + 2;
        // Kapanmamış parantez: sonrasında da kapanış yok, taramayı bitir.
        let Some(close) = text[body..].find("}}") else {
            break;
        };
        let end = body + close;
        if is_name(&text[body..end]) {
            out.push(start..end + 2);
            from = end + 2;
        } else {
            // Geçersiz içerikte bir sonraki `{` den yeniden dene (`{{{ad}}}` gibi).
            from = start + 1;
        }
    }
    out
}

/// Alan adları, ilk görülme sırasıyla ve yinelenmeden.
pub fn names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for range in fields(text) {
        let name = &text[range.start + 2..range.end - 2];
        if !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    }
    names
}

pub fn has_fields(text: &str) -> bool {
    !fields(text).is_empty()
}

fn is_name(name: &str) -> bool {
    let Some(first) = name.chars().next() else {
        return false;
    };
    let Some(last) = name.chars().last() else {
        return false;
    };
    (first.is_alphabetic() || first == '_')
        && last != ' '
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitisik_alanlar() {
        let text = "scp {{kaynak}}{{hedef}} {{kaynak}}";
        assert_eq!(fields(text), vec![4..14, 14..23, 24..34]);
        assert_eq!(names(text), vec!["kaynak", "hedef"]);
    }

    #[test]
    fn turkce_ad() {
        let text = "ssh {{kullanıcı}}@{{sunucu adı}} {{_ğüş-1}}";
        assert_eq!(names(text), vec!["kullanıcı", "sunucu adı", "_ğüş-1"]);
        assert!(has_fields(text));
    }

    #[test]
    fn docker_bicimi_alan_degil() {
        let text = "docker ps --format '{{.Names}} {{json .}} {{.Repository}}:{{.Tag}}'";
        assert!(fields(text).is_empty());
        assert!(!has_fields(text));
    }

    #[test]
    fn bosluklu_ve_bos_ad_alan_degil() {
        assert!(fields("{{ ad }}").is_empty());
        assert!(fields("{{ad }}").is_empty());
        assert!(fields("{{}}").is_empty());
        assert!(fields("{{1ad}}").is_empty());
        assert!(fields("{{a.b}}").is_empty());
    }

    #[test]
    fn kapanmamis_parantez() {
        assert!(fields("echo {{ad").is_empty());
        assert_eq!(names("{{a}} {{b"), vec!["a"]);
        assert_eq!(names("{{a {{b}}"), vec!["b"]);
    }

    #[test]
    fn uc_suslu_parantez() {
        assert_eq!(names("{{{ad}}}"), vec!["ad"]);
    }

    #[test]
    fn yinelenen_ad_bir_kez() {
        assert_eq!(names("{{x}} {{y}} {{x}}"), vec!["x", "y"]);
    }
}
