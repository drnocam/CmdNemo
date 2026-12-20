//! Parametrik komut tanımı ve seçimlerden komut üretimi.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::Redirect;

/// Dile göre metin. Tanımda düz metin (her dilde aynı) ya da `{"tr": …, "en": …}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Text {
    Same(String),
    Langs(BTreeMap<String, String>),
}

impl Default for Text {
    fn default() -> Self {
        Self::Same(String::new())
    }
}

impl Text {
    /// İstenen dil yoksa İngilizce, o da yoksa ilk metin.
    pub fn get(&self, lang: &str) -> &str {
        match self {
            Self::Same(text) => text,
            Self::Langs(map) => map
                .get(lang)
                .or_else(|| map.get("en"))
                .or_else(|| map.values().next())
                .map_or("", String::as_str),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.get("en").is_empty()
    }

    /// Yalnız bu dilde yazılmış metin; başka dile düşmez.
    pub fn exact(&self, lang: &str) -> &str {
        match self {
            Self::Same(text) => text,
            Self::Langs(map) => map.get(lang).map_or("", String::as_str),
        }
    }

    /// Bir dilin metnini değiştirir, `langs` içindeki öbür diller olduğu gibi kalır.
    pub fn set(&mut self, lang: &str, text: &str, langs: &[&str]) {
        if self.exact(lang) == text {
            return;
        }
        let mut map = match std::mem::take(self) {
            Self::Same(old) if old.is_empty() => BTreeMap::new(),
            Self::Same(old) => langs.iter().map(|l| (l.to_string(), old.clone())).collect(),
            Self::Langs(map) => map,
        };
        if text.is_empty() {
            map.remove(lang);
        } else {
            map.insert(lang.to_string(), text.to_string());
        }
        if !map.is_empty() {
            *self = Self::Langs(map);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Select {
    /// En fazla bir seçenek (radyo).
    One,
    #[default]
    Many,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub id: String,
    pub label: Text,
    pub select: Select,
    /// En az bir seçim gerekir.
    pub required: bool,
}

/// Seçeneğin komuttaki yeri.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Kısa bayraklar tek kümede: `-czvf {{file}}`
    Cluster,
    /// Kümeden sonra, uzun adıyla.
    #[default]
    Middle,
    /// En sonda, kısa adıyla; bayraksızsa konumsal.
    Tail,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opt {
    pub id: String,
    pub group: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub short: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub long: String,
    pub label: Text,
    pub help: Text,
    #[serde(skip_serializing_if = "Text::is_empty")]
    pub note: Text,
    /// Komuta yazılacak değer, ör. `{{file}}`. `=` ile başlarsa bayrağa bitişir.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub arg: String,
    pub place: Place,
}

impl Opt {
    /// Gösterim: `-f --file`
    pub fn flags(&self) -> String {
        match (self.short.as_str(), self.long.as_str()) {
            ("", "") => self.arg.clone(),
            ("", flag) | (flag, "") => flag.to_string(),
            (short, long) => format!("{short} {long}"),
        }
    }
}

/// `when` içindekilerden biri seçiliyken geçerli kural.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub when: Vec<String>,
    pub disable: Vec<String>,
    pub require: Vec<String>,
    pub reason: Text,
}

/// `when` boşsa ya da biri seçiliyse, `unless` içindekilerin hiçbiri seçili değilse görünür.
/// Kimlik yerine `sudo` da yazılabilir.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Warning {
    pub when: Vec<String>,
    pub unless: Vec<String>,
    pub text: Text,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpecTemplate {
    pub name: Text,
    pub help: Text,
    pub select: Vec<String>,
    /// Yer tutucu adı -> gerçek değer.
    pub values: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandSpec {
    pub id: String,
    pub program: String,
    pub name: Text,
    pub help: Text,
    pub tags: Vec<String>,
    pub category: String,
    /// "Başa sudo ekle" anahtarı gösterilsin mi?
    pub sudo: bool,
    pub groups: Vec<Group>,
    pub options: Vec<Opt>,
    pub rules: Vec<Rule>,
    pub warnings: Vec<Warning>,
    pub defaults: Vec<String>,
    pub templates: Vec<SpecTemplate>,
}

/// Oluşturucunun durumu. Kapalı seçenekler `selected` içinde kalabilir; komuta
/// yazılmazlar, kural kalkınca kendiliğinden geri gelirler.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub selected: BTreeSet<String>,
    pub sudo: bool,
    /// Yer tutucu adı -> şablondan gelen gerçek değer.
    pub values: BTreeMap<String, String>,
    pub redirect: Redirect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Availability<'a> {
    Open,
    /// Seçili sayılır ve kaldırılamaz.
    Required(&'a Text),
    Disabled(&'a Text),
}

impl CommandSpec {
    /// Tanımı okur ve tutarlılığını denetler; hata metni kullanıcıya gösterilebilir.
    pub fn parse(json: &str) -> Result<Self, String> {
        let spec = Self::read(json)?;
        spec.validate()?;
        Ok(spec)
    }

    /// Tutarlılığı denetlemeden okur; yarım kalmış tanım da düzenlenebilsin diye.
    pub fn read(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|err| err.to_string())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() || self.program.trim().is_empty() {
            return Err("id / program: ?".into());
        }
        let mut groups = HashSet::new();
        for group in &self.groups {
            if group.id.is_empty() || !groups.insert(group.id.as_str()) {
                return Err(format!("groups: \"{}\"", group.id));
            }
        }
        let mut options = HashSet::new();
        for option in &self.options {
            if option.id.is_empty() || option.id == "sudo" || !options.insert(option.id.as_str()) {
                return Err(format!("options: \"{}\"", option.id));
            }
            if !groups.contains(option.group.as_str()) {
                return Err(format!("{}.group: \"{}\"", option.id, option.group));
            }
            if option.short.is_empty() && option.long.is_empty() && option.arg.is_empty() {
                return Err(format!("{}: short / long / arg: ?", option.id));
            }
            let bad_cluster = !option.short.starts_with('-') || option.short.chars().count() != 2;
            if option.place == Place::Cluster && bad_cluster {
                return Err(format!("{}.short: \"{}\"", option.id, option.short));
            }
        }
        let known = |place: &str, ids: &[String], sudo: bool| match ids
            .iter()
            .find(|id| !options.contains(id.as_str()) && !(sudo && *id == "sudo"))
        {
            Some(id) => Err(format!("{place}: \"{id}\"")),
            None => Ok(()),
        };
        for rule in &self.rules {
            known("rules.when", &rule.when, false)?;
            known("rules.disable", &rule.disable, false)?;
            known("rules.require", &rule.require, false)?;
        }
        for warning in &self.warnings {
            known("warnings.when", &warning.when, true)?;
            known("warnings.unless", &warning.unless, true)?;
        }
        known("defaults", &self.defaults, false)?;
        for template in &self.templates {
            known("templates.select", &template.select, false)?;
        }
        Ok(())
    }

    pub fn option(&self, id: &str) -> Option<&Opt> {
        self.options.iter().find(|option| option.id == id)
    }

    pub fn options_in<'a>(&'a self, group: &'a str) -> impl Iterator<Item = &'a Opt> {
        self.options.iter().filter(move |opt| opt.group == group)
    }

    pub fn default_state(&self) -> State {
        State {
            selected: self.defaults.iter().cloned().collect(),
            ..State::default()
        }
    }

    pub fn template_state(&self, template: &SpecTemplate) -> State {
        State {
            selected: template.select.iter().cloned().collect(),
            values: template.values.clone(),
            ..State::default()
        }
    }

    pub fn availability(&self, state: &State, id: &str) -> Availability<'_> {
        let mut required = None;
        for rule in &self.rules {
            if !rule.when.iter().any(|when| state.selected.contains(when)) {
                continue;
            }
            if rule.disable.iter().any(|other| other == id) {
                return Availability::Disabled(&rule.reason);
            }
            if rule.require.iter().any(|other| other == id) {
                required = Some(&rule.reason);
            }
        }
        required.map_or(Availability::Open, Availability::Required)
    }

    /// Komuta yazılacak mı? Kapalılar sayılmaz, zorunlular hep sayılır.
    pub fn is_on(&self, state: &State, id: &str) -> bool {
        match self.availability(state, id) {
            Availability::Open => state.selected.contains(id),
            Availability::Required(_) => true,
            Availability::Disabled(_) => false,
        }
    }

    /// Seçeneğe tıklanınca. Tek seçimli grupta öncekinin yerine geçer; zorunlu
    /// tek seçimli grupta seçili olan kaldırılamaz.
    pub fn toggle(&self, state: &mut State, id: &str) {
        let Some(option) = self.option(id) else {
            return;
        };
        if self.availability(state, id) != Availability::Open {
            return;
        }
        let group = self.groups.iter().find(|group| group.id == option.group);
        let one = group.is_some_and(|group| group.select == Select::One);
        let required = group.is_some_and(|group| group.required);
        if state.selected.contains(id) {
            if !(one && required) {
                state.selected.remove(id);
            }
            return;
        }
        if one {
            self.clear_group(state, &option.group);
        }
        state.selected.insert(id.to_string());
    }

    /// Gruptaki seçimleri kaldırır ("Yok").
    pub fn clear_group(&self, state: &mut State, group: &str) {
        for option in self.options_in(group) {
            state.selected.remove(&option.id);
        }
    }

    /// Seçim bekleyen zorunlu gruplar; boş değilse komut eksiktir.
    pub fn missing(&self, state: &State) -> Vec<&Group> {
        self.groups
            .iter()
            .filter(|group| {
                group.required
                    && !self
                        .options_in(&group.id)
                        .any(|opt| self.is_on(state, &opt.id))
            })
            .collect()
    }

    pub fn warnings(&self, state: &State) -> Vec<&Text> {
        let on = |id: &String| match id.as_str() {
            "sudo" => self.sudo && state.sudo,
            id => self.is_on(state, id),
        };
        self.warnings
            .iter()
            .filter(|w| (w.when.is_empty() || w.when.iter().any(on)) && !w.unless.iter().any(on))
            .map(|w| &w.text)
            .collect()
    }

    /// Seçimden türetilen ad: "Arşiv oluştur · gzip"
    pub fn suggest_name(&self, state: &State, lang: &str) -> String {
        let names: Vec<&str> = self
            .groups
            .iter()
            .filter(|group| group.select == Select::One)
            .flat_map(|group| self.options_in(&group.id))
            .filter(|option| self.is_on(state, &option.id))
            .map(|option| option.label.get(lang))
            .collect();
        if names.is_empty() {
            self.name.get(lang).to_string()
        } else {
            names.join(" · ")
        }
    }

    /// Yönlendirme dahil tam komut.
    pub fn build(&self, state: &State) -> String {
        self.build_bare(state) + &state.redirect.suffix(false)
    }

    /// Yönlendirmesiz komut; zincirde yönlendirmeyi düğüm yazar.
    pub fn build_bare(&self, state: &State) -> String {
        let on = |place: Place| {
            self.options
                .iter()
                .filter(move |opt| opt.place == place && self.is_on(state, &opt.id))
        };
        let mut parts = Vec::new();
        if self.sudo && state.sudo {
            parts.push("sudo".to_string());
        }
        parts.push(self.program.clone());

        // Argüman alan bayrak kümenin sonunda olmalı; birden çoksa kalanı ayrı yazılır.
        let mut cluster: String = on(Place::Cluster)
            .filter(|opt| opt.arg.is_empty())
            .map(|opt| &opt.short[1..])
            .collect();
        let mut with_arg = on(Place::Cluster).filter(|opt| !opt.arg.is_empty());
        let last = with_arg.next();
        if let Some(opt) = last {
            cluster += &opt.short[1..];
        }
        if !cluster.is_empty() {
            let arg = last.map_or(String::new(), |opt| joined(&opt.arg));
            parts.push(format!("-{cluster}{arg}"));
        }
        for opt in with_arg {
            parts.push(format!("{}{}", opt.short, joined(&opt.arg)));
        }
        for opt in on(Place::Middle) {
            parts.push(single(opt, &opt.long, &opt.short));
        }
        for opt in on(Place::Tail) {
            parts.push(single(opt, &opt.short, &opt.long));
        }
        fill(&parts.join(" "), &state.values)
    }
}

/// Değer bayraktan boşlukla ayrılır, `=` ile başlıyorsa bitişir.
fn joined(arg: &str) -> String {
    if arg.is_empty() || arg.starts_with('=') {
        arg.to_string()
    } else {
        format!(" {arg}")
    }
}

fn single(opt: &Opt, first: &str, second: &str) -> String {
    let flag = if first.is_empty() { second } else { first };
    if flag.is_empty() {
        opt.arg.clone()
    } else {
        format!("{flag}{}", joined(&opt.arg))
    }
}

/// `{{ad}}` yerlerine bilinen değerleri koyar. Tek geçişte çalışır; yazılan
/// değerin içindeki yer tutucu yeniden doldurulmaz.
fn fill(text: &str, values: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else {
            break;
        };
        let end = start + len + 2;
        out += &rest[..start];
        match values.get(&rest[start + 2..end - 2]) {
            Some(value) => out += value,
            None => out += &rest[start..end],
        }
        rest = &rest[end..];
    }
    out + rest
}
