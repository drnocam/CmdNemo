//! Terminal çıktısında arama. Bulunan eşleşme terminalin seçimidir: çıktı
//! kaydıkça yerini alacritty korur, kullanıcı da onu doğrudan kopyalayabilir.

use std::{ops::Range, sync::Arc};

use alacritty_terminal::{
    event::EventListener,
    grid::{Dimensions as _, Scroll},
    index::{Column, Direction, Line, Point},
    selection::{Selection, SelectionRange, SelectionType},
    sync::FairMutex,
    term::{
        Term, point_to_viewport,
        search::{Match, RegexIter, RegexSearch},
    },
};

use gpui_kit::SharedString;

use super::{paint::Span, session::Listener};
use crate::fuzzy;

/// Arama kutusu görünümün sağ üstünü örter; eşleşme bu kadar satır aşağıda dursun.
const MARGIN: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Bulunulan eşleşme ya da ondan önceki en yakını; sorgu değişince.
    Nearest,
    Older,
    Newer,
}

/// Eşleşme sayısı ve seçili olanın baştan sırası.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub total: usize,
    pub current: Option<usize>,
}

/// Sorguyu düz metin olarak arayan desen. Komut aramasındaki gibi büyük/küçük
/// harf ve Türkçe harfler ayırt edilmez.
pub fn compile(query: &str) -> Option<RegexSearch> {
    if query.is_empty() {
        return None;
    }
    let mut pattern = String::from("(?i)");
    for (c, folded) in query.chars().zip(fuzzy::fold(query).chars()) {
        match folded {
            'i' => pattern.push_str("[iıİIîÎ]"),
            's' => pattern.push_str("[sşSŞ]"),
            'g' => pattern.push_str("[gğGĞ]"),
            'c' => pattern.push_str("[cçCÇ]"),
            'o' => pattern.push_str("[oöOÖ]"),
            'u' => pattern.push_str("[uüûUÜÛ]"),
            'a' => pattern.push_str("[aâAÂ]"),
            _ => {
                if r"\.+*?()|[]{}^$#&-~".contains(c) {
                    pattern.push('\\');
                }
                pattern.push(c);
            }
        }
    }
    RegexSearch::new(&pattern).ok()
}

fn matches<T>(term: &Term<T>, regex: &mut RegexSearch, from: Point, to: Point) -> Vec<Match> {
    RegexIter::new(from, to, Direction::Right, term, regex).collect()
}

fn all<T>(term: &Term<T>, regex: &mut RegexSearch) -> Vec<Match> {
    let from = Point::new(term.topmost_line(), Column(0));
    let to = Point::new(term.bottommost_line(), term.last_column());
    matches(term, regex, from, to)
}

fn selected<T>(term: &Term<T>) -> Option<SelectionRange> {
    term.selection.as_ref()?.to_range(term)
}

fn is_selected(found: &Match, selection: Option<SelectionRange>) -> bool {
    selection.is_some_and(|s| s.start == *found.start() && s.end == *found.end())
}

/// Seçime dokunmadan sayar; yeni çıktı geldikçe.
pub fn count<T>(term: &Term<T>, regex: &mut RegexSearch) -> Found {
    let found = all(term, regex);
    let selection = selected(term);
    Found {
        total: found.len(),
        current: found.iter().position(|m| is_selected(m, selection)),
    }
}

/// Eşleşmeyi seçer ve görünür kılar. Uçlarda baştan dolanır; seçim yoksa
/// ekranın altından yukarı doğru aranır.
pub fn go<T: EventListener>(term: &mut Term<T>, regex: &mut RegexSearch, step: Step) -> Found {
    let found = all(term, regex);
    if found.is_empty() {
        term.selection = None;
        return Found::default();
    }
    let bottom = term.bottommost_line() - term.grid().display_offset() as i32;
    let from = selected(term).map_or(Point::new(bottom, term.last_column()), |s| s.start);
    let last = found.len() - 1;
    let ix = match step {
        Step::Nearest => found
            .iter()
            .rposition(|m| *m.start() <= from)
            .unwrap_or(last),
        Step::Older => found
            .iter()
            .rposition(|m| *m.start() < from)
            .unwrap_or(last),
        Step::Newer => found.iter().position(|m| *m.start() > from).unwrap_or(0),
    };
    let (start, end) = (*found[ix].start(), *found[ix].end());
    let mut selection = Selection::new(SelectionType::Simple, start, Direction::Left);
    selection.update(end, Direction::Right);
    term.selection = Some(selection);
    term.scroll_to_point(end);
    term.scroll_to_point(start);
    let row = start.line.0 + term.grid().display_offset() as i32;
    if row < MARGIN {
        term.scroll_display(Scroll::Delta(MARGIN - row));
    }
    Found {
        total: found.len(),
        current: Some(ix),
    }
}

/// Bütün terminallerde aramada bulunan satır.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundLine {
    /// Geçmişin başından sayılan satır; yeni çıktı onu değiştirmez.
    line: usize,
    column: usize,
    pub text: SharedString,
    /// Metindeki eşleşmelerin bayt aralıkları.
    pub marks: Vec<Range<usize>>,
}

/// Bir terminalin çıktısı; arka planda aranabilir.
#[derive(Clone)]
pub struct Output(pub(super) Arc<FairMutex<Term<Listener>>>);

impl Output {
    /// Seçili metin; seçim yoksa imlece kadarki son `lines` satır. En fazla son `chars` karakter.
    pub fn recent(&self, lines: usize, chars: usize) -> String {
        let term = self.0.lock();
        let text = term
            .selection_to_string()
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| {
                let end = term.grid().cursor.point.line;
                let start = (end - lines.saturating_sub(1)).max(term.topmost_line());
                term.bounds_to_string(
                    Point::new(start, Column(0)),
                    Point::new(end, term.last_column()),
                )
            });
        let text = text.trim_end();
        let skip = text.chars().count().saturating_sub(chars);
        text.chars().skip(skip).collect()
    }

    /// Eşleşme sayısı ve eşleşen satırların en yeni `limit` tanesi.
    pub fn find(&self, query: &str, limit: usize) -> (usize, Vec<FoundLine>) {
        match compile(query) {
            Some(mut regex) => lines(&self.0.lock(), &mut regex, query, limit),
            None => (0, Vec::new()),
        }
    }
}

fn lines<T>(
    term: &Term<T>,
    regex: &mut RegexSearch,
    query: &str,
    limit: usize,
) -> (usize, Vec<FoundLine>) {
    let found = all(term, regex);
    let mut out = Vec::new();
    let mut last = None;
    for start in found.iter().rev().map(|m| *m.start()) {
        let head = term.line_search_left(start);
        if last.replace(head) == Some(head) {
            continue;
        }
        if out.len() == limit {
            break;
        }
        let text = term.bounds_to_string(head, term.line_search_right(start));
        let (text, marks) = excerpt(&text, query);
        out.push(FoundLine {
            line: (start.line.0 + term.grid().history_size() as i32).max(0) as usize,
            column: start.column.0,
            text: text.into(),
            marks,
        });
    }
    (found.len(), out)
}

/// Satırın gösterilecek hâli: ilk eşleşme uzaktaysa baştan kırpılır.
fn excerpt(text: &str, query: &str) -> (String, Vec<Range<usize>>) {
    const LEAD: usize = 60;
    const LENGTH: usize = 300;
    let clean: String = text
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let first = positions(&clean, query)
        .first()
        .map_or(0, |ix| *ix as usize);
    let shown: String = if first > LEAD {
        let rest = clean.chars().skip(first - LEAD / 3).take(LENGTH);
        std::iter::once('…').chain(rest).collect()
    } else {
        clean.chars().take(LENGTH).collect()
    };
    let marks = fuzzy::byte_ranges(&shown, &positions(&shown, query));
    (shown, marks)
}

/// Sorgunun geçtiği yerlerdeki karakterlerin sıraları.
fn positions(text: &str, query: &str) -> Vec<u32> {
    let text: Vec<char> = fuzzy::fold(text).chars().collect();
    let query: Vec<char> = fuzzy::fold(query).chars().collect();
    let mut out = Vec::new();
    let mut ix = 0;
    while !query.is_empty() && ix + query.len() <= text.len() {
        if text[ix..].starts_with(&query) {
            out.extend((ix..ix + query.len()).map(|ix| ix as u32));
            ix += query.len();
        } else {
            ix += 1;
        }
    }
    out
}

/// Bulunan satırdaki eşleşmenin başını seçer; ardından `Step::Nearest` onu bulur.
pub fn mark<T>(term: &mut Term<T>, found: &FoundLine) {
    let line = Line(found.line as i32 - term.grid().history_size() as i32)
        .clamp(term.topmost_line(), term.bottommost_line());
    let at = Point::new(line, Column(found.column).min(term.last_column()));
    let mut selection = Selection::new(SelectionType::Simple, at, Direction::Left);
    selection.update(at, Direction::Right);
    term.selection = Some(selection);
}

/// Ekrandaki eşleşmeler; `true` olan seçilidir.
pub fn visible<T>(term: &Term<T>, regex: &mut RegexSearch) -> Vec<(Span, bool)> {
    let offset = term.grid().display_offset();
    let rows = term.screen_lines();
    let top = Line(-(offset as i32));
    // Sarılmış satırın ekran dışında kalan parçası da eşleşmeye girer.
    let from = term.line_search_left(Point::new(top, Column(0)));
    let to = term.line_search_right(Point::new(top + rows - 1, term.last_column()));
    let selection = selected(term);
    let mut out = Vec::new();
    for found in matches(term, regex, from, to) {
        let (start, end) = (*found.start(), *found.end());
        for line in start.line.0..=end.line.0 {
            let Some(view) = point_to_viewport(offset, Point::new(Line(line), Column(0))) else {
                continue;
            };
            if view.line >= rows {
                break;
            }
            let first = if line == start.line.0 {
                start.column.0
            } else {
                0
            };
            let last = if line == end.line.0 {
                end.column.0
            } else {
                term.last_column().0
            };
            out.push((
                Span {
                    row: view.line,
                    start: first,
                    end: last + 1,
                },
                is_selected(&found, selection),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::{event::VoidListener, term::Config, vte::ansi::Processor};

    use super::super::session::GridSize;
    use super::*;

    fn term(text: &str) -> Term<VoidListener> {
        let size = GridSize {
            columns: 10,
            lines: 4,
            ..Default::default()
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, text.as_bytes());
        term
    }

    fn found(total: usize, current: usize) -> Found {
        Found {
            total,
            current: Some(current),
        }
    }

    #[test]
    fn walks_from_the_bottom_and_wraps_around() {
        let mut term = term("hata 1\r\nx\r\nhata 2\r\nx\r\nx\r\nx\r\nhata 3\r\nx");
        let mut regex = compile("HATA").unwrap();
        assert_eq!(go(&mut term, &mut regex, Step::Nearest), found(3, 2));
        assert_eq!(go(&mut term, &mut regex, Step::Nearest), found(3, 2));
        assert_eq!(term.grid().display_offset(), 0);
        assert_eq!(go(&mut term, &mut regex, Step::Older), found(3, 1));
        assert_eq!(term.selection_to_string().as_deref(), Some("hata"));
        // Eşleşme görünür ve arama kutusunun altında kalmaz.
        assert_eq!(term.grid().display_offset(), 4);
        assert_eq!(go(&mut term, &mut regex, Step::Older), found(3, 0));
        assert_eq!(go(&mut term, &mut regex, Step::Older), found(3, 2));
        assert_eq!(go(&mut term, &mut regex, Step::Newer), found(3, 0));
    }

    #[test]
    fn selection_follows_new_output() {
        let mut term = term("bir\r\niki\r\nbir\r\n");
        let mut regex = compile("bir").unwrap();
        go(&mut term, &mut regex, Step::Nearest);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"x\r\nbir\r\nx\r\nx");
        assert_eq!(count(&term, &mut regex), found(3, 1));
    }

    #[test]
    fn query_is_plain_text_and_ignores_turkish_case() {
        let mut term = term("a.b axb\r\nIŞIK ışık");
        assert_eq!(count(&term, &mut compile("a.b").unwrap()).total, 1);
        assert_eq!(count(&term, &mut compile("ışık").unwrap()).total, 2);
        assert_eq!(count(&term, &mut compile("isik").unwrap()).total, 2);
        assert!(compile("").is_none());
        for c in (' '..='~').map(String::from) {
            assert!(compile(&c).is_some(), "{c}");
        }
        let missing = go(&mut term, &mut compile("yok").unwrap(), Step::Older);
        assert_eq!(missing, Found::default());
        assert!(term.selection.is_none());
    }

    #[test]
    fn lists_lines_newest_first_and_returns_to_them() {
        let mut term = term("hata hata\r\nx\r\nx\r\nx\r\nx\r\n  Hata 2\r\nx");
        let mut regex = compile("hata").unwrap();
        let (total, found) = lines(&term, &mut regex, "hata", 10);
        assert_eq!(total, 3);
        let texts: Vec<_> = found.iter().map(|l| l.text.as_ref()).collect();
        assert_eq!(texts, ["Hata 2", "hata hata"]);
        assert_eq!(found[1].marks, [0..4, 5..9]);
        assert_eq!(lines(&term, &mut regex, "hata", 1).1.len(), 1);

        // Arada gelen çıktı satırın yerini değiştirmez.
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"\r\nhata 3\r\nx");
        mark(&mut term, &found[0]);
        let now = go(&mut term, &mut regex, Step::Nearest);
        assert_eq!((now.total, now.current), (4, Some(2)));
    }

    #[test]
    fn excerpt_keeps_a_distant_match_in_view() {
        let (text, marks) = excerpt(&format!("{}Şık", "a".repeat(100)), "sik");
        assert_eq!(text, format!("…{}Şık", "a".repeat(20)));
        assert_eq!(&text[marks[0].clone()], "Şık");
    }

    #[test]
    fn wrapped_match_is_split_per_row() {
        let mut term = term("12345678uzun kelime");
        let mut regex = compile("uzun").unwrap();
        go(&mut term, &mut regex, Step::Nearest);
        let span = |row, start, end| (Span { row, start, end }, true);
        assert_eq!(visible(&term, &mut regex), [span(0, 8, 10), span(1, 0, 2)]);
    }
}
