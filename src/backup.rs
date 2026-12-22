//! Yedek dosyası: kartlar, tanımlar ve kategoriler; istenirse oturumlar, geçmiş ve
//! ayarlar da. Şema ayrıntısı taşımadığı için başka sürümde ve başka bilgisayarda da açılır.
//!
//! Dosya (`.cnemo`): imza, sürüm, parolalı mı, gövdenin SHA-256 özeti, gövde. Gövde
//! zstd ile sıkıştırılmış CBOR'dur; parolalıysa tuz ve şifreli hâli yazılır.

use std::{
    fs,
    io::{Read as _, Write as _},
    path::Path,
};

use anyhow::{Context as _, Result, bail, ensure};
use cmd_builder_core::{CommandSpec, Source, State};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{
    cards::{CardDetail, CardRun, Template},
    chats::Chat,
    crypto,
    db::{HistoryEntry, SavedCommand, SessionRow, TerminalRow},
    i18n::tr,
    notes::Note,
    vault::Sealed,
};

/// Dosya uzantısı, noktasız.
pub const EXTENSION: &str = "cnemo";
const MAGIC: &[u8; 8] = b"CNEMO\0\r\n";
const VERSION: u8 = 1;
/// İmza, sürüm, parola işareti ve özet.
const HEADER: usize = MAGIC.len() + 2 + 32;
/// Yanlışlıkla seçilen dev bir dosya belleği doldurmasın.
const MAX_SIZE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Backup {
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
    /// Yoksa (eski sürüm yedeği) mevcut sohbetlere dokunulmaz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chats: Option<Vec<Chat>>,
    /// Şifre kasası, kendi parolasıyla şifreli. Yoksa mevcut kasaya dokunulmaz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<Sealed>,
}

/// Okunmuş dosya. Parolalıysa içeriği [`Locked::open`] ile çözülür.
pub enum File {
    Open(Box<Backup>),
    Locked(Locked),
}

#[derive(Clone)]
pub struct Locked {
    header: [u8; 2],
    body: Vec<u8>,
}

fn is_plain(source: &Source) -> bool {
    *source == Source::Plain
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

    pub fn read(path: &Path) -> Result<File> {
        let mut bytes = Vec::new();
        let file = fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), tr!("backup.not_a_backup"));
        file.take(MAX_SIZE + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_SIZE, tr!("backup.not_a_backup"));
        Self::parse(&bytes)
    }

    fn parse(bytes: &[u8]) -> Result<File> {
        ensure!(bytes.starts_with(MAGIC), tr!("backup.not_a_backup"));
        // Önce sürüme bakılır: yeni sürümün yedeği "bozuk" diye gösterilmesin.
        let version = bytes.get(MAGIC.len()).copied().unwrap_or(0);
        ensure!(version <= VERSION, tr!("backup.too_new"));
        let Some((header, body)) = bytes.split_first_chunk::<HEADER>() else {
            bail!(tr!("backup.broken"));
        };
        let locked = header[MAGIC.len() + 1];
        let sum = &header[MAGIC.len() + 2..];
        ensure!(
            locked <= 1 && Sha256::digest(body).as_slice() == sum,
            tr!("backup.broken")
        );
        if locked == 1 {
            return Ok(File::Locked(Locked {
                header: [version, locked],
                body: body.to_vec(),
            }));
        }
        Ok(File::Open(Box::new(Self::unpack(body)?)))
    }

    fn unpack(body: &[u8]) -> Result<Self> {
        let mut plain = Vec::new();
        // Küçük dosya açılınca belleği doldurmasın.
        zstd::Decoder::new(body)
            .and_then(|decoder| decoder.take(MAX_SIZE + 1).read_to_end(&mut plain))
            .context(tr!("backup.broken"))?;
        ensure!(plain.len() as u64 <= MAX_SIZE, tr!("backup.broken"));
        let backup: Self = ciborium::from_reader(&plain[..]).context(tr!("backup.broken"))?;
        for spec in &backup.specs {
            CommandSpec::parse(&spec.to_json())
                .map_err(anyhow::Error::msg)
                .context(tr!("backup.broken"))?;
        }
        Ok(backup)
    }

    /// Yarıda kesilirse eski dosya bozulmaz. Dosyayı yalnız kullanıcı okuyabilir.
    /// Parola türetmek yavaş olduğundan arayüz iş parçacığında çağrılmaz.
    pub fn write(&self, path: &Path, password: Option<&str>) -> Result<()> {
        let bytes = self.to_bytes(password)?;
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    fn to_bytes(&self, password: Option<&str>) -> Result<Vec<u8>> {
        let mut plain = Vec::new();
        ciborium::into_writer(self, &mut plain)?;
        // Okurken reddedilecek dosya hiç yazılmasın.
        ensure!(plain.len() as u64 <= MAX_SIZE, tr!("backup.too_big"));
        let mut body = zstd::encode_all(&plain[..], 19)?;
        let header = [VERSION, password.is_some() as u8];
        if let Some(password) = password {
            let salt: [u8; crypto::SALT] = crypto::random()?;
            let key = crypto::derive(password, &salt)?;
            body = [&salt[..], &crypto::seal(&key, &header, &body)?].concat();
        }
        let sum = Sha256::digest(&body);
        Ok([&MAGIC[..], &header, sum.as_slice(), &body].concat())
    }
}

impl Locked {
    /// Parola yanlışsa `None`. Yavaştır; arayüz iş parçacığında çağrılmaz.
    pub fn open(&self, password: &str) -> Result<Option<Backup>> {
        let Some((salt, sealed)) = self.body.split_first_chunk::<{ crypto::SALT }>() else {
            bail!(tr!("backup.broken"));
        };
        let key = crypto::derive(password, salt)?;
        match crypto::open(&key, &self.header, sealed) {
            Some(body) => Backup::unpack(&body).map(Some),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, seed};

    fn read(path: &Path) -> Result<Backup> {
        match Backup::read(path)? {
            File::Open(backup) => Ok(*backup),
            File::Locked(_) => bail!("parolalı"),
        }
    }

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
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("backups");
            // JSON okunabilir kaynaktır; program yalnız .cnemo dosyasını açar.
            let json = dir.join(format!("commands-{lang}.json"));
            let packed = dir.join(format!("commands-{lang}.{EXTENSION}"));
            let same = |found: Option<Backup>| found.as_ref() == Some(&backup);
            let json_is_current = || {
                let text = fs::read_to_string(&json).unwrap_or_default();
                same(serde_json::from_str(&text).ok())
            };
            let packed_is_current = || same(read(&packed).ok());
            if std::env::var_os("UPDATE_BACKUPS").is_some() {
                if !json_is_current() {
                    let text = serde_json::to_string_pretty(&backup).unwrap() + "\n";
                    fs::write(&json, text).unwrap();
                }
                if !packed_is_current() {
                    fs::write(&packed, backup.to_bytes(None).unwrap()).unwrap();
                }
            }
            assert!(
                json_is_current() && packed_is_current(),
                "{lang}: yedek eski, UPDATE_BACKUPS=1 ile yenile"
            );
        }
    }

    #[test]
    fn foreign_broken_and_newer_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.cnemo");
        let good = Backup::default().to_bytes(None).unwrap();
        let mut newer = good.clone();
        newer[MAGIC.len()] = VERSION + 1;
        let mut broken = good.clone();
        *broken.last_mut().unwrap() ^= 1;
        let short = good[..good.len() - 1].to_vec();
        let json = br#"{"format":"cmdnemo-backup","version":1}"#.to_vec();
        for bad in [
            Vec::new(),
            json,
            b"SQLite format 3\0\xff\xfe".to_vec(),
            MAGIC.to_vec(),
            newer,
            broken,
            short,
        ] {
            fs::write(&path, bad).unwrap();
            assert!(Backup::read(&path).is_err());
        }
        assert!(Backup::read(dir.path()).is_err());
        fs::write(&path, good).unwrap();
        assert!(read(&path).unwrap() == Backup::default());
    }

    #[test]
    fn a_password_hides_the_contents() {
        let backup = Backup {
            categories: vec!["gizli kategori".into()],
            ..Default::default()
        };
        let bytes = backup.to_bytes(Some("parola")).unwrap();
        let File::Locked(locked) = Backup::parse(&bytes).unwrap() else {
            panic!("parola sorulmalı");
        };
        assert!(locked.open("yanlış").unwrap().is_none());
        assert!(locked.open("parola").unwrap() == Some(backup));
    }
}
