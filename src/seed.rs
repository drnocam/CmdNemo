//! İlk kurulumda eklenen kartlar: yerleşik tanımların kalıpları ve `commands.json`
//! içindeki düz ve zincir komutlar. Kartlar programa göre gruplanır.

use std::collections::BTreeMap;

use cmd_builder_core::{Chain, CommandSpec, Source, Text, builtin_specs};
use serde::Deserialize;

use crate::{
    cards::Template,
    db::{SavedCommand, join_tags},
};

/// Veritabanı şemasının ve hazır kartların sürümü; biri değişince artırılır.
pub const VERSION: i64 = 6;

#[derive(Deserialize)]
struct Seed {
    /// Türkçe etiket -> öbür dillerdeki adı.
    tags: BTreeMap<String, String>,
    /// Düz ve zincir komutlardaki alan adı -> öbür dillerdeki adı.
    fields: BTreeMap<String, String>,
    cards: Vec<SeedCard>,
}

/// Aynı adlı yerleşik tanım varsa kart ona bağlanır ve önce onun kalıplarını alır.
#[derive(Deserialize)]
struct SeedCard {
    program: String,
    tags: Vec<String>,
    /// Tanımlı programda boştur; açıklama tanımdan gelir.
    #[serde(default)]
    help: Text,
    #[serde(default)]
    favorite: bool,
    #[serde(default)]
    templates: Vec<SeedTemplate>,
}

#[derive(Deserialize)]
struct SeedTemplate {
    name: Text,
    help: Text,
    #[serde(default)]
    command: String,
    /// Doluysa komut zincirden üretilir.
    chain: Option<Chain>,
}

impl Seed {
    fn read() -> Self {
        serde_json::from_str(include_str!("commands.json")).expect("hazır komutlar geçerli olmalı")
    }

    fn tag(&self, name: &str, lang: &str) -> String {
        match self.tags.get(name) {
            Some(translated) if lang != "tr" => translated.clone(),
            _ => name.to_string(),
        }
    }

    /// Komuttaki `{{ad}}` alanlarını dile çevirir.
    fn fields(&self, command: &str, lang: &str) -> String {
        if lang == "tr" {
            return command.to_string();
        }
        self.fields
            .iter()
            .fold(command.to_string(), |text, (from, to)| {
                text.replace(&format!("{{{{{from}}}}}"), &format!("{{{{{to}}}}}"))
            })
    }

    fn template(&self, template: &SeedTemplate, lang: &str) -> Template {
        let (command, source) = match &template.chain {
            Some(chain) => {
                let source = Source::Chain {
                    chain: chain.clone(),
                };
                let source = Source::from_json(&self.fields(&source.to_json(), lang));
                let command = match &source {
                    Source::Chain { chain } => chain.build(&[]),
                    _ => String::new(),
                };
                (command, source)
            }
            None => (self.fields(&template.command, lang), Source::Plain),
        };
        Template {
            title: template.name.get(lang).into(),
            description: template.help.get(lang).into(),
            command,
            source,
            ..Default::default()
        }
    }
}

/// Yerleşik tanımın Türkçe kategorisinin verilen dildeki adı.
pub fn tag(name: &str, lang: &str) -> String {
    Seed::read().tag(name, lang)
}

pub fn cards(lang: &str) -> Vec<(SavedCommand, Vec<Template>)> {
    let seed = Seed::read();
    let specs = builtin_specs();
    seed.cards
        .iter()
        .map(|card| {
            let spec = specs.iter().find(|spec| spec.id == card.program);
            let mut templates = spec.map_or_else(Vec::new, |spec| spec_templates(spec, lang));
            templates.extend(card.templates.iter().map(|t| seed.template(t, lang)));
            let tags: Vec<String> = card.tags.iter().map(|name| seed.tag(name, lang)).collect();
            let saved = SavedCommand {
                title: card.program.clone(),
                description: spec.map_or(&card.help, |spec| &spec.help).get(lang).into(),
                category: join_tags(&tags.join(",")),
                favorite: card.favorite,
                spec: spec.map(|spec| spec.id.clone()).unwrap_or_default(),
                ..Default::default()
            };
            (saved, templates)
        })
        .collect()
}

fn spec_templates(spec: &CommandSpec, lang: &str) -> Vec<Template> {
    spec.templates
        .iter()
        .map(|template| {
            let state = spec.template_state(template);
            Template {
                title: template.name.get(lang).into(),
                description: template.help.get(lang).into(),
                command: spec.build(&state),
                source: Source::Param {
                    spec: spec.id.clone(),
                    state,
                },
                ..Default::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn seeds_are_complete_in_every_language() {
        let seed = Seed::read();
        for lang in ["tr", "en"] {
            let cards = cards(lang);
            let mut titles = HashSet::new();
            for (card, templates) in &cards {
                assert!(titles.insert(&card.title), "{}: yinelenen kart", card.title);
                assert!(!card.description.is_empty(), "{}", card.title);
                assert!(!card.category.is_empty(), "{}", card.title);
                assert!(!templates.is_empty(), "{}", card.title);
                let mut commands = HashSet::new();
                for template in templates {
                    assert!(!template.title.is_empty(), "{}", template.command);
                    assert!(!template.description.is_empty(), "{}", template.command);
                    assert!(commands.insert(&template.command), "{}", template.command);
                }
            }
            // Kartı olmayan yerleşik tanım ilk kurulumda görünmezdi.
            for spec in builtin_specs() {
                assert!(titles.contains(&spec.id), "{}: kartı yok", spec.id);
                assert!(seed.tags.contains_key(&spec.category), "{}", spec.category);
            }
        }
        for card in &seed.cards {
            for tag in &card.tags {
                assert!(seed.tags.contains_key(tag), "{tag}: çevirisi yok");
            }
            for template in &card.templates {
                let command = seed.template(template, "tr").command;
                for name in crate::template::names(&command) {
                    assert!(seed.fields.contains_key(&name), "{name}: çevirisi yok");
                }
            }
        }
    }

    #[test]
    fn fields_are_translated_only_outside_turkish() {
        let find = |lang: &str| {
            let cards = cards(lang);
            let (_, templates) = cards.iter().find(|(card, _)| card.title == "ps").unwrap();
            templates[0].clone()
        };
        assert_eq!(find("tr").command, "ps aux | grep {{ad}}");
        assert_eq!(find("en").command, "ps aux | grep {{name}}");
        assert!(matches!(find("en").source, Source::Chain { .. }));
    }
}
