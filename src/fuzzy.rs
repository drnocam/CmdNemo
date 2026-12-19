//! Bulanık arama: nucleo eşleştiricisi, Türkçe harflere duyarsız.

use nucleo_matcher::{
    Config, Matcher, Utf32Str,
    pattern::{AtomKind, CaseMatching, Normalization, Pattern},
};

/// Bir kaydın aranabilir alanı ve sıralamadaki ağırlığı.
pub struct Field<'a> {
    pub text: &'a str,
    pub weight: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    /// Kaynak dizideki sıra.
    pub index: usize,
    pub score: u32,
    /// Alan başına eşleşen karakter sıraları.
    pub positions: Vec<Vec<u32>>,
}

/// Küçük harfe çevirir ve Türkçe harfleri sadeleştirir. Her karakter tek
/// karaktere gider, böylece eşleşme konumları özgün metinde de geçerlidir.
pub fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ı' | 'İ' | 'I' => 'i',
            'ş' | 'Ş' => 's',
            'ğ' | 'Ğ' => 'g',
            'ç' | 'Ç' => 'c',
            'ö' | 'Ö' => 'o',
            'ü' | 'Ü' => 'u',
            'â' | 'Â' => 'a',
            'î' | 'Î' => 'i',
            'û' | 'Û' => 'u',
            c => c.to_lowercase().next().unwrap_or(c),
        })
        .collect()
}

/// Sorgudaki her kelimenin alanlardan en az birinde geçtiği kayıtları puana
/// göre sıralar. Eşit puanda kaynak sırası korunur.
pub fn search<'a>(query: &str, items: impl Iterator<Item = Vec<Field<'a>>>) -> Vec<Match> {
    let mut matcher = Matcher::new(Config::DEFAULT);
    let words: Vec<Pattern> = query
        .split_whitespace()
        .map(|word| {
            Pattern::new(
                &fold(word),
                CaseMatching::Ignore,
                Normalization::Smart,
                AtomKind::Fuzzy,
            )
        })
        .collect();
    let mut buf = Vec::new();
    let mut matches: Vec<Match> = items
        .enumerate()
        .filter_map(|(index, fields)| {
            let folded: Vec<String> = fields.iter().map(|field| fold(field.text)).collect();
            let mut positions = vec![Vec::new(); fields.len()];
            let mut score = 0;
            for word in &words {
                let mut best = 0;
                for (ix, text) in folded.iter().enumerate() {
                    let haystack = Utf32Str::new(text, &mut buf);
                    if let Some(s) = word.indices(haystack, &mut matcher, &mut positions[ix]) {
                        best = best.max(s * fields[ix].weight);
                    }
                }
                if best == 0 {
                    return None;
                }
                score += best;
            }
            for list in &mut positions {
                list.sort_unstable();
                list.dedup();
            }
            Some(Match {
                index,
                score,
                positions,
            })
        })
        .collect();
    matches.sort_by_key(|m| std::cmp::Reverse(m.score));
    matches
}

/// Karakter sıralarını, ardışık olanları birleştirerek bayt aralıklarına çevirir.
pub fn byte_ranges(text: &str, positions: &[u32]) -> Vec<std::ops::Range<usize>> {
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    let mut wanted = positions.iter().copied().peekable();
    for (ix, (start, c)) in text.char_indices().enumerate() {
        if wanted.peek() != Some(&(ix as u32)) {
            continue;
        }
        wanted.next();
        let end = start + c.len_utf8();
        match ranges.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => ranges.push(start..end),
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(query: &str, items: &[&str]) -> Vec<usize> {
        search(
            query,
            items.iter().map(|text| vec![Field { text, weight: 1 }]),
        )
        .into_iter()
        .map(|m| m.index)
        .collect()
    }

    #[test]
    fn matches_scattered_letters_and_ranks_best_first() {
        let items = ["echo hi", "just over nothing", "journalctl -f"];
        assert_eq!(run("jrnl", &items), vec![2]);
        assert_eq!(run("jo", &items)[0], 2);
        assert!(run("zzz", &items).is_empty());
    }

    #[test]
    fn every_word_must_match_in_any_order() {
        assert_eq!(
            run("-f journal", &["journalctl -f", "journalctl -n"]),
            vec![0]
        );
    }

    #[test]
    fn turkish_letters_fold_both_ways() {
        assert_eq!(run("isik", &["IŞIK"]), vec![0]);
        assert_eq!(run("ışık", &["isik"]), vec![0]);
        assert_eq!(run("çıkış", &["Son komutun çıkış kodu"]), vec![0]);
    }

    #[test]
    fn ranges_respect_utf8() {
        let text = "çıkış kodu";
        let found = search("cikis", std::iter::once(vec![Field { text, weight: 1 }]));
        let ranges = byte_ranges(text, &found[0].positions[0]);
        assert_eq!(ranges, vec![0.."çıkış".len()]);
    }
}
