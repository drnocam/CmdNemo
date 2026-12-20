//! Man sayfasının (ya da `--help` çıktısının) düz metninden seçenekleri çıkarır.

/// Seçenek içermeyen ya da başka komutları anlatan bölümler.
const SKIP: [&str; 22] = [
    "NAME",
    "SYNOPSIS",
    "EXAMPLE",
    "EXAMPLES",
    "SEE ALSO",
    "AUTHOR",
    "AUTHORS",
    "REPORTING BUGS",
    "BUGS",
    "BUG REPORTS",
    "HISTORY",
    "COPYRIGHT",
    "ENVIRONMENT",
    "ENVIRONMENT VARIABLES",
    "FILES",
    "EXIT STATUS",
    "EXIT VALUES",
    "RETURN VALUE",
    "DIAGNOSTICS",
    "STANDARDS",
    "CAVEATS",
    "NOTES",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManOption {
    pub short: String,
    pub long: String,
    /// Komuta yazılacak değer; tanımdakiyle aynı biçimde (`{{ad}}` ya da `={{ad}}`).
    pub arg: String,
    pub help: String,
    /// Sayfadaki alt başlık, yoksa bölüm adı.
    pub section: String,
}

impl ManOption {
    pub fn flags(&self) -> String {
        match (self.short.as_str(), self.long.as_str()) {
            ("", flag) | (flag, "") => flag.to_string(),
            (short, long) => format!("{short} {long}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManPage {
    /// Tek satırlık açıklama.
    pub summary: String,
    /// Bayraksız girdiler, ör. `file`.
    pub operands: Vec<String>,
    pub options: Vec<ManOption>,
}

impl ManPage {
    pub fn parse(text: &str) -> Self {
        Parser::default().run(&clean(text))
    }

    /// Kısa bayraklar tek kümede yazılabilir mi (`-la`)? `-name` gibi tek çizgili
    /// uzun bayrağı olan komutlarda yazılamaz.
    pub fn clusters(&self) -> bool {
        !self.options.iter().any(|option| {
            [&option.short, &option.long]
                .into_iter()
                .any(|f| is_word(f))
        })
    }
}

/// `-name`: tek çizgili, birden çok harfli bayrak.
fn is_word(flag: &str) -> bool {
    !flag.starts_with("--") && flag.chars().count() > 2
}

#[derive(Default)]
struct Parser {
    page: ManPage,
    /// "NAME" bölümü görüldü: sütun 0'daki her satır başlıktır.
    man: bool,
    section: String,
    sub: String,
    name: String,
    usage: String,
    usage_done: bool,
    /// Açıklaması toplanan seçenek `page.options`ın sonuncusudur.
    open: bool,
    tag_indent: usize,
    /// Açıklamanın sütunu; ilk açıklama satırında belli olur.
    desc_col: Option<usize>,
    /// İlk paragraf bitti.
    closed: bool,
    /// Önceki satır seçenek satırıydı.
    after_tag: bool,
}

impl Parser {
    fn run(mut self, text: &str) -> ManPage {
        for line in text.lines() {
            self.line(line);
        }
        self.page.summary = summary(&self.name);
        self.page.operands = operands(&self.usage);
        self.page
    }

    fn line(&mut self, line: &str) {
        let text = line.trim();
        let indent = line.len() - line.trim_start().len();
        if text.is_empty() {
            self.closed |= self.open && self.desc_col.is_some();
            self.usage_done |= !self.usage.is_empty();
            self.after_tag = false;
            return;
        }
        let skipped = SKIP.contains(&self.section.as_str()) || self.sub.starts_with("Example");
        let nested = self.open && self.desc_col.is_some_and(|col| indent >= col);
        if text.starts_with('-')
            && !skipped
            && !nested
            && let Some(tag) = Tag::parse(text)
        {
            self.push(tag, indent);
            return;
        }
        self.after_tag = false;
        if indent == 0 {
            self.heading(text);
            return;
        }
        match self.section.as_str() {
            "NAME" => {
                self.name = format!("{} {text}", self.name);
                return;
            }
            "SYNOPSIS" => {
                // "Traditional usage" gibi alt başlıklar kullanım satırı değildir.
                if indent > 4 && !self.usage_done {
                    self.usage = format!("{} {text}", self.usage);
                }
                return;
            }
            _ if skipped => return,
            _ => {}
        }
        if indent <= 4 && (self.man || text.ends_with(':')) {
            self.sub = text.trim_end_matches(':').to_string();
            self.open = false;
            return;
        }
        if !self.open {
            return;
        }
        if indent <= self.tag_indent {
            self.open = false;
            return;
        }
        self.desc_col.get_or_insert(indent);
        if !self.closed
            && let Some(option) = self.page.options.last_mut()
        {
            if !option.help.is_empty() {
                option.help.push(' ');
            }
            option.help.push_str(text);
        }
    }

    /// Sütun 0'daki satır: man'de bölüm, `--help`te "Options:" gibi bir başlık.
    fn heading(&mut self, text: &str) {
        self.open = false;
        if let Some(usage) = strip_usage(text) {
            self.usage = usage.to_string();
            self.usage_done = true;
            return;
        }
        let upper = !text.chars().any(char::is_lowercase);
        if text.contains('(') {
            // Sayfanın üst ve alt satırı: "LS(1)  User Commands  LS(1)"
        } else if self.man || upper {
            self.man |= text == "NAME";
            self.section = text.to_uppercase();
            self.sub.clear();
        } else if let Some(title) = text.strip_suffix(':') {
            self.section.clear();
            self.sub = title.to_string();
        }
    }

    fn push(&mut self, tag: Tag, indent: usize) {
        self.desc_col = tag.desc.as_ref().map(|(col, _)| indent + col);
        let help = tag.desc.map(|(_, text)| text).unwrap_or_default();
        let after_tag = std::mem::replace(&mut self.after_tag, help.is_empty());
        self.open = true;
        self.closed = false;
        // Alt alta yazılmış kısa ve uzun ad aynı seçenektir.
        if after_tag
            && self.tag_indent == indent
            && let Some(last) = self.page.options.last_mut()
            && last.help.is_empty()
            && (last.long.is_empty() && tag.short.is_empty()
                || last.short.is_empty() && tag.long.is_empty())
        {
            last.long.push_str(&tag.long);
            last.short.push_str(&tag.short);
            if last.arg.is_empty() || tag.arg.starts_with('=') {
                last.arg = tag.arg;
            }
            last.help = help;
            return;
        }
        self.tag_indent = indent;
        let known = self.page.options.iter().any(|known| {
            (!tag.long.is_empty() && known.long == tag.long)
                || (!tag.short.is_empty() && known.short == tag.short)
        });
        if known {
            // Aynı bayrak ikinci kez anlatılıyorsa açıklaması ilkine karışmasın.
            self.open = false;
            return;
        }
        let section = if self.sub.is_empty() {
            &self.section
        } else {
            &self.sub
        };
        self.page.options.push(ManOption {
            short: tag.short,
            long: tag.long,
            arg: tag.arg,
            help,
            section: section.clone(),
        });
    }
}

/// Seçenek satırı: `-f, --file=ARCHIVE` ve varsa aynı satırdaki açıklama.
#[derive(Debug, Default)]
struct Tag {
    short: String,
    long: String,
    arg: String,
    /// Satır başına göre sütunu ve metni.
    desc: Option<(usize, String)>,
}

impl Tag {
    fn parse(text: &str) -> Option<Self> {
        let (flags, desc) = split_desc(text);
        let mut tag = Self {
            desc: desc.map(|(col, text)| (col, text.to_string())),
            ..Self::default()
        };
        for (ix, part) in flag_parts(flags).into_iter().enumerate() {
            let Some((flag, rest)) = split_flag(&part) else {
                if ix == 0 {
                    return None;
                }
                continue;
            };
            let long = flag.starts_with("--") || is_word(&flag);
            let slot = if long { &mut tag.long } else { &mut tag.short };
            if slot.is_empty() {
                *slot = flag;
            } else if long && tag.short.is_empty() && is_word(&flag) {
                tag.short = flag;
            } else {
                continue;
            }
            // Uzun bayrağın değeri geçerlidir; komuta o yazılır.
            let arg = arg_of(&rest);
            if long || tag.arg.is_empty() {
                let arg = if arg.is_empty() { tag.arg.clone() } else { arg };
                tag.arg = arg;
            }
        }
        Some(tag)
    }
}

/// Açıklama en az iki boşlukla ayrılır; man'de etiket tam sütun dolduruyorsa tek boşlukla.
fn split_desc(text: &str) -> (&str, Option<(usize, &str)>) {
    if let Some(at) = text.find("  ") {
        let desc = text[at..].trim_start();
        return (&text[..at], Some((text.len() - desc.len(), desc)));
    }
    if let (Some(head), Some(rest)) = (text.get(..6), text.get(7..))
        && text.as_bytes()[6] == b' '
        && !head.contains(',')
        && !head.ends_with(' ')
        && rest.contains(' ')
        && rest.starts_with(|c: char| c.is_alphanumeric())
    {
        return (head, Some((7, rest)));
    }
    (text, None)
}

/// `-f, --file=X` → iki parça. Çizgiyle başlamayan parça öncekinin devamıdır.
fn flag_parts(text: &str) -> Vec<String> {
    let text = text.replace(" or -", ", -").replace(" | -", ", -");
    let mut parts: Vec<String> = Vec::new();
    for piece in text.split(',') {
        match parts.last_mut() {
            Some(last) if !piece.trim_start().starts_with('-') => {
                last.push(',');
                last.push_str(piece);
            }
            _ => parts.push(piece.trim().to_string()),
        }
    }
    parts
}

/// Bayrağı ve kalanını ayırır; `--[no-]x` olumlu haliyle okunur.
fn split_flag(part: &str) -> Option<(String, String)> {
    let part = part.replacen("--[no-]", "--", 1);
    let dashes = part.len() - part.trim_start_matches('-').len();
    let body = &part[dashes..];
    let end = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || "-_.?#@%+".contains(c)))
        .unwrap_or(body.len());
    let name = body[..end].trim_end_matches('.');
    let rest = &body[end..];
    let separated = rest.is_empty() || rest.starts_with([' ', '=', '[', '<', '{', ':']);
    let named = name.starts_with(|c: char| c.is_ascii_alphanumeric() || "?#@%".contains(c));
    // Tırnak ve satır sonu çizgisi örnek komutta olur, seçenek adında olmaz.
    let example = rest.contains(['"', '\'', '\\', '$']);
    if !(1..=2).contains(&dashes) || !named || !separated || example {
        return None;
    }
    Some((format!("{}{name}", &part[..dashes]), rest.to_string()))
}

/// `=ARCHIVE` → `={{archive}}`. İsteğe bağlı değer (`[=WHEN]`) yazılmaz.
fn arg_of(rest: &str) -> String {
    let text = rest.trim();
    let optional = text.starts_with('[') && text.find(']') == Some(text.len() - 1);
    if text.is_empty() || optional || text.split_whitespace().count() > 3 {
        return String::new();
    }
    let (eq, text) = match text.strip_prefix('=') {
        Some(text) => ("=", text),
        None => ("", text),
    };
    let name = slug(text, '_');
    let name = if name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        &name
    } else {
        "value"
    };
    format!("{eq}{{{{{name}}}}}")
}

/// Küçük harfli ASCII ad; öbür karakterler tek ayırıcıya iner.
pub(crate) fn slug(text: &str, separator: char) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let c = match c {
            'ç' | 'Ç' => 'c',
            'ğ' | 'Ğ' => 'g',
            'ı' | 'İ' => 'i',
            'ö' | 'Ö' => 'o',
            'ş' | 'Ş' => 's',
            'ü' | 'Ü' => 'u',
            c => c.to_ascii_lowercase(),
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(separator) {
            out.push(separator);
        }
        if out.len() >= 32 {
            break;
        }
    }
    out.trim_end_matches(separator).to_string()
}

/// "ls - list directory contents" → "list directory contents"
fn summary(name: &str) -> String {
    // Ayraç yalnız çizgilerden oluşan sözcüktür: "-", "—", "--"
    let dash = |word: &&str| !word.is_empty() && word.chars().all(|c| "-–—".contains(c));
    name.split_whitespace()
        .skip_while(|word| !dash(word))
        .skip_while(dash)
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_usage(text: &str) -> Option<&str> {
    let head = text.get(..6)?;
    head.eq_ignore_ascii_case("usage:")
        .then(|| text[6..].trim())
        .filter(|usage| !usage.is_empty())
}

/// Kullanım satırındaki bayraksız girdiler: `cp [OPTION]... SOURCE DEST` → source, dest
fn operands(usage: &str) -> Vec<String> {
    let mut items = vec![String::new()];
    let mut depth = 0;
    for c in usage.chars() {
        match c {
            '[' | '<' | '{' | '(' => depth += 1,
            ']' | '>' | '}' | ')' => depth -= 1,
            _ => {}
        }
        if c.is_whitespace() && depth <= 0 {
            items.push(String::new());
        } else if let Some(item) = items.last_mut() {
            item.push(c);
        }
    }
    items.retain(|item| !item.is_empty());
    let mut out: Vec<String> = Vec::new();
    let mut skip = true;
    for item in items {
        // İlk öğe komutun adı, çıplak bayraktan sonraki ise onun değeridir.
        if std::mem::take(&mut skip) {
            continue;
        }
        if item.starts_with('-') {
            skip = item != "--";
            continue;
        }
        let inner = item.trim_matches(|c| "[]<>.".contains(c));
        let word = !inner.is_empty()
            && inner.len() <= 24
            && inner.starts_with(|c: char| c.is_ascii_alphabetic())
            && inner
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        let name = slug(inner, '_');
        // Çıplak küçük harfli söz alt komuttur: `git commit`.
        let literal = item == inner && !inner.chars().any(char::is_uppercase);
        let generic = ["option", "options", "flags"]
            .iter()
            .any(|word| name.ends_with(word));
        if word && !literal && !generic && !out.contains(&name) {
            out.push(name);
        }
    }
    out.truncate(3);
    out
}

/// Kaçış dizilerini ve üst üste basılmış harfleri atar, sekmeyi boşluğa çevirir.
fn clean(text: &str) -> String {
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    let mut column = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{8}' => {
                out.pop();
                column = usize::saturating_sub(column, 1);
            }
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // Bağlantı: BEL ya da ESC \ ile biter.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {}
            '\n' => {
                out.push(c);
                column = 0;
            }
            '\t' => {
                let width = 8 - column % 8;
                out.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            c => {
                out.push(match c {
                    '\u{2010}' | '\u{2011}' | '\u{2212}' => '-',
                    '\u{a0}' => ' ',
                    c => c,
                });
                column += 1;
            }
        }
    }
    out.into_iter().collect()
}
