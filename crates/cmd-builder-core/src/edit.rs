//! Tanımı düzenleme: kimlik üretme, bağlarıyla silme ve man sayfasıyla birleştirme.

use std::collections::{BTreeMap, BTreeSet};

use crate::{CommandSpec, Group, ManOption, ManPage, Opt, Place, Text, man::slug};

/// Bayraksız girdilerin grubu.
const OPERANDS: &str = "operands";

fn english(text: &str) -> Text {
    if text.is_empty() {
        return Text::default();
    }
    Text::Langs(BTreeMap::from([("en".to_string(), text.to_string())]))
}

fn both(tr: &str, en: &str) -> Text {
    Text::Langs(BTreeMap::from([
        ("tr".to_string(), tr.to_string()),
        ("en".to_string(), en.to_string()),
    ]))
}

/// `base`, doluysa `base-2`, `base-3`…
fn fresh(base: &str, fallback: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = if base.is_empty() { fallback } else { base };
    let mut id = base.to_string();
    let mut n = 2;
    while taken(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

impl CommandSpec {
    /// `"git commit"` → `"git-commit"`
    pub fn id_for(program: &str) -> String {
        match slug(program, '-') {
            id if id.is_empty() => "yeni-tanim".into(),
            id => id,
        }
    }

    pub fn add_group(&mut self, label: Text) -> usize {
        let base = slug(label.get("en"), '-');
        let id = fresh(&base, "grup", |id| self.groups.iter().any(|g| g.id == id));
        self.groups.push(Group {
            id,
            label,
            ..Group::default()
        });
        self.groups.len() - 1
    }

    /// Kimliği bayrağından (yoksa adından) üretilir; seçeneğin yeri döner.
    pub fn add_option(&mut self, mut option: Opt) -> usize {
        let base = [&option.long, &option.short]
            .into_iter()
            .map(|flag| slug(flag, '-'))
            .find(|base| !base.is_empty())
            .unwrap_or_else(|| slug(option.label.get("en"), '-'));
        // "sudo" ayrılmış bir addır.
        option.id = fresh(&base, "secenek", |id| {
            id == "sudo" || self.option(id).is_some()
        });
        self.options.push(option);
        self.options.len() - 1
    }

    /// Seçeneği ve ona değinen her şeyi siler; koşulu kalmayan kural ve uyarı da gider.
    pub fn remove_option(&mut self, id: &str) {
        self.options.retain(|option| option.id != id);
        self.defaults.retain(|known| known != id);
        for template in &mut self.templates {
            template.select.retain(|known| known != id);
        }
        self.rules.retain_mut(|rule| {
            let before = rule.clone();
            for ids in [&mut rule.when, &mut rule.disable, &mut rule.require] {
                ids.retain(|known| known != id);
            }
            *rule == before
                || !(rule.when.is_empty() || rule.disable.is_empty() && rule.require.is_empty())
        });
        self.warnings.retain_mut(|warning| {
            let conditional = !warning.when.is_empty();
            warning.when.retain(|known| known != id);
            warning.unless.retain(|known| known != id);
            // Koşulu silinen uyarı "hep görünür" olmasın.
            !(conditional && warning.when.is_empty())
        });
    }

    /// Grubu seçenekleriyle birlikte siler.
    pub fn remove_group(&mut self, id: &str) {
        let options: Vec<String> = self.options_in(id).map(|opt| opt.id.clone()).collect();
        for option in options {
            self.remove_option(&option);
        }
        self.groups.retain(|group| group.id != id);
    }

    /// Seçeneği grubundaki komşusuyla yer değiştirir.
    pub fn move_option(&mut self, id: &str, up: bool) {
        let Some(at) = self.options.iter().position(|option| option.id == id) else {
            return;
        };
        let same = |ix: &usize| self.options[*ix].group == self.options[at].group;
        let other = if up {
            (0..at).rev().find(same)
        } else {
            (at + 1..self.options.len()).find(same)
        };
        if let Some(other) = other {
            self.options.swap(at, other);
        }
    }

    fn position_of(&self, found: &ManOption) -> Option<usize> {
        let same =
            |flag: &str, opt: &Opt| !flag.is_empty() && (opt.short == flag || opt.long == flag);
        self.options
            .iter()
            .position(|opt| same(&found.long, opt) || same(&found.short, opt))
    }

    /// Sayfada olup tanımda olmayan seçeneklerin yerleri.
    pub fn man_new(&self, page: &ManPage) -> Vec<usize> {
        (0..page.options.len())
            .filter(|ix| self.position_of(&page.options[*ix]).is_none())
            .collect()
    }

    /// Tanımda olup sayfada geçmeyen bayraklar.
    pub fn man_gone(&self, page: &ManPage) -> Vec<String> {
        let known: BTreeSet<usize> = page
            .options
            .iter()
            .filter_map(|found| self.position_of(found))
            .collect();
        self.options
            .iter()
            .enumerate()
            .filter(|(ix, opt)| {
                !known.contains(ix) && !(opt.short.is_empty() && opt.long.is_empty())
            })
            .map(|(_, opt)| opt.flags())
            .collect()
    }

    /// Seçilen yeni seçenekleri ekler. Var olanların yalnız boş açıklaması doldurulur.
    pub fn merge_man(&mut self, page: &ManPage, picked: &BTreeSet<usize>) {
        if self.help.is_empty() {
            self.help = english(&capital(&page.summary));
        }
        let clusters = page.clusters();
        for (ix, found) in page.options.iter().enumerate() {
            if let Some(known) = self.position_of(found) {
                let known = &mut self.options[known];
                if known.help.is_empty() {
                    known.help = english(&found.help);
                }
                continue;
            }
            if !picked.contains(&ix) {
                continue;
            }
            let group = self.man_group(&found.section);
            let cluster = clusters && found.arg.is_empty() && found.short.chars().count() == 2;
            let option = Opt {
                group,
                short: found.short.clone(),
                long: found.long.clone(),
                label: english(&label_of(found)),
                help: english(&found.help),
                arg: self.free_arg(found),
                place: if cluster {
                    Place::Cluster
                } else {
                    Place::Middle
                },
                ..Opt::default()
            };
            self.add_option(option);
        }
        // Bayraksız girdiler yalnız tanımda hiç yoksa eklenir.
        let bare = |opt: &Opt| opt.short.is_empty() && opt.long.is_empty();
        if self.options.iter().any(bare) || page.operands.is_empty() {
            return;
        }
        if !self.groups.iter().any(|group| group.id == OPERANDS) {
            self.groups.push(Group {
                id: OPERANDS.into(),
                label: both("Girdiler", "Arguments"),
                ..Group::default()
            });
        }
        for name in &page.operands {
            self.add_option(Opt {
                group: OPERANDS.into(),
                label: english(&capital(&name.replace('_', " "))),
                arg: format!("{{{{{name}}}}}"),
                place: Place::Tail,
                ..Opt::default()
            });
        }
    }

    /// Aynı yer tutucu iki seçenekte olursa değerleri de ortak olur; ikincisi adını bayraktan alır.
    fn free_arg(&self, found: &ManOption) -> String {
        let taken = |arg: &str| {
            let arg = arg.trim_start_matches('=');
            self.options
                .iter()
                .any(|opt| opt.arg.trim_start_matches('=') == arg)
        };
        if found.arg.is_empty() || !taken(&found.arg) {
            return found.arg.clone();
        }
        let eq = if found.arg.starts_with('=') { "=" } else { "" };
        let name = slug(&format!("{}{}", found.short, found.long), '_');
        let name = if found.long.is_empty() {
            name
        } else {
            slug(&found.long, '_')
        };
        let mut arg = format!("{eq}{{{{{name}}}}}");
        let mut n = 2;
        while taken(&arg) {
            arg = format!("{eq}{{{{{name}_{n}}}}}");
            n += 1;
        }
        arg
    }

    fn man_group(&mut self, section: &str) -> String {
        let label = match section.to_uppercase().as_str() {
            "" | "OPTIONS" | "DESCRIPTION" => both("Seçenekler", "Options"),
            upper if upper == section => english(&capital(&section.to_lowercase())),
            _ => english(section),
        };
        let known = self
            .groups
            .iter()
            .position(|group| group.label.get("en").eq_ignore_ascii_case(label.get("en")));
        let ix = known.unwrap_or_else(|| self.add_group(label));
        self.groups[ix].id.clone()
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Uzun bayraktan okunur ad; yalnız kısa bayrak varsa açıklamanın başı.
fn label_of(found: &ManOption) -> String {
    if !found.long.is_empty() {
        return capital(&found.long.trim_start_matches('-').replace(['-', '_'], " "));
    }
    let first = found.help.split(['.', ';', '(']).next().unwrap_or_default();
    let mut label = String::new();
    for word in first.split_whitespace() {
        if label.chars().count() + word.chars().count() > 44 {
            label.push('…');
            break;
        }
        if !label.is_empty() {
            label.push(' ');
        }
        label.push_str(word);
    }
    if label.is_empty() {
        found.short.clone()
    } else {
        capital(&label)
    }
}
