//! Izgaranın çizimi: zemin dikdörtgenleri, sütuna sabitlenmiş metin parçaları,
//! çizgi/blok karakterleri ve imleç.

use std::ops::Range;

use alacritty_terminal::{
    grid::Dimensions as _,
    index::{Column, Point as GridPoint},
    term::{Term, TermMode, cell::Flags, point_to_viewport},
    vte::ansi::{Color, CursorShape, NamedColor},
};
use gpui_kit::{
    App, BorderStyle, Bounds, Font, FontStyle, FontWeight, Hsla, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Size, StrikethroughStyle, TextAlign, TextRun, UnderlineStyle, Window,
    fill, outline, point, px, size,
};

use super::{palette::Palette, path::link_cells, session::Listener};
use crate::template;

/// Bir karenin çizilmeye hazır hali.
#[derive(Default)]
pub struct Frame {
    quads: Vec<PaintQuad>,
    text: Vec<(Point<Pixels>, ShapedLine)>,
    cursor: Option<PaintQuad>,
    covered: Option<(Point<Pixels>, ShapedLine)>,
    pub cursor_bounds: Option<Bounds<Pixels>>,
}

pub struct Metrics<'a> {
    pub origin: Point<Pixels>,
    pub cell: Size<Pixels>,
    pub font: &'a Font,
    pub font_size: Pixels,
    pub focused: bool,
    /// Doldurulacak alanların görünür konumları (boşsa vurgu yok).
    pub spans: &'a [Span],
    /// Aramada bulunanlar; `true` olan seçilidir.
    pub found: &'a [(Span, bool)],
    /// Ctrl basılıyken imlecin altındaki, tıklanınca açılacak metin.
    pub links: &'a [Span],
}

/// Aynı biçimde çizilen ardışık ASCII hücreler tek parça halinde
/// şekillendirilir; diğer karakterler yedek fonta düşebileceği için her biri
/// kendi sütununa sabitlenir.
struct Segment {
    start: Point<Pixels>,
    text: String,
    runs: Vec<TextRun>,
}

pub fn layout(
    term: &Term<Listener>,
    palette: &Palette,
    metrics: &Metrics,
    window: &mut Window,
) -> Frame {
    let Metrics {
        origin,
        cell,
        font,
        font_size,
        focused,
        spans,
        found,
        links,
    } = *metrics;
    let content = term.renderable_content();
    let offset = content.display_offset;
    let at = |line: usize, column: usize| {
        point(
            origin.x + cell.width * column as f32,
            origin.y + cell.height * line as f32,
        )
    };
    let shape = |window: &mut Window, text: String, runs: &[TextRun]| {
        window
            .text_system()
            .shape_line(SharedString::from(text), font_size, runs, None)
    };

    let cursor_at = point_to_viewport(offset, content.cursor.point)
        .filter(|p| p.line < term.screen_lines() && content.cursor.shape != CursorShape::Hidden);

    let mut frame = Frame::default();
    let mut segment: Option<Segment> = None;
    // (satır, başlangıç, bitiş, renk)
    let mut background: Option<(usize, usize, usize, Hsla)> = None;
    let mut last_line = usize::MAX;
    let mut glyphs = Vec::new();

    let flush_background = |run: Option<(usize, usize, usize, Hsla)>,
                            quads: &mut Vec<PaintQuad>| {
        if let Some((line, start, end, color)) = run {
            quads.push(fill(
                Bounds::new(
                    at(line, start),
                    size(cell.width * (end - start) as f32, cell.height),
                ),
                color,
            ));
        }
    };

    for indexed in content.display_iter {
        let Some(view) = point_to_viewport(offset, indexed.point) else {
            continue;
        };
        let (line, column) = (view.line, view.column.0);
        if line >= term.screen_lines() {
            break;
        }
        if line != last_line {
            last_line = line;
            if let Some(done) = segment.take() {
                let shaped = shape(window, done.text, &done.runs);
                frame.text.push((done.start, shaped));
            }
        }
        let flags = indexed.flags;

        let inverse = flags.contains(Flags::INVERSE);
        let mut fg = palette.resolve(indexed.fg, content.colors);
        let mut bg = palette.resolve(indexed.bg, content.colors);
        let mut has_bg = indexed.bg != Color::Named(NamedColor::Background);
        if inverse {
            std::mem::swap(&mut fg, &mut bg);
            has_bg = true;
        }
        if flags.contains(Flags::DIM) {
            fg = fg.opacity(0.65);
        }
        let selected = content
            .selection
            .is_some_and(|range| range.contains(indexed.point));
        let painted = if selected {
            Some(if has_bg {
                bg.blend(palette.selection)
            } else {
                palette.selection
            })
        } else {
            has_bg.then_some(bg)
        };
        background = match (background, painted) {
            (Some((l, start, end, color)), Some(next))
                if l == line && end == column && color == next =>
            {
                Some((l, start, column + 1, color))
            }
            (run, next) => {
                flush_background(run, &mut frame.quads);
                next.map(|color| (line, column, column + 1, color))
            }
        };

        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let mut c = indexed.c;
        if flags.contains(Flags::HIDDEN) || c.is_control() {
            c = ' ';
        }
        let cell_bounds = Bounds::new(at(line, column), cell);
        if box_glyph(c, cell_bounds, fg, window.scale_factor(), &mut glyphs) {
            c = ' ';
        }

        let mut font = font.clone();
        if flags.contains(Flags::BOLD) {
            font.weight = FontWeight::BOLD;
        }
        if flags.contains(Flags::ITALIC) {
            font.style = FontStyle::Italic;
        }
        let underline = flags
            .intersects(Flags::ALL_UNDERLINES)
            .then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(
                    indexed
                        .underline_color()
                        .map_or(fg, |c| palette.resolve(c, content.colors)),
                ),
                wavy: flags.contains(Flags::UNDERCURL),
            });
        let strikethrough = flags
            .contains(Flags::STRIKEOUT)
            .then_some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(fg),
            });
        let mut text = String::from(c);
        text.extend(indexed.zerowidth().into_iter().flatten());
        let run = TextRun {
            len: text.len(),
            font,
            color: fg,
            background_color: None,
            underline,
            strikethrough,
        };

        let under_block = focused
            && content.cursor.shape == CursorShape::Block
            && cursor_at.is_some_and(|p| p.line == line && p.column.0 == column);
        if under_block && c != ' ' {
            let inverted = TextRun {
                color: palette.background,
                ..run.clone()
            };
            let shaped = shape(window, text.clone(), &[inverted]);
            frame.covered = Some((at(line, column), shaped));
        }

        if !text.is_ascii() {
            for done in segment.take().into_iter().chain([Segment {
                start: at(line, column),
                text,
                runs: vec![run],
            }]) {
                let shaped = shape(window, done.text, &done.runs);
                frame.text.push((done.start, shaped));
            }
            continue;
        }
        let current = segment.get_or_insert_with(|| Segment {
            start: at(line, column),
            text: String::new(),
            runs: Vec::new(),
        });
        current.text.push_str(&text);
        match current.runs.last_mut() {
            Some(last)
                if last.color == run.color
                    && last.font == run.font
                    && last.underline == run.underline
                    && last.strikethrough == run.strikethrough =>
            {
                last.len += run.len;
            }
            _ => current.runs.push(run),
        }
    }
    flush_background(background, &mut frame.quads);
    if let Some(done) = segment {
        let shaped = shape(window, done.text, &done.runs);
        frame.text.push((done.start, shaped));
    }
    // Alan vurgusu metnin altında kalsın diye yazıdan önce çizilir.
    let highlight = palette.resolve(Color::Named(NamedColor::Yellow), content.colors);
    for (span, current) in found {
        let width = cell.width * (span.end - span.start) as f32;
        let bounds = Bounds::new(at(span.row, span.start), size(width, cell.height));
        let opacity = if *current { 0.55 } else { 0.25 };
        frame.quads.push(fill(bounds, highlight.opacity(opacity)));
    }
    let foreground = palette.resolve(Color::Named(NamedColor::Foreground), content.colors);
    for span in links {
        let mut from = at(span.row, span.start);
        from.y += cell.height - px(2.);
        let width = cell.width * (span.end - span.start) as f32;
        let line = Bounds::new(from, size(width, px(1.)));
        frame.quads.push(fill(line, foreground));
    }
    for span in spans {
        let at_row = at(span.row, span.start);
        let width = cell.width * (span.end - span.start) as f32;
        frame.quads.push(fill(
            Bounds::new(at_row, size(width, cell.height)),
            highlight.opacity(0.30),
        ));
        frame.quads.push(fill(
            Bounds::new(
                point(at_row.x, at_row.y + cell.height - px(2.)),
                size(width, px(2.)),
            ),
            highlight,
        ));
    }
    frame.quads.append(&mut glyphs);

    if let Some(p) = cursor_at {
        let wide = term.grid()[content.cursor.point]
            .flags
            .contains(Flags::WIDE_CHAR);
        let width = cell.width * if wide { 2. } else { 1. };
        let bounds = Bounds::new(at(p.line, p.column.0), size(width, cell.height));
        frame.cursor_bounds = Some(bounds);
        frame.cursor = Some(match content.cursor.shape {
            _ if !focused => outline(bounds, palette.cursor, BorderStyle::Solid),
            CursorShape::Beam => fill(
                Bounds::new(bounds.origin, size(px(2.), cell.height)),
                palette.cursor,
            ),
            CursorShape::Underline => fill(
                Bounds::new(
                    point(bounds.left(), bounds.bottom() - px(2.)),
                    size(width, px(2.)),
                ),
                palette.cursor,
            ),
            CursorShape::HollowBlock => outline(bounds, palette.cursor, BorderStyle::Solid),
            _ => fill(bounds, palette.cursor),
        });
    }
    frame
}

impl Frame {
    pub fn paint(self, line_height: Pixels, window: &mut Window, cx: &mut App) {
        for quad in self.quads {
            window.paint_quad(quad);
        }
        let mut paint_text = |origin: Point<Pixels>, line: ShapedLine, window: &mut Window| {
            let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
        };
        for (origin, line) in self.text {
            paint_text(origin, line, window);
        }
        if let Some(cursor) = self.cursor {
            window.paint_quad(cursor);
        }
        if let Some((origin, line)) = self.covered {
            paint_text(origin, line, window);
        }
    }
}

/// Çizgi ve blok karakterlerini hücreyi tam dolduracak şekilde çizer; fonttan
/// çizilseydi satır aralığı yüzünden çerçeveler kopuk görünürdü.
/// Karakter burada çizildiyse `true` döner.
fn box_glyph(
    c: char,
    cell: Bounds<Pixels>,
    color: Hsla,
    scale: f32,
    out: &mut Vec<PaintQuad>,
) -> bool {
    if !('\u{2500}'..='\u{259f}').contains(&c) {
        return false;
    }
    let (w, h) = (cell.size.width, cell.size.height);
    let mut rect = |x: f32, y: f32, width: f32, height: f32, color: Hsla| {
        out.push(fill(
            Bounds::new(
                point(cell.left() + w * x, cell.top() + h * y),
                size(w * width, h * height),
            ),
            color,
        ));
    };
    // Alt ve sol sekizde bir bloklar.
    match c {
        '▀' => rect(0., 0., 1., 0.5, color),
        '▁'..='█' => {
            let part = (c as u32 - 0x2580) as f32 / 8.;
            rect(0., 1. - part, 1., part, color);
        }
        '▉'..='▏' => rect(0., 0., (0x2590 - c as u32) as f32 / 8., 1., color),
        '▐' => rect(0.5, 0., 0.5, 1., color),
        '░' | '▒' | '▓' => {
            let alpha = (c as u32 - 0x2590) as f32 * 0.25;
            rect(0., 0., 1., 1., color.opacity(alpha));
        }
        '▔' => rect(0., 0., 1., 0.125, color),
        '▕' => rect(0.875, 0., 0.125, 1., color),
        '▖'..='▟' => {
            // Bitler: sol üst, sağ üst, sol alt, sağ alt.
            let quadrants: u8 = match c {
                '▖' => 0b0010,
                '▗' => 0b0001,
                '▘' => 0b1000,
                '▙' => 0b1011,
                '▚' => 0b1001,
                '▛' => 0b1110,
                '▜' => 0b1101,
                '▝' => 0b0100,
                '▞' => 0b0110,
                _ => 0b0111,
            };
            for (bit, x, y) in [(8, 0., 0.), (4, 0.5, 0.), (2, 0., 0.5), (1, 0.5, 0.5)] {
                if quadrants & bit != 0 {
                    rect(x, y, 0.5, 0.5, color);
                }
            }
        }
        _ => {
            // Merkezden çıkan kollar: yukarı, sağ, aşağı, sol.
            let (up, right, down, left) = match c {
                '─' | '━' => (0, 1, 0, 1),
                '│' | '┃' => (1, 0, 1, 0),
                '┌' | '┏' | '╭' => (0, 1, 1, 0),
                '┐' | '┓' | '╮' => (0, 0, 1, 1),
                '└' | '┗' | '╰' => (1, 1, 0, 0),
                '┘' | '┛' | '╯' => (1, 0, 0, 1),
                '├' | '┣' => (1, 1, 1, 0),
                '┤' | '┫' => (1, 0, 1, 1),
                '┬' | '┳' => (0, 1, 1, 1),
                '┴' | '┻' => (1, 1, 0, 1),
                '┼' | '╋' => (1, 1, 1, 1),
                '╴' => (0, 0, 0, 1),
                '╵' => (1, 0, 0, 0),
                '╶' => (0, 1, 0, 0),
                '╷' => (0, 0, 1, 0),
                _ => return false,
            };
            let heavy = matches!(
                c,
                '━' | '┃' | '┏' | '┓' | '┗' | '┛' | '┣' | '┫' | '┳' | '┻' | '╋'
            );
            let thick = px((if heavy { 2. * scale } else { scale }).round().max(1.) / scale);
            let snap = |v: Pixels| px((f32::from(v) * scale).round() / scale);
            let x = snap(cell.left() + (w - thick) / 2.);
            let y = snap(cell.top() + (h - thick) / 2.);
            if left + right > 0 {
                let from = if left > 0 { cell.left() } else { x };
                let to = if right > 0 { cell.right() } else { x + thick };
                out.push(fill(
                    Bounds::new(point(from, y), size(to - from, thick)),
                    color,
                ));
            }
            if up + down > 0 {
                let from = if up > 0 { cell.top() } else { y };
                let to = if down > 0 { cell.bottom() } else { y + thick };
                out.push(fill(
                    Bounds::new(point(x, from), size(thick, to - from)),
                    color,
                ));
            }
        }
    }
    true
}

/// Verilen hücredeki bağlantı: OSC 8 bağlantısı ya da satırda görünen adres.
/// Adresle birlikte yazılı olduğu hücreler döner.
pub fn url_at(term: &Term<Listener>, at: GridPoint) -> Option<(String, Vec<GridPoint>)> {
    let row = &term.grid()[at.line];
    if let Some(link) = row[at.column].hyperlink() {
        return Some((link.uri().to_string(), link_cells(term, at)));
    }
    let chars: Vec<char> = (0..term.columns()).map(|ix| row[Column(ix)].c).collect();
    let range = url_in(&chars, at.column.0)?;
    let url = chars[range.clone()].iter().collect();
    let cells = range.map(|column| GridPoint::new(at.line, Column(column)));
    Some((url, cells.collect()))
}

fn url_in(chars: &[char], at: usize) -> Option<Range<usize>> {
    let inside = |c: &char| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>' | '`' | '│');
    if !inside(chars.get(at)?) {
        return None;
    }
    let start = chars[..at]
        .iter()
        .rposition(|c| !inside(c))
        .map_or(0, |ix| ix + 1);
    let word: String = chars[start..].iter().take_while(|c| inside(c)).collect();
    let begin = word.find("https://").or_else(|| word.find("http://"))?;
    let url = word[begin..].trim_end_matches(['.', ',', ';', ':', ')', ']', '}', '!', '?']);
    let first = start + word[..begin].chars().count();
    let range = first..first + url.chars().count();
    range.contains(&at).then_some(range)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_url_under_the_pointer() {
        let chars: Vec<char> = "bkz (https://a.b/c?d=1). son".chars().collect();
        assert_eq!(url_in(&chars, 10), Some(5..22));
        assert_eq!(url_in(&chars, 1), None);
        assert_eq!(url_in(&chars, 23), None);
        assert_eq!(url_in(&chars, 99), None);
    }
}

/// Görünür ızgaranın bir satırı: her hücrenin karakteri ve geniş karakterin
/// ara hücresi olup olmadığı. `wrapped`: satır bir sonrakine sarılmış.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Row {
    pub cells: Vec<(char, bool)>,
    pub wrapped: bool,
}

/// Mantıksal satırdaki bir karakter (ara hücreler hariç).
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// Metindeki bayt konumu.
    pub byte: usize,
    pub row: usize,
    pub col: usize,
    /// Ekranda kapladığı hücre sayısı (geniş karakter 2).
    pub width: usize,
}

/// Sarılmış satırlar birleştirilmiş tek bir komut satırı.
#[derive(Clone, Debug, PartialEq)]
pub struct Logical {
    pub text: String,
    pub cells: Vec<Cell>,
    /// Bu satırın kapladığı görünür satırlar.
    pub rows: Range<usize>,
}

/// Vurgulanacak bir alanın bir görünür satırdaki parçası; `end` hariç.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub row: usize,
    pub start: usize,
    pub end: usize,
}

/// Görünür ızgarayı satır satır okur.
pub fn visible_rows(term: &Term<Listener>) -> Vec<Row> {
    let content = term.renderable_content();
    let lines = term.screen_lines();
    let mut rows = vec![Row::default(); lines];
    for indexed in content.display_iter {
        let Some(view) = point_to_viewport(content.display_offset, indexed.point) else {
            continue;
        };
        if view.line >= lines {
            break;
        }
        let row = &mut rows[view.line];
        if indexed.flags.contains(Flags::WRAPLINE) {
            row.wrapped = true;
        }
        let spacer = indexed
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
        row.cells.push((indexed.c, spacer));
    }
    rows
}

/// Sarılmış satırları mantıksal satırlara böler.
pub fn logical_lines(rows: &[Row]) -> Vec<Logical> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let first = i;
        while rows[i].wrapped && i + 1 < rows.len() {
            i += 1;
        }
        let mut text = String::new();
        let mut cells = Vec::new();
        for (row_index, row) in rows.iter().enumerate().take(i + 1).skip(first) {
            for (col, &(c, spacer)) in row.cells.iter().enumerate() {
                if spacer {
                    continue;
                }
                let wide = row.cells.get(col + 1).is_some_and(|&(_, s)| s);
                cells.push(Cell {
                    byte: text.len(),
                    row: row_index,
                    col,
                    width: 1 + usize::from(wide),
                });
                text.push(c);
            }
        }
        out.push(Logical {
            text,
            cells,
            rows: first..i + 1,
        });
        i += 1;
    }
    out
}

/// Satırdaki `names` alanlarının karakter (hücre listesi) aralıkları.
pub fn field_ranges(line: &Logical, names: &[String]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for range in template::fields(&line.text) {
        let name = &line.text[range.start + 2..range.end - 2];
        if !names.iter().any(|n| n == name) {
            continue;
        }
        let inside: Vec<usize> = line
            .cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| range.contains(&cell.byte))
            .map(|(i, _)| i)
            .collect();
        if let (Some(&first), Some(&last)) = (inside.first(), inside.last()) {
            out.push(first..last + 1);
        }
    }
    out
}

/// Alanları ekran aralıklarına böler; sarılan alan her satırda ayrı parça olur.
pub fn highlight_spans(lines: &[Logical], names: &[String]) -> Vec<Span> {
    let mut out = Vec::new();
    for line in lines {
        for range in field_ranges(line, names) {
            let mut current: Option<Span> = None;
            for cell in &line.cells[range] {
                let end = cell.col + cell.width;
                match &mut current {
                    Some(span) if span.row == cell.row => span.end = end,
                    _ => {
                        out.extend(current.take());
                        current = Some(Span {
                            row: cell.row,
                            start: cell.col,
                            end,
                        });
                    }
                }
            }
            out.extend(current);
        }
    }
    out
}

/// Ekrandaki vurgu aralıkları; alt ekranda ve alan yokken boş.
pub fn highlights(term: &Term<Listener>, names: &[String]) -> Vec<Span> {
    if names.is_empty() || term.mode().contains(TermMode::ALT_SCREEN) {
        return Vec::new();
    }
    highlight_spans(&logical_lines(&visible_rows(term)), names)
}

/// İmlecin (satır, sütun) konumunun mantıksal satırı ve karakter sırası.
pub fn cursor_in(lines: &[Logical], row: usize, col: usize) -> Option<(usize, usize)> {
    let index = lines.iter().position(|line| line.rows.contains(&row))?;
    let before = lines[index]
        .cells
        .iter()
        .take_while(|cell| (cell.row, cell.col) < (row, col))
        .count();
    Some((index, before))
}

/// Alanı silip imleci oraya getiren bayt dizisi: imleç alanın sonuna gider,
/// sonra alanın karakter sayısı kadar silinir.
pub fn field_erase_bytes(cursor: usize, field: &Range<usize>, app_cursor: bool) -> Vec<u8> {
    let (right, left): (&[u8], &[u8]) = if app_cursor {
        (b"\x1bOC", b"\x1bOD")
    } else {
        (b"\x1b[C", b"\x1b[D")
    };
    let mut out = Vec::new();
    if cursor <= field.end {
        for _ in cursor..field.end {
            out.extend_from_slice(right);
        }
    } else {
        for _ in field.end..cursor {
            out.extend_from_slice(left);
        }
    }
    out.extend(std::iter::repeat_n(0x7f, field.len()));
    out
}

#[cfg(test)]
mod field_tests {
    use super::*;

    fn row(text: &str, wrapped: bool) -> Row {
        Row {
            cells: text.chars().map(|c| (c, false)).collect(),
            wrapped,
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn wrapped_rows_form_one_logical_line() {
        let lines = logical_lines(&[
            row("$ scp {{kay", true),
            row("nak}} x", false),
            row("y", false),
        ]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].rows, 0..2);
        assert_eq!(lines[0].text, "$ scp {{kaynak}} x");
        assert_eq!(lines[1].rows, 2..3);
    }

    #[test]
    fn highlight_splits_wrapped_field_per_row() {
        let rows = [row("cp {{kay", true), row("nak}} a", false)];
        let spans = highlight_spans(&logical_lines(&rows), &names(&["kaynak"]));
        assert_eq!(
            spans,
            vec![
                Span {
                    row: 0,
                    start: 3,
                    end: 8
                },
                Span {
                    row: 1,
                    start: 0,
                    end: 5
                },
            ]
        );
    }

    #[test]
    fn wide_char_spacer_is_skipped_and_counts_two_cells() {
        // "界" iki hücre kaplar; ara hücre atlanır, alan 2. sütundan başlar.
        let mut wide = row("", false);
        wide.cells = vec![
            ('界', false),
            (' ', true),
            ('{', false),
            ('{', false),
            ('a', false),
            ('}', false),
            ('}', false),
        ];
        let spans = highlight_spans(&logical_lines(&[wide]), &names(&["a"]));
        assert_eq!(
            spans,
            vec![Span {
                row: 0,
                start: 2,
                end: 7
            }]
        );
    }

    #[test]
    fn only_listed_names_are_highlighted() {
        let rows = [row("{{a}} {{ b }} {{.Names}} {{hedef}}", false)];
        let lines = logical_lines(&rows);
        assert_eq!(
            field_ranges(&lines[0], &names(&["a", "hedef"])),
            vec![0..5, 25..34]
        );
    }

    #[test]
    fn cursor_counts_characters_not_cells() {
        let mut wide = row("ab", false);
        wide.cells = vec![('界', false), (' ', true), ('c', false)];
        let lines = logical_lines(&[wide]);
        assert_eq!(cursor_in(&lines, 0, 3), Some((0, 2)));
        assert_eq!(cursor_in(&lines, 1, 0), None);
    }

    #[test]
    fn erase_moves_to_field_end_then_deletes() {
        // İmleç alanın başında (0), alan 0..3: 3 sağ ok, 3 silme.
        let bytes = field_erase_bytes(0, &(0..3), false);
        assert_eq!(bytes, b"\x1b[C\x1b[C\x1b[C\x7f\x7f\x7f".to_vec());
        // İmleç alanın sonrasında (5), alan 1..3: 2 sol ok, 2 silme; uygulama modunda.
        let bytes = field_erase_bytes(5, &(1..3), true);
        assert_eq!(bytes, b"\x1bOD\x1bOD\x7f\x7f".to_vec());
    }
}
