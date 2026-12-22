//! Çıktıda tıklanan dosya yolunu bulur. Yolun nerede başlayıp bittiği metinden
//! kesin anlaşılamadığı için adaylar denenir, diskte var olan en uzunu seçilir.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use alacritty_terminal::{
    grid::Dimensions as _,
    index::{Column, Line, Point as GridPoint},
    term::{Term, cell::Flags, point_to_viewport},
};

use super::paint::Span;

/// Sarılmış satırda her yöne en çok bu kadar satır okunur.
const MAX_ROWS: i32 = 16;
/// İmlecin iki yanında denenen sınır sayısı; disk sorgusu bunların çarpımını aşmaz.
const MAX_EDGES: usize = 12;

const IMAGES: [&str; 10] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico", "tif", "tiff",
];

pub fn is_image(path: &Path) -> bool {
    let ext = path.extension().and_then(|ext| ext.to_str());
    ext.is_some_and(|ext| IMAGES.iter().any(|image| ext.eq_ignore_ascii_case(image)))
        && path.is_file()
}

/// Hücredeki metin dosya yoluna benziyor mu? Diske bakılmaz; uzak makinedeki
/// yollar içindir.
pub fn names_file<T>(term: &Term<T>, at: GridPoint) -> bool {
    line_at(term, at).is_some_and(|Text { chars, at, .. }| {
        candidates(&chars, at)
            .into_iter()
            .any(|range| looks_like_path(&chars[range]))
    })
}

/// Boşluksuz, içinde `/` ya da harfli bir uzantı olan metin. Düz kelime ve
/// `1.5` gibi sayılar yol sayılmaz.
fn looks_like_path(chars: &[char]) -> bool {
    if chars.iter().any(|c| c.is_whitespace()) || !chars.iter().any(|c| c.is_alphanumeric()) {
        return false;
    }
    let text = text_of(chars);
    text.contains('/')
        || Path::new(&text)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ext.chars().all(char::is_alphanumeric) && ext.chars().any(char::is_alphabetic)
            })
}

/// Verilen hücredeki, diskte var olan dosya ya da klasör ve yazılı olduğu hücreler.
pub fn path_at<T>(
    term: &Term<T>,
    at: GridPoint,
    cwd: Option<&Path>,
) -> Option<(PathBuf, Vec<GridPoint>)> {
    let home = dirs::home_dir();
    let resolve = |text: &str| to_path(text, cwd, home.as_deref()).filter(|path| path.exists());
    if let Some(link) = term.grid()[at.line][at.column].hyperlink()
        && link.uri().starts_with("file:")
    {
        return Some((resolve(link.uri())?, link_cells(term, at)));
    }
    let Text { chars, cells, at } = line_at(term, at)?;
    candidates(&chars, at).into_iter().find_map(|range| {
        let path = resolve(&text_of(&chars[range.clone()]))?;
        Some((path, cells[range].to_vec()))
    })
}

/// Hücredeki OSC 8 bağlantısının aynı satırdaki hücreleri.
pub fn link_cells<T>(term: &Term<T>, at: GridPoint) -> Vec<GridPoint> {
    let row = &term.grid()[at.line];
    let link = row[at.column].hyperlink();
    let same = |column: &usize| link.is_some() && row[Column(*column)].hyperlink() == link;
    let first = (0..=at.column.0).rev().take_while(same).last();
    let first = first.unwrap_or(at.column.0);
    (first..term.columns())
        .take_while(same)
        .map(|column| GridPoint::new(at.line, Column(column)))
        .collect()
}

/// Hücreleri ekrandaki satır parçalarına çevirir; görünmeyen satırlar atlanır.
pub fn spans<T>(term: &Term<T>, cells: &[GridPoint]) -> Vec<Span> {
    let grid = term.grid();
    let mut out: Vec<Span> = Vec::new();
    for &cell in cells {
        let Some(view) = point_to_viewport(grid.display_offset(), cell) else {
            continue;
        };
        if view.line >= term.screen_lines() {
            continue;
        }
        let wide = grid[cell.line][cell.column]
            .flags
            .contains(Flags::WIDE_CHAR);
        let (row, start) = (view.line, view.column.0);
        let end = start + 1 + usize::from(wide);
        match out.last_mut() {
            Some(span) if span.row == row => span.end = end,
            _ => out.push(Span { row, start, end }),
        }
    }
    out
}

/// Mantıksal satır (sarılmış satırlar birleşik).
struct Text {
    chars: Vec<char>,
    /// Her karakterin ızgaradaki yeri.
    cells: Vec<GridPoint>,
    /// Sorulan hücrenin karakter sırası.
    at: usize,
}

fn text_of(chars: &[char]) -> String {
    chars.iter().collect()
}

fn line_at<T>(term: &Term<T>, at: GridPoint) -> Option<Text> {
    let grid = term.grid();
    let last = Column(term.columns() - 1);
    let wrapped = |line: Line| grid[line][last].flags.contains(Flags::WRAPLINE);
    let (mut first, mut end) = (at.line, at.line);
    while first > term.topmost_line() && at.line.0 - first.0 < MAX_ROWS && wrapped(first - 1) {
        first -= 1;
    }
    while end < term.bottommost_line() && end.0 - at.line.0 < MAX_ROWS && wrapped(end) {
        end += 1;
    }
    let (mut chars, mut cells, mut clicked) = (Vec::new(), Vec::new(), None);
    for line in first.0..=end.0 {
        for column in 0..term.columns() {
            let cell = &grid[Line(line)][Column(column)];
            let spacer = cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            if !spacer {
                chars.push(cell.c);
                cells.push(GridPoint::new(Line(line), Column(column)));
            }
            if line == at.line.0 && column == at.column.0 {
                // Geniş karakterin ara hücresi karakterin kendisi sayılır.
                clicked = chars.len().checked_sub(1);
            }
        }
    }
    Some(Text {
        chars,
        cells,
        at: clicked?,
    })
}

fn is_edge(c: char) -> bool {
    c.is_whitespace() || "\"'`<>()[]{}|,;:=│".contains(c)
}

/// `at` konumunu içeren olası yollar, uzundan kısaya.
fn candidates(chars: &[char], at: usize) -> Vec<Range<usize>> {
    if chars.get(at).is_none_or(|c| c.is_whitespace()) {
        return Vec::new();
    }
    // Art arda iki boşluk sütun ayracıdır; ad bunun ötesine geçmez.
    let gap = |ix: usize| {
        chars[ix].is_whitespace() && chars.get(ix + 1).is_none_or(|c| c.is_whitespace())
    };
    let from = (0..at).rev().find(|&ix| gap(ix)).map_or(0, |ix| ix + 1);
    let to = (at..chars.len()).find(|&ix| gap(ix)).unwrap_or(chars.len());

    let starts = (from..=at)
        .rev()
        .filter(|&ix| !chars[ix].is_whitespace() && (ix == from || is_edge(chars[ix - 1])))
        .take(MAX_EDGES);
    // Cümle sonu noktalaması ve `ls -F` işaretleri yola dahil olmayabilir.
    let ends_at = |ix: usize| {
        let rest = chars[ix..to]
            .iter()
            .find(|c| !matches!(c, '.' | '!' | '?' | '*' | '@'));
        !chars[ix - 1].is_whitespace() && rest.is_none_or(|&c| is_edge(c))
    };
    let ends: Vec<usize> = (at + 1..=to)
        .filter(|&ix| ends_at(ix))
        .take(MAX_EDGES)
        .collect();

    let mut ranges: Vec<Range<usize>> = starts
        .flat_map(|start| ends.iter().map(move |&end| start..end))
        .collect();
    ranges.sort_by_key(|range| std::cmp::Reverse(range.len()));
    ranges
}

/// Metni mutlak yola çevirir: `file://`, `~`, kabuk kaçışları ve göreli yollar.
fn to_path(text: &str, cwd: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(rest) = text.strip_prefix("file:") {
        // `file://makine/yol` ya da `file:/yol`
        let path = match rest.strip_prefix("//") {
            Some(rest) => &rest[rest.find('/')?..],
            None => rest,
        };
        let path = percent_decode(path)?;
        #[cfg(windows)]
        let path = path.trim_start_matches('/').to_string();
        return Some(PathBuf::from(path)).filter(|path| path.is_absolute());
    }
    #[cfg(unix)]
    let text = &unescape(text);
    if text == "~" {
        return home.map(Path::to_path_buf);
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return Some(home?.join(rest));
    }
    let path = Path::new(text);
    if path.is_absolute() {
        Some(path.to_path_buf())
    } else {
        Some(cwd?.join(path))
    }
}

/// `tatil\ foto.png` → `tatil foto.png`
#[cfg(unix)]
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' {
            chars.next().unwrap_or(c)
        } else {
            c
        });
    }
    out
}

fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = (bytes.next()? as char).to_digit(16)?;
            let low = (bytes.next()? as char).to_digit(16)?;
            out.push((high * 16 + low) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// `needle` içine tıklanınca, yalnız `files` varken bulunan yol.
    fn find(line: &str, needle: &str, files: &[&str]) -> Option<String> {
        let byte = line.find(needle).unwrap();
        let at = line[..byte].chars().count();
        let chars: Vec<char> = line.chars().collect();
        candidates(&chars, at)
            .into_iter()
            .filter_map(|range| {
                to_path(
                    &text_of(&chars[range]),
                    Some(Path::new("/w")),
                    Some(Path::new("/h")),
                )
            })
            .map(|path| path.to_string_lossy().into_owned())
            .find(|path| files.contains(&path.as_str()))
    }

    #[test]
    fn finds_paths_in_plain_output() {
        let file = |line, files| find(line, "foto", files);
        assert_eq!(
            file("bkz /a/foto.png.", &["/a/foto.png"]).unwrap(),
            "/a/foto.png"
        );
        assert_eq!(
            file("~/foto.png:12:3 hata", &["/h/foto.png"]).unwrap(),
            "/h/foto.png"
        );
        assert_eq!(
            file("--out=foto.png", &["/w/foto.png"]).unwrap(),
            "/w/foto.png"
        );
        assert_eq!(
            file("('foto.png')", &["/w/foto.png"]).unwrap(),
            "/w/foto.png"
        );
        assert_eq!(
            file("foto.png*  b.png", &["/w/foto.png"]).unwrap(),
            "/w/foto.png"
        );
        assert_eq!(file("foto.png", &["/w/foto"]), None);
        assert_eq!(file("a  foto.png", &[]), None);
    }

    #[test]
    fn finds_names_with_spaces() {
        let files = ["/w/tatil foto (1).png", "/w/tatil"];
        let name = Some(files[0].to_string());
        assert_eq!(find("-rw 12 tatil foto (1).png", "foto", &files), name);
        assert_eq!(find("-rw 12 tatil foto (1).png", "tatil", &files), name);
        assert_eq!(find(r"tatil\ foto\ \(1\).png", "foto", &files), name);
        // Sütunlar arasındaki boşluk adın parçası değildir.
        assert_eq!(find("a.png  b.png", "b", &["/w/a.png  b.png"]), None);
    }

    #[test]
    fn tells_paths_from_words() {
        let path = |text: &str| looks_like_path(&text.chars().collect::<Vec<_>>());
        for text in ["foto.png", "/etc/hosts", "src/", "a.tar.gz"] {
            assert!(path(text), "{text}");
        }
        for text in ["src", "1.5", "bitti.", "/", "...", "a b.png"] {
            assert!(!path(text), "{text}");
        }
    }

    #[test]
    fn reads_file_links() {
        let path = |text| to_path(text, None, None);
        assert_eq!(
            path("file://pc/a/%C5%9F%20b.png"),
            Some("/a/ş b.png".into())
        );
        assert_eq!(path("file:///a/b.png"), Some("/a/b.png".into()));
        assert_eq!(path("file:///a/%zz"), None);
        assert_eq!(path("a.png"), None);
    }

    #[test]
    fn joins_wrapped_rows() {
        use alacritty_terminal::{
            event::VoidListener,
            term::{Config, test::TermSize},
            vte::ansi::Processor,
        };
        let mut term = Term::new(Config::default(), &TermSize::new(10, 4), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, "ilk\r\n/a/uzunadlı/foto.png\r\nson".as_bytes());
        let Text { chars, cells, at } = line_at(&term, GridPoint::new(Line(2), Column(1))).unwrap();
        let text = text_of(&chars);
        assert_eq!(text.trim_end(), "/a/uzunadlı/foto.png");
        assert_eq!(at, 11);
        let span = |row, start, end| Span { row, start, end };
        assert_eq!(spans(&term, &cells[3..12]), [span(1, 3, 10), span(2, 0, 2)]);
    }
}
