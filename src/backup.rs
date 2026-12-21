//! Yedek dosyası: kartlar, tanımlar ve kategoriler; istenirse oturumlar, geçmiş ve
//! ayarlar da. Biçim düz JSON'dur; kimlik ve şema ayrıntısı taşımadığı için başka
//! sürümde ve başka bilgisayarda da açılır.

use std::{
    fs::File,
    io::{Read as _, Write as _},
    path::Path,
};

use anyhow::{Context as _, Result, bail, ensure};
use cmd_builder_core::{CommandSpec, Source, State};
use serde::{Deserialize, Serialize};

use crate::{
    cards::{CardDetail, CardRun, Template},
    db::{HistoryEntry, SavedCommand, SessionRow, TerminalRow},
    i18n::tr,
    notes::Note,
};

const FORMAT: &str = "cmdnemo-backup";
const VERSION: u32 = 1;
/// Yanlışlıkla seçilen dev bir dosya belleği doldurmasın.
const MAX_SIZE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Backup {
    pub format: String,
    pub version: u32,
    /// Kullanıcının kategorileri, kendi sırasıyla.
    #[serde(default)]
    pub categories: Vec<String>,
    /// Veritabanındaki tanımlar; değiştirilmemiş yerleşikler yazılmaz.
    #[serde(default)]
    pub specs: Vec<CommandSpec>,
    #[serde(default)]
    pub cards: Vec<Card>,
    /// Yalnız tam yedekte vardır; kişisel bilgi içerir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<Personal>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub title: String,
    pub description: String,
    pub tags: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub spec: String,
    pub templates: Vec<CardTemplate>,
    /// Kişisel kullanım; yalnız tam yedekte vardır.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardTemplate {
    pub title: String,
    pub description: String,
    pub command: String,
    #[serde(skip_serializing_if = "is_plain")]
    pub source: Source,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub count: i64,
    pub last_used: i64,
    /// Oluşturucunun son durumu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    pub runs: Vec<CardRun>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Personal {
    pub settings: Vec<(String, String)>,
    pub sessions: Vec<SessionRow>,
    pub terminals: Vec<TerminalRow>,
    pub history: Vec<HistoryEntry>,
    /// Oturum kimliği ve o oturumun geçmiş kaydı.
    pub session_history: Vec<(i64, HistoryEntry)>,
    /// Yoksa (eski sürüm yedeği) mevcut notlara dokunulmaz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Vec<Note>>,
}

fn is_plain(source: &Source) -> bool {
    *source == Source::Plain
}

impl Default for Backup {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            categories: Vec::new(),
            specs: Vec::new(),
            cards: Vec::new(),
            personal: None,
        }
    }
}

impl Card {
    /// `usage` yoksa kullanım sayısı, son durum ve çalıştırılan komutlar yazılmaz.
    pub fn new(detail: CardDetail, usage: bool) -> Self {
        let card = detail.card;
        Self {
            title: card.title,
            description: card.description,
            tags: card.category,
            favorite: card.favorite,
            spec: card.spec,
            templates: detail
                .templates
                .into_iter()
                .map(|template| CardTemplate {
                    title: template.title,
                    description: template.description,
                    command: template.command,
                    source: template.source,
                })
                .collect(),
            usage: usage.then(|| Usage {
                count: card.use_count,
                last_used: card.last_used,
                state: serde_json::from_str(&card.state).ok(),
                runs: detail.runs,
            }),
        }
    }

    /// Kimliksiz kart; veritabanına yeni kayıt olarak eklenir.
    pub fn detail(&self) -> CardDetail {
        let usage = self.usage.clone().unwrap_or_default();
        CardDetail {
            card: SavedCommand {
                title: self.title.clone(),
                description: self.description.clone(),
                category: self.tags.clone(),
                favorite: self.favorite,
                use_count: usage.count,
                last_used: usage.last_used,
                spec: self.spec.clone(),
                state: usage
                    .state
                    .and_then(|state| serde_json::to_string(&state).ok())
                    .unwrap_or_default(),
                ..Default::default()
            },
            templates: self
                .templates
                .iter()
                .map(|template| Template {
                    title: template.title.clone(),
                    description: template.description.clone(),
                    command: template.command.clone(),
                    source: template.source.clone(),
                    ..Default::default()
                })
                .collect(),
            runs: usage.runs,
        }
    }
}

impl Backup {
    pub fn command_count(&self) -> usize {
        self.cards.iter().map(|card| card.templates.len()).sum()
    }

    fn parse(text: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Header {
            format: String,
            version: u32,
        }
        // Önce başlığa bakılır: yeni sürümün yedeği "bozuk" diye gösterilmesin.
        match serde_json::from_str::<Header>(text) {
            Ok(header) if header.format == FORMAT => {
                ensure!(header.version <= VERSION, tr!("backup.too_new"));
            }
            _ => bail!(tr!("backup.not_a_backup")),
        }
        let backup: Self = serde_json::from_str(text).context(tr!("backup.broken"))?;
        for spec in &backup.specs {
            CommandSpec::parse(&spec.to_json())
                .map_err(anyhow::Error::msg)
                .context(tr!("backup.broken"))?;
        }
        Ok(backup)
    }

    pub fn read(path: &Path) -> Result<Self> {
        let mut text = String::new();
        let file = File::open(path)?;
        ensure!(file.metadata()?.is_file(), tr!("backup.not_a_backup"));
        let size = file.take(MAX_SIZE + 1).read_to_string(&mut text);
        // UTF-8 olmayan dosya da (ör. .db) yedek değildir.
        match size {
            Ok(size) if size as u64 <= MAX_SIZE => Self::parse(&text),
            Err(err) if err.kind() != std::io::ErrorKind::InvalidData => Err(err.into()),
            _ => bail!(tr!("backup.not_a_backup")),
        }
    }

    /// Yarıda kesilirse eski dosya bozulmaz. Dosyayı yalnız kullanıcı okuyabilir.
    pub fn write(&self, path: &Path) -> Result<()> {
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(self.to_json()?.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, seed};

    /// `backups/` altındaki başlangıç yedekleri programdaki hazır komutlarla aynı kalsın.
    /// Komutlar değişince: `UPDATE_BACKUPS=1 cargo test starter_backups`
    #[test]
    fn starter_backups_match_the_seeds() {
        for lang in ["tr", "en"] {
            let mut backup = Backup::default();
            for (card, templates) in seed::cards(lang) {
                let first = db::tags(&card.category).first().map(|tag| tag.to_string());
                if let Some(name) = first.filter(|name| !backup.categories.contains(name)) {
                    backup.categories.push(name);
                }
                let detail = CardDetail {
                    card,
                    templates,
                    runs: Vec::new(),
                };
                backup.cards.push(Card::new(detail, false));
            }
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("backups")
                .join(format!("commands-{lang}.json"));
            if std::env::var_os("UPDATE_BACKUPS").is_some() {
                std::fs::write(&path, backup.to_json().unwrap()).unwrap();
            }
            assert!(
                Backup::read(&path).unwrap() == backup,
                "{lang}: yedek eski, UPDATE_BACKUPS=1 ile yenile"
            );
        }
    }

    #[test]
    fn foreign_and_newer_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.json");
        for bad in [
            &b"{}"[..],
            b"[1]",
            b"SQLite format 3\0\xff\xfe",
            br#"{"format":"cmdnemo-backup","version":99}"#,
            br#"{"format":"cmdnemo-backup","version":1,"cards":[{"title":5}]}"#,
            br#"{"format":"cmdnemo-backup","version":1,"specs":[{"id":""}]}"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(Backup::read(&path).is_err());
        }
        assert!(Backup::read(dir.path()).is_err());
    }
}
