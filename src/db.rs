//! Kalıcı katman: Turso (SQLite uyumlu) veritabanı.
//!
//! Arayüz bellekteki modeli kullanır. Yazmalar sırası korunarak tek bir iş
//! parçacığında uygulanır, böylece disk beklemesi arayüzü dondurmaz. Komut ve
//! geçmiş listeleri bellekte tutulmaz; aramalar aynı kuyrukta sorgu olarak çalışır.
//!
//! Sık yapılan küçük yazmalar (geçmiş, sayaç, sıra, durum) tek bir işlemde toplanır
//! ve en geç [`BATCH_INTERVAL`] sonra diske yazılır. Okumalar aynı bağlantıdan
//! yapıldığı için bekleyen yazmaları da görür.

use std::{
    collections::HashMap,
    fmt::Display,
    future::Future,
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use cmd_builder_core::{CommandSpec, Source};
use futures_lite::future::block_on;
use serde::{Deserialize, Serialize};
use turso::{Connection, Database, IntoParams, Row, Value, params};

use crate::{
    backup::{self, Backup, Card, Personal},
    cards::{CardDetail, CardRun, RUN_LIMIT, Template},
    chats::Chat,
    fuzzy,
    i18n::tr,
    instance,
    notes::{Note, NoteKind, TodoItem},
    seed,
    vault::{Lock, Sealed, SecretRow},
};

/// Ertelenmiş yazmaların diske en geç yazılma aralığı.
pub const BATCH_INTERVAL: Duration = Duration::from_secs(5);

/// Geçmişte tutulan en fazla (benzersiz) komut sayısı, genel ve oturum başına;
/// kullanıcı [`HISTORY_LIMIT_KEY`] ayarıyla değiştirebilir.
pub const HISTORY_LIMIT: usize = 1000;
pub const HISTORY_LIMIT_KEY: &str = "history_limit";
/// Boş sorguda gösterilen en çok kullanılan kayıt sayısı.
pub const TOP_LIMIT: usize = 20;
/// Not arşivinin bir sayfasındaki not sayısı.
pub const ARCHIVE_PAGE: usize = 10;
/// Bulanık aramada dönen en fazla sonuç.
pub const SEARCH_LIMIT: usize = 100;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedCommand {
    pub id: i64,
    pub title: String,
    pub command: String,
    pub description: String,
    /// Virgülle ayrılmış etiketler, bkz. [`tags`].
    pub category: String,
    pub favorite: bool,
    pub use_count: i64,
    /// Unix zamanı (ms); hiç kullanılmadıysa 0.
    pub last_used: i64,
    /// Kartın parametrik tanımının kimliği; yoksa boş.
    pub spec: String,
    /// Oluşturucunun son durumu (`State`, JSON); yoksa boş.
    pub state: String,
}

/// Virgülle ayrılmış metindeki etiketler; boşlar ve yinelenenler atılır.
pub fn tags(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for tag in text.split(',').map(str::trim) {
        if !tag.is_empty() && !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

/// Etiketlerin veritabanındaki biçimi; süzgeç bu ayraca dayanır.
pub fn join_tags(text: &str) -> String {
    tags(text).join(", ")
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub command: String,
    /// Unix zamanı (ms).
    pub last_used: i64,
    pub use_count: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRow {
    pub id: i64,
    pub name: String,
    pub position: i64,
    /// Döşeme düzeni, bkz. layout.rs
    pub layout: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TerminalRow {
    pub id: i64,
    pub session_id: i64,
    /// Boşsa ad kendiliğinden belirlenir.
    pub name: String,
    pub cwd: String,
    pub last_command: String,
    pub position: i64,
}

/// Açılışta bellekte tutulan küçük özet; kart ve geçmiş listeleri yoktur.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// Alfabetik etiketler ve taşıyan kart sayısı. Çok etiketli kart her birinde sayılır.
    pub categories: Vec<(String, usize)>,
    /// Kullanıcının kategorileri, kendi sırasıyla.
    pub category_names: Vec<String>,
    /// Veritabanındaki tanımlar; yerleşikler dahil değil. Bozuk kayıtlar atlanır.
    pub specs: Vec<CommandSpec>,
    pub settings: Vec<(String, String)>,
    /// Position, id sıralı.
    pub sessions: Vec<SessionRow>,
    /// Position, id sıralı.
    pub terminals: Vec<TerminalRow>,
    /// Arşivde olmayan notlar; sıralamayı arayüz yapar.
    pub notes: Vec<Note>,
    /// Arşiv dahil en büyük not kimliği; not yoksa 0.
    pub last_note: i64,
    /// Yapay zekâ sohbetleri, kimlik sıralı.
    pub chats: Vec<Chat>,
    /// Şifre kasası; parola belirlenmediyse yok.
    pub vault: Option<Sealed>,
}

/// Veritabanının ve yanındaki kopyaların diskte kapladığı yer (bayt).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// Veritabanı ve günlük dosyası.
    pub database: u64,
    /// Programın kendiliğinden aldığı eski kopyalar.
    pub copies: Vec<PathBuf>,
    pub copies_size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SavedFilter {
    All,
    Favorites,
    Category(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Scope {
    Saved(SavedFilter),
    History {
        session: Option<i64>,
        since: i64,
        min_uses: i64,
        /// En son kullanılan önce; değilse en çok kullanılan önce.
        recent: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Search {
    pub query: String,
    pub scope: Scope,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hit {
    /// Kayıtlı komutun kimliği; yalnız geçmişte olan komutta `None`.
    pub id: Option<i64>,
    pub title: String,
    pub command: String,
    pub description: String,
    pub category: String,
    pub favorite: bool,
    pub use_count: i64,
    pub last_used: i64,
    /// Kartın parametrik tanımı; yoksa boş.
    pub spec: String,
    /// Kartın son çalıştırdığı komut. Doluysa `command` da budur; yoksa `command` ilk şablondur.
    pub last_run: Option<String>,
    /// Alan başına eşleşen karakterler. Kayıtlı: başlık, komut, etiketler, açıklama. Geçmiş: komut.
    pub positions: Vec<Vec<u32>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchResult {
    pub hits: Vec<Hit>,
    /// Süzgece ve sorguya uyan toplam
    pub matching: usize,
    /// Kapsamdaki toplam (süzgeç ve sorgu yok sayılır)
    pub total: usize,
}

/// Not arşivinin bir sayfası; son arşivlenen önce.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArchivePage {
    pub notes: Vec<Note>,
    /// 1'den başlar; istenen sayfa artık yoksa son sayfa.
    pub page: usize,
    /// Sorguya uyan bütün notların sayısı.
    pub matching: usize,
}

impl ArchivePage {
    pub fn pages(&self) -> usize {
        self.matching.div_ceil(ARCHIVE_PAGE).max(1)
    }
}

/// Silinen geçmiş kaydı; geri almak için saklanır.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeletedHistory {
    pub global: Option<HistoryEntry>,
    pub sessions: Vec<(i64, HistoryEntry)>,
}

/// Geri yüklemenin sonucu.
#[derive(Debug)]
pub struct Restored {
    /// Eklenen kalıp sayısı.
    pub added: usize,
    /// Arayüzün bellekte tuttuğu özetin yeni hâli.
    pub snapshot: Snapshot,
}

#[derive(Debug)]
pub enum RestoreMode {
    /// Yalnız komutlar; eksikler eklenir, var olan hiçbir kayda dokunulmaz.
    Merge,
    /// Yedekte ne varsa eskisinin yerine geçer. Önce şu anki her şey bu dosyaya yedeklenir.
    Replace(PathBuf),
}

#[derive(Debug)]
pub enum Op {
    /// `true` ise oturumlar, geçmiş ve ayarlar da yedeğe girer.
    Export(bool, async_channel::Sender<Result<Backup>>),
    /// Kişisel kayıtlar da değişirse kuyruk kapanır ve sonraki yazmalar yok sayılır:
    /// ekrandaki eski oturumlar yenilerin üzerine yazılmasın. Program yeniden başlatılmalı.
    Restore(
        Box<Backup>,
        RestoreMode,
        async_channel::Sender<Result<Restored>>,
    ),
    /// Kimliği 0 olan kart yenidir; kimliği yanıtlanır. Şablonlar verilen sırayla eklenir.
    PutCard(SavedCommand, Vec<Template>, async_channel::Sender<i64>),
    /// Kartı şablonları ve son komutlarıyla siler; geri almak için yedeğini yanıtlar.
    DeleteCard(i64, async_channel::Sender<CardDetail>),
    /// Silinen kartı aynı kimlik ve sırayla geri koyar.
    RestoreCard(CardDetail),
    LoadCard(i64, async_channel::Sender<Option<CardDetail>>),
    /// Kimliği 0 olan şablon kartın en üstüne eklenir; kimliği yanıtlanır.
    PutTemplate(Template, async_channel::Sender<i64>),
    DeleteTemplate(i64),
    /// Şablonların üstten alta yeni sırası.
    OrderTemplates(Vec<i64>),
    RecordRun(i64, CardRun),
    ClearRuns(i64),
    /// Kartın oluşturucu durumu (JSON).
    PutState(i64, String),
    /// Tanım kimliği ve tanımın JSON'u; aynı kimlikli olanın yerine geçer.
    PutSpec(String, String),
    DeleteSpec(String),
    SetCategories(Vec<String>),
    ToggleFavorite(i64),
    /// Kimlik ve kullanım zamanı (ms).
    MarkUsed(i64, i64),
    Record {
        session: Option<i64>,
        command: String,
        time: i64,
    },
    DeleteHistory(String, async_channel::Sender<DeletedHistory>),
    RestoreHistory(DeletedHistory),
    /// Oturum yoksa genel geçmiş, varsa yalnız o oturumun geçmişi.
    ClearHistory(Option<i64>),
    /// Bu andan (ms) önce kullanılan komutları, verilmezse hepsini, ortak geçmişten ve
    /// bütün oturumlardan siler, sonra dosyayı küçültür. Silinen kayıt sayısını yanıtlar.
    CleanHistory(Option<i64>, async_channel::Sender<Result<usize>>),
    PutLock(Lock),
    PutSecret(SecretRow),
    DeleteSecret(i64),
    /// Kasayı parolası ve bütün kayıtlarıyla siler.
    ResetVault,
    /// Zaten olanlara dokunmadan ekler; eklenen sayıyı yanıtlar.
    ImportHistory(Vec<HistoryEntry>, async_channel::Sender<usize>),
    SetSetting(String, String),
    PutSession(SessionRow),
    DeleteSession(i64),
    PutTerminal(TerminalRow),
    DeleteTerminal(i64),
    /// Kimlik 0 olan not yenidir; arayüz kimliği kendisi verir.
    PutNote(Note),
    DeleteNote(i64),
    /// Aynı kimlikli sohbetin yerine geçer; kimliği arayüz verir.
    PutChat(Chat),
    DeleteChat(i64),
    /// Arşivde arama (boşsa hepsi) ve 1'den başlayan sayfa.
    ArchivedNotes(String, usize, async_channel::Sender<ArchivePage>),
    Search(Search, async_channel::Sender<SearchResult>),
    Categories(async_channel::Sender<Vec<(String, usize)>>),
}

impl Op {
    /// Toplu işleme giren, gecikmeli yazılan işlemler.
    fn is_deferred(&self) -> bool {
        matches!(
            self,
            Op::Record { .. }
                | Op::MarkUsed(..)
                | Op::RecordRun(..)
                | Op::OrderTemplates(_)
                | Op::PutState(..)
        )
    }

    /// Yalnız okuyan işlemler; açık toplu işlemi kapatmaz.
    fn is_read(&self) -> bool {
        matches!(
            self,
            Op::Search(..)
                | Op::Categories(_)
                | Op::LoadCard(..)
                | Op::ArchivedNotes(..)
                | Op::Export(..)
        )
    }
}

/// Yazma kuyruğu. Düşürüldüğünde bekleyen yazmalar bitene kadar bekler.
pub struct Store {
    tx: Option<mpsc::Sender<Op>>,
    worker: Option<JoinHandle<()>>,
}

impl Store {
    /// Veritabanını açar ve içeriğini yükler. `None` yolu bellekte çalışır.
    /// Yazma hataları `errors` kanalına metin olarak düşer.
    pub fn open(
        path: Option<&Path>,
        errors: async_channel::Sender<String>,
    ) -> Result<(Self, Snapshot)> {
        let (conn, snapshot) = block_on(async {
            let (mut db, mut conn) = connect(path).await?;
            if let Some(path) = path {
                let version = schema_version(&conn).await?;
                if (1..seed::VERSION).contains(&version) {
                    // Yedek, şemaya dokunulmadan ve bağlantı kapalıyken alınır.
                    drop(conn);
                    drop(db);
                    backup(path, version)?;
                    (db, conn) = connect(Some(path)).await?;
                }
            }
            migrate(&conn).await.context(tr!("error.schema"))?;
            let snapshot = load(&conn).await.context(tr!("error.load"))?;
            drop(db);
            anyhow::Ok((conn, snapshot))
        })?;

        let (tx, rx) = mpsc::channel::<Op>();
        let worker = std::thread::Builder::new()
            .name("db".into())
            .spawn(move || work(conn, rx, errors))?;
        Ok((
            Self {
                tx: Some(tx),
                worker: Some(worker),
            },
            snapshot,
        ))
    }

    pub fn send(&self, op: Op) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(op);
        }
    }

    /// Bekleyen yazmaları tamamlar; sonraki `send` çağrıları yok sayılır.
    pub fn flush(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Yazma iş parçacığı. Gecikmeli yazmalar açık bir işlemde toplanır; diğer yazmalar
/// önce işlemi kapatır. Okumalar işlemi kapatmaz, bekleyen yazmaları görür.
fn work(conn: Connection, rx: mpsc::Receiver<Op>, errors: async_channel::Sender<String>) {
    // Açık işlemin ne zaman COMMIT edileceği.
    let mut due: Option<Instant> = None;
    loop {
        let next = match due {
            Some(due) => rx.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(op) if op.is_deferred() => {
                if due.is_none() {
                    match block_on(conn.execute("BEGIN", ())) {
                        Ok(_) => due = Some(Instant::now() + BATCH_INTERVAL),
                        Err(err) => note(&errors, err),
                    }
                }
                if let Err(err) = block_on(apply(&conn, op)) {
                    note(&errors, err);
                }
            }
            Ok(op) => {
                if !op.is_read() && due.is_some() {
                    if let Err(err) = block_on(commit(&conn)) {
                        // İşlem açık kalır; bu yazma da ona katılır, COMMIT yeniden denenir.
                        note(&errors, err);
                        due = Some(Instant::now() + BATCH_INTERVAL);
                    } else {
                        due = None;
                    }
                }
                if let Op::Restore(backup, mode, reply) = op {
                    let restored = block_on(restore(&conn, &backup, &mode));
                    let closes = restored.is_ok()
                        && backup.personal.is_some()
                        && matches!(mode, RestoreMode::Replace(_));
                    let _ = reply.try_send(restored);
                    if closes {
                        break;
                    }
                    continue;
                }
                if let Err(err) = block_on(apply(&conn, op)) {
                    note(&errors, err);
                }
            }
            Err(RecvTimeoutError::Timeout) => match block_on(commit(&conn)) {
                Ok(()) => due = None,
                Err(err) => {
                    note(&errors, err);
                    due = Some(Instant::now() + BATCH_INTERVAL);
                }
            },
            Err(RecvTimeoutError::Disconnected) => {
                if due.is_some() {
                    // Kapanışta bir kez daha denenir.
                    if let Err(err) = block_on(commit(&conn)) {
                        note(&errors, err);
                        if let Err(err) = block_on(commit(&conn)) {
                            note(&errors, err);
                        }
                    }
                }
                // Günlük dosyası birikmesin; başka bağlantı tutuyorsa sonraki sefere kalır.
                let _ = block_on(shrink(&conn));
                break;
            }
        }
    }
}

fn note(errors: &async_channel::Sender<String>, err: impl Display) {
    let _ = errors.try_send(format!("{err:#}"));
}

async fn commit(conn: &Connection) -> Result<()> {
    conn.execute("COMMIT", ()).await?;
    Ok(())
}

/// Programın eski adıyla tutulmuş kayıtları ilk açılışta yeni klasöre kopyalar;
/// eski klasör olduğu gibi kalır. Kopyaladıysa `true` döner.
pub fn adopt_old(database: &Path) -> Result<bool> {
    if std::env::var_os(PATH_VARIABLE).is_some() {
        return Ok(false);
    }
    let Some(dir) = database.parent() else {
        return Ok(false);
    };
    let old = dir.with_file_name(instance::OLD_NAME);
    if dir.exists() || !old.join(FILE_NAME).exists() {
        return Ok(false);
    }
    // Yazılmakta olan veritabanının kopyası bozuk çıkabilir.
    if instance::old_version_running(&old.join(FILE_NAME)) {
        anyhow::bail!(tr!("app.old_running"));
    }
    copy_records(&old, dir).context(tr!("app.copy_failed"))?;
    Ok(true)
}

/// Veritabanını yan dosyalarıyla (ör. `-wal`) kopyalar. Yarıda kesilirse `to` oluşmaz.
fn copy_records(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    let partial = to.with_extension("partial");
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::DirBuilder::new().mode(0o700).create(&partial)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(FILE_NAME) && entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), partial.join(name))?;
        }
    }
    std::fs::rename(partial, to)
}

/// Geri yüklemeden önce alınan yedeğin adının başı.
pub const SAFETY_PREFIX: &str = "cmdnemo-before-restore-";
const PATH_VARIABLE: &str = "CMDNEMO_DB";
const FILE_NAME: &str = "commands.db";

pub fn default_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os(PATH_VARIABLE) {
        return Ok(path.into());
    }
    Ok(dirs::data_dir()
        .context(tr!("error.data_dir"))?
        .join("CmdNemo")
        .join(FILE_NAME))
}

async fn connect(path: Option<&Path>) -> Result<(Database, Connection)> {
    let path = match path {
        None => ":memory:".to_string(),
        Some(path) => {
            if let Some(dir) = path.parent().filter(|dir| !dir.exists()) {
                // Geçmiş hassas olabilir: klasörü yalnız kullanıcı okuyabilsin.
                use std::os::unix::fs::DirBuilderExt as _;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)
                    .with_context(|| tr!("error.create", path = dir.display()))?;
            }
            path.to_str().context(tr!("error.utf8_path"))?.to_string()
        }
    };
    let db = turso::Builder::new_local(&path).build().await?;
    let conn = db.connect()?;
    Ok((db, conn))
}

/// Şema sürümü; veritabanı boşsa ya da sürüm yazılmamışsa 0.
async fn schema_version(conn: &Connection) -> Result<i64> {
    let tables = scalar(
        conn,
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'settings'",
        (),
    )
    .await?;
    if tables == 0 {
        return Ok(0);
    }
    scalar(
        conn,
        "SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'schema'",
        (),
    )
    .await
}

/// Veritabanını yan dosyalarıyla (`commands.db-wal` gibi) `commands.db.v<sürüm>.bak`
/// adına kopyalar. Var olan yedeğin üzerine yazmaz; yedek alınamazsa hata döner.
fn backup(path: &Path, version: i64) -> Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let base = path.file_name().unwrap_or_default().to_string_lossy();
    let copy_all = || -> std::io::Result<()> {
        for side in ["", "-wal", "-shm"] {
            let source = dir.join(format!("{base}{side}"));
            let target = dir.join(format!("{base}.v{version}.bak{side}"));
            // Yan dosyalar olmayabilir, asıl dosya olmalı.
            if !target.exists() && (side.is_empty() || source.exists()) {
                std::fs::copy(source, target)?;
            }
        }
        Ok(())
    };
    copy_all().context(tr!("error.backup"))
}

async fn migrate(conn: &Connection) -> Result<()> {
    for sql in [
        "CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
        "CREATE TABLE IF NOT EXISTS history (
            command TEXT PRIMARY KEY,
            last_used INTEGER NOT NULL,
            use_count INTEGER NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS sessions (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            position INTEGER NOT NULL,
            layout TEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS session_terminals (
            id INTEGER PRIMARY KEY,
            session_id INTEGER NOT NULL,
            name TEXT NOT NULL,
            cwd TEXT NOT NULL,
            last_command TEXT NOT NULL,
            position INTEGER NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS session_history (
            session_id INTEGER NOT NULL,
            command TEXT NOT NULL,
            last_used INTEGER NOT NULL,
            use_count INTEGER NOT NULL,
            PRIMARY KEY (session_id, command)
        )",
        "CREATE TABLE IF NOT EXISTS notes (
            id INTEGER PRIMARY KEY,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            body TEXT NOT NULL,
            items TEXT NOT NULL,
            session_id INTEGER,
            updated INTEGER NOT NULL,
            archived INTEGER,
            sort_order INTEGER NOT NULL DEFAULT 0
        )",
        // Sorular ve yanıtlar JSON'dur, bkz. chats.rs
        "CREATE TABLE IF NOT EXISTS chats (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            messages TEXT NOT NULL,
            updated INTEGER NOT NULL
        )",
        // Tek satırdır; sütunlar için bkz. vault.rs
        "CREATE TABLE IF NOT EXISTS vault (
            id INTEGER PRIMARY KEY,
            salt BLOB NOT NULL,
            key BLOB NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS secrets (id INTEGER PRIMARY KEY, data BLOB NOT NULL)",
    ] {
        conn.execute(sql, ()).await?;
    }
    // Notlara sonradan eklenen sütunlar: 1.0.0'da arşiv, ardından elle sıralama.
    for (name, kind) in [
        ("archived", "INTEGER"),
        ("sort_order", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        let exists = "SELECT COUNT(*) FROM pragma_table_info('notes') WHERE name = ?1";
        if scalar(conn, exists, params![name]).await? == 0 {
            let sql = format!("ALTER TABLE notes ADD COLUMN {name} {kind}");
            conn.execute(sql, ()).await?;
        }
    }

    let schema = schema_version(conn).await?;
    // Yeni sürümden ya da bilinmeyen bir şemadan dokunulmaz.
    if schema >= seed::VERSION {
        return Ok(());
    }

    // Sürüm 4 ve öncesinin komutları taşınmaz; hazır kartlar ve kategoriler bir kez eklenir.
    atomically(conn, async {
        for sql in [
            "DROP TABLE IF EXISTS commands",
            "CREATE TABLE IF NOT EXISTS cards (
                id INTEGER PRIMARY KEY,
                title TEXT NOT NULL,
                description TEXT NOT NULL,
                category TEXT NOT NULL,
                favorite INTEGER NOT NULL,
                use_count INTEGER NOT NULL,
                last_used INTEGER NOT NULL,
                spec TEXT NOT NULL,
                state TEXT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS templates (
                id INTEGER PRIMARY KEY,
                card_id INTEGER NOT NULL,
                title TEXT NOT NULL,
                description TEXT NOT NULL,
                command TEXT NOT NULL,
                source TEXT NOT NULL,
                sort_order INTEGER NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS templates_card ON templates (card_id)",
            "CREATE INDEX IF NOT EXISTS templates_command ON templates (command)",
            "CREATE TABLE IF NOT EXISTS card_runs (
                card_id INTEGER NOT NULL,
                command TEXT NOT NULL,
                source TEXT NOT NULL,
                last_used INTEGER NOT NULL,
                copied INTEGER NOT NULL,
                PRIMARY KEY (card_id, command)
            )",
            "CREATE TABLE IF NOT EXISTS specs (
                id TEXT PRIMARY KEY,
                body TEXT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS categories (
                name TEXT PRIMARY KEY,
                sort_order INTEGER NOT NULL
            )",
        ] {
            conn.execute(sql, ()).await?;
        }

        add_seeds(conn).await?;
        put_setting(conn, "schema", &seed::VERSION.to_string()).await
    })
    .await
}

/// Hazır kartları ve ilk etiketlerini kategori olarak ekler. Tanımının kartı zaten
/// varsa kullanıcının düzenlediği kalıplara dokunulmaz, yalnız eksik düz ve zincir
/// komutlar sona eklenir.
async fn add_seeds(conn: &Connection) -> Result<()> {
    // Açılışta kullanıcının dili henüz uygulanmamıştır; seçtiyse kayıttan okunur.
    let chosen: Vec<String> = select(
        conn,
        "SELECT value FROM settings WHERE key = 'language' AND value <> ''",
        (),
        |row| row.get(0),
    )
    .await?;
    let lang = match chosen.into_iter().next() {
        Some(lang) => lang,
        None => rust_i18n::locale().to_string(),
    };
    for (card, templates) in seed::cards(&lang) {
        let existing = scalar(
            conn,
            "SELECT id FROM cards WHERE spec = ?1 AND spec <> '' ORDER BY id LIMIT 1",
            params![card.spec.as_str()],
        )
        .await?;
        if existing == 0 {
            insert_card(conn, &card, &templates).await?;
        } else {
            for template in templates {
                let known = scalar(
                    conn,
                    "SELECT COUNT(*) FROM templates WHERE card_id = ?1 AND command = ?2",
                    params![existing, template.command.as_str()],
                )
                .await?;
                if known == 0 && !matches!(template.source, Source::Param { .. }) {
                    let order = next_order(conn, existing).await?;
                    insert_template(conn, existing, &template, order).await?;
                }
            }
        }
        if let Some(name) = tags(&card.category).first() {
            conn.execute(
                "INSERT OR IGNORE INTO categories (name, sort_order)
                 VALUES (?1, (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM categories))",
                params![*name],
            )
            .await?;
        }
    }
    Ok(())
}

async fn load(conn: &Connection) -> Result<Snapshot> {
    Ok(Snapshot {
        categories: categories(conn).await?,
        category_names: select(
            conn,
            "SELECT name FROM categories ORDER BY sort_order, name",
            (),
            |row| row.get(0),
        )
        .await?,
        specs: stored_specs(conn).await?,
        settings: select(conn, "SELECT key, value FROM settings", (), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .await?,
        sessions: select(
            conn,
            "SELECT id, name, position, layout FROM sessions ORDER BY position, id",
            (),
            |row| {
                Ok(SessionRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    position: row.get(2)?,
                    layout: row.get(3)?,
                })
            },
        )
        .await?,
        terminals: select(
            conn,
            "SELECT id, session_id, name, cwd, last_command, position
             FROM session_terminals ORDER BY position, id",
            (),
            |row| {
                Ok(TerminalRow {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    name: row.get(2)?,
                    cwd: row.get(3)?,
                    last_command: row.get(4)?,
                    position: row.get(5)?,
                })
            },
        )
        .await?,
        notes: load_notes(conn, "WHERE archived IS NULL ORDER BY id", ()).await?,
        last_note: scalar(conn, "SELECT COALESCE(MAX(id), 0) FROM notes", ()).await?,
        chats: load_chats(conn).await?,
        vault: load_vault(conn).await?,
    })
}

async fn load_chats(conn: &Connection) -> Result<Vec<Chat>> {
    let sql = "SELECT id, title, messages, updated FROM chats ORDER BY id";
    select(conn, sql, (), |row| {
        let messages: String = row.get(2)?;
        Ok(Chat {
            id: row.get(0)?,
            title: row.get(1)?,
            // Bozuk kayıt açılışı engellemez; sohbet boş görünür.
            messages: serde_json::from_str(&messages).unwrap_or_default(),
            updated: row.get(3)?,
        })
    })
    .await
}

async fn load_vault(conn: &Connection) -> Result<Option<Sealed>> {
    let locks = select(
        conn,
        "SELECT salt, key FROM vault WHERE id = 1",
        (),
        |row| {
            Ok(Lock {
                salt: row.get(0)?,
                key: row.get(1)?,
            })
        },
    )
    .await?;
    let Some(lock) = locks.into_iter().next() else {
        return Ok(None);
    };
    let secrets = select(
        conn,
        "SELECT id, data FROM secrets ORDER BY id",
        (),
        |row| {
            Ok(SecretRow {
                id: row.get(0)?,
                data: row.get(1)?,
            })
        },
    )
    .await?;
    Ok(Some(Sealed { lock, secrets }))
}

async fn put_lock(conn: &Connection, lock: &Lock) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO vault (id, salt, key) VALUES (1, ?1, ?2)",
        params![lock.salt.clone(), lock.key.clone()],
    )
    .await?;
    Ok(())
}

async fn put_secret(conn: &Connection, row: &SecretRow) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO secrets (id, data) VALUES (?1, ?2)",
        params![row.id, row.data.clone()],
    )
    .await?;
    Ok(())
}

async fn reset_vault(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM secrets", ()).await?;
    conn.execute("DELETE FROM vault", ()).await?;
    Ok(())
}

const NOTE_COLUMNS: &str =
    "id, kind, title, body, items, session_id, updated, archived, sort_order";

/// `clause`: koşul ve sıralama.
async fn load_notes(conn: &Connection, clause: &str, args: impl IntoParams) -> Result<Vec<Note>> {
    let sql = format!("SELECT {NOTE_COLUMNS} FROM notes {clause}");
    select(conn, &sql, args, note_at).await
}

fn note_at(row: &Row) -> turso::Result<Note> {
    let items: String = row.get(4)?;
    Ok(Note {
        id: row.get(0)?,
        kind: match row.get::<String>(1)?.as_str() {
            "todo" => NoteKind::Todo,
            _ => NoteKind::Text,
        },
        title: row.get(2)?,
        body: row.get(3)?,
        // Bozuk madde listesi açılışı engellemez; liste boş görünür.
        items: serde_json::from_str::<Vec<TodoItem>>(&items).unwrap_or_default(),
        session: row.get(5)?,
        updated: row.get(6)?,
        archived: row.get(7)?,
        order: row.get(8)?,
    })
}

/// Arşivin istenen sayfası. Türkçe harf eşlemesi SQL'de olmadığından aramada satırlar
/// tek tek okunup süzülür; bellekte yalnız eşleşen kimlikler ve dönen sayfa tutulur.
async fn archived_notes(conn: &Connection, query: &str, page: usize) -> Result<ArchivePage> {
    const ORDER: &str = "ORDER BY archived DESC, id DESC";
    let start = |matching: usize| {
        let page = page.clamp(1, matching.div_ceil(ARCHIVE_PAGE).max(1));
        (page, (page - 1) * ARCHIVE_PAGE)
    };
    if query.trim().is_empty() {
        let count = "SELECT COUNT(*) FROM notes WHERE archived IS NOT NULL";
        let matching = scalar(conn, count, ()).await? as usize;
        let (page, offset) = start(matching);
        let clause =
            format!("WHERE archived IS NOT NULL {ORDER} LIMIT {ARCHIVE_PAGE} OFFSET {offset}");
        return Ok(ArchivePage {
            notes: load_notes(conn, &clause, ()).await?,
            page,
            matching,
        });
    }

    let sql = format!("SELECT {NOTE_COLUMNS} FROM notes WHERE archived IS NOT NULL {ORDER}");
    let mut rows = conn.query(sql, ()).await?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next().await? {
        let note = note_at(&row)?;
        if note.matches(query) {
            ids.push(note.id);
        }
    }
    let (page, offset) = start(ids.len());
    let mut notes = Vec::new();
    for id in ids.iter().skip(offset).take(ARCHIVE_PAGE) {
        notes.extend(load_notes(conn, "WHERE id = ?1", params![*id]).await?);
    }
    Ok(ArchivePage {
        notes,
        page,
        matching: ids.len(),
    })
}

async fn select<P: IntoParams, T>(
    conn: &Connection,
    sql: &str,
    args: P,
    map: impl Fn(&Row) -> turso::Result<T>,
) -> Result<Vec<T>> {
    let mut rows = conn.query(sql, args).await?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().await? {
        out.push(map(&row)?);
    }
    Ok(out)
}

/// Sorgunun ilk satırının ilk sütunu; sonuç yoksa 0.
async fn scalar(conn: &Connection, sql: impl AsRef<str>, args: impl IntoParams) -> Result<i64> {
    let mut rows = conn.query(sql, args).await?;
    Ok(match rows.next().await? {
        Some(row) => row.get(0)?,
        None => 0,
    })
}

/// Bloğu tek işlem olarak çalıştırır; hata olursa geri alır.
async fn atomically<T>(conn: &Connection, body: impl Future<Output = Result<T>>) -> Result<T> {
    conn.execute("BEGIN", ()).await?;
    match body.await {
        Ok(value) => {
            conn.execute("COMMIT", ()).await?;
            Ok(value)
        }
        Err(err) => {
            let _ = conn.execute("ROLLBACK", ()).await;
            Err(err)
        }
    }
}

async fn apply(conn: &Connection, op: Op) -> Result<()> {
    match op {
        Op::PutCard(card, templates, reply) => {
            let id = atomically(conn, put_card(conn, &card, &templates)).await?;
            let _ = reply.try_send(id);
        }
        Op::DeleteCard(id, reply) => {
            if let Some(detail) = atomically(conn, delete_card(conn, id)).await? {
                let _ = reply.try_send(detail);
            }
        }
        Op::RestoreCard(detail) => atomically(conn, restore_card(conn, &detail)).await?,
        Op::LoadCard(id, reply) => {
            let _ = reply.try_send(load_card(conn, id).await?);
        }
        Op::PutTemplate(template, reply) => {
            let id = put_template(conn, &template).await?;
            let _ = reply.try_send(id);
        }
        Op::DeleteTemplate(id) => {
            conn.execute("DELETE FROM templates WHERE id = ?1", params![id])
                .await?;
        }
        Op::OrderTemplates(ids) => {
            for (order, id) in ids.into_iter().enumerate() {
                conn.execute(
                    "UPDATE templates SET sort_order = ?2 WHERE id = ?1",
                    params![id, order as i64],
                )
                .await?;
            }
        }
        Op::RecordRun(card, run) => record_run(conn, card, &run).await?,
        Op::ClearRuns(card) => {
            conn.execute("DELETE FROM card_runs WHERE card_id = ?1", params![card])
                .await?;
        }
        Op::PutState(card, state) => {
            conn.execute(
                "UPDATE cards SET state = ?2 WHERE id = ?1",
                params![card, state.as_str()],
            )
            .await?;
        }
        Op::PutSpec(id, body) => {
            conn.execute(
                "INSERT OR REPLACE INTO specs (id, body) VALUES (?1, ?2)",
                params![id.as_str(), body.as_str()],
            )
            .await?;
        }
        Op::DeleteSpec(id) => {
            conn.execute("DELETE FROM specs WHERE id = ?1", params![id.as_str()])
                .await?;
        }
        Op::SetCategories(names) => atomically(conn, set_categories(conn, &names)).await?,
        Op::ToggleFavorite(id) => {
            conn.execute(
                "UPDATE cards SET favorite = 1 - favorite WHERE id = ?1",
                params![id],
            )
            .await?;
        }
        Op::MarkUsed(id, time) => {
            conn.execute(
                "UPDATE cards SET use_count = use_count + 1, last_used = ?2 WHERE id = ?1",
                params![id, time],
            )
            .await?;
        }
        Op::Record {
            session,
            command,
            time,
        } => record(conn, session, &command, time).await?,
        Op::DeleteHistory(command, reply) => {
            let deleted = delete_history(conn, &command).await?;
            let _ = reply.try_send(deleted);
        }
        Op::RestoreHistory(deleted) => restore_history(conn, &deleted).await?,
        Op::ClearHistory(None) => {
            conn.execute("DELETE FROM history", ()).await?;
        }
        Op::ClearHistory(Some(session)) => {
            conn.execute(
                "DELETE FROM session_history WHERE session_id = ?1",
                params![session],
            )
            .await?;
        }
        Op::CleanHistory(before, reply) => {
            let _ = reply.try_send(clean_history(conn, before).await);
        }
        Op::PutLock(lock) => put_lock(conn, &lock).await?,
        Op::PutSecret(row) => put_secret(conn, &row).await?,
        Op::DeleteSecret(id) => {
            conn.execute("DELETE FROM secrets WHERE id = ?1", params![id])
                .await?;
        }
        Op::ResetVault => atomically(conn, reset_vault(conn)).await?,
        Op::ImportHistory(entries, reply) => {
            let added = import_history(conn, &entries).await?;
            let _ = reply.try_send(added);
        }
        Op::SetSetting(key, value) => {
            put_setting(conn, &key, &value).await?;
            if key == HISTORY_LIMIT_KEY {
                prune_all(conn).await?;
            }
        }
        Op::PutSession(row) => put_session(conn, &row).await?,
        Op::DeleteSession(id) => {
            atomically(conn, async {
                conn.execute(
                    "DELETE FROM session_history WHERE session_id = ?1",
                    params![id],
                )
                .await?;
                conn.execute(
                    "DELETE FROM session_terminals WHERE session_id = ?1",
                    params![id],
                )
                .await?;
                conn.execute("DELETE FROM sessions WHERE id = ?1", params![id])
                    .await?;
                // Kimlik yeniden kullanılabilir; notlar bağlantısız kalır, silinmez.
                conn.execute(
                    "UPDATE notes SET session_id = NULL WHERE session_id = ?1",
                    params![id],
                )
                .await?;
                Ok(())
            })
            .await?;
        }
        Op::PutNote(note) => put_note(conn, &note).await?,
        Op::DeleteNote(id) => {
            conn.execute("DELETE FROM notes WHERE id = ?1", params![id])
                .await?;
        }
        Op::PutChat(chat) => put_chat(conn, &chat).await?,
        Op::DeleteChat(id) => {
            conn.execute("DELETE FROM chats WHERE id = ?1", params![id])
                .await?;
        }
        Op::ArchivedNotes(query, page, reply) => {
            let _ = reply.try_send(archived_notes(conn, &query, page).await?);
        }
        Op::PutTerminal(row) => put_terminal(conn, &row).await?,
        Op::DeleteTerminal(id) => {
            conn.execute("DELETE FROM session_terminals WHERE id = ?1", params![id])
                .await?;
        }
        Op::Search(search, reply) => {
            let result = search_commands(conn, &search).await?;
            let _ = reply.try_send(result);
        }
        Op::Categories(reply) => {
            let _ = reply.try_send(categories(conn).await?);
        }
        Op::Export(everything, reply) => {
            let _ = reply.try_send(export(conn, everything).await);
        }
        // Kuyruğu kapatabildiği için `work` içinde ele alınır.
        Op::Restore(..) => {}
    }
    Ok(())
}

/// Kart satırı; `command` boş kalır, bkz. [`load_card`].
fn card_at(row: &Row) -> turso::Result<SavedCommand> {
    Ok(SavedCommand {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        category: row.get(3)?,
        favorite: row.get::<i64>(4)? != 0,
        use_count: row.get(5)?,
        last_used: row.get(6)?,
        spec: row.get(7)?,
        state: row.get(8)?,
        ..Default::default()
    })
}

fn template_at(row: &Row) -> turso::Result<Template> {
    Ok(Template {
        id: row.get(0)?,
        card_id: row.get(1)?,
        title: row.get(2)?,
        description: row.get(3)?,
        command: row.get(4)?,
        source: Source::from_json(&row.get::<String>(5)?),
    })
}

fn run_at(row: &Row) -> turso::Result<CardRun> {
    Ok(CardRun {
        command: row.get(0)?,
        source: Source::from_json(&row.get::<String>(1)?),
        last_used: row.get(2)?,
        copied: row.get::<i64>(3)? != 0,
    })
}

/// Kartı, şablonlarını ve son komutlarını okur; kart yoksa `None`.
/// Kartın temsilî komutu: son çalıştırılan, yoksa ilk şablon.
async fn load_card(conn: &Connection, id: i64) -> Result<Option<CardDetail>> {
    let found = select(
        conn,
        "SELECT id, title, description, category, favorite, use_count, last_used, spec, state
         FROM cards WHERE id = ?1",
        params![id],
        card_at,
    )
    .await?;
    let Some(mut card) = found.into_iter().next() else {
        return Ok(None);
    };
    let templates = select(
        conn,
        "SELECT id, card_id, title, description, command, source
         FROM templates WHERE card_id = ?1 ORDER BY sort_order, id",
        params![id],
        template_at,
    )
    .await?;
    let runs = select(
        conn,
        "SELECT command, source, last_used, copied FROM card_runs
         WHERE card_id = ?1 ORDER BY last_used DESC LIMIT ?2",
        params![id, RUN_LIMIT as i64],
        run_at,
    )
    .await?;
    // Son çalıştırılan komut listenin dışında kaldıysa ayrıca aranır.
    let last_run = match runs.iter().find(|run| !run.copied) {
        Some(run) => Some(run.command.clone()),
        None => select(
            conn,
            "SELECT command FROM card_runs WHERE card_id = ?1 AND copied = 0
             ORDER BY last_used DESC LIMIT 1",
            params![id],
            |row| row.get::<String>(0),
        )
        .await?
        .into_iter()
        .next(),
    };
    card.command = last_run
        .or_else(|| templates.first().map(|template| template.command.clone()))
        .unwrap_or_default();
    Ok(Some(CardDetail {
        card,
        templates,
        runs,
    }))
}

/// Yeni kartı ve şablonlarını (verilen sırayla) ekler; kimliği döner.
async fn insert_card(
    conn: &Connection,
    card: &SavedCommand,
    templates: &[Template],
) -> Result<i64> {
    let category = join_tags(&card.category);
    conn.execute(
        "INSERT INTO cards
         (title, description, category, favorite, use_count, last_used, spec, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            card.title.as_str(),
            card.description.as_str(),
            category.as_str(),
            card.favorite as i64,
            card.use_count,
            card.last_used,
            card.spec.as_str(),
            card.state.as_str()
        ],
    )
    .await?;
    let id = conn.last_insert_rowid();
    for (order, template) in templates.iter().enumerate() {
        insert_template(conn, id, template, order as i64).await?;
    }
    Ok(id)
}

/// Kart ekler (kimliği 0) ya da başlık, açıklama, etiket ve tanımını günceller.
/// Güncellemede şablonlar `put_template` gibi davranır: kimliği 0 olan en alta eklenir.
async fn put_card(conn: &Connection, card: &SavedCommand, templates: &[Template]) -> Result<i64> {
    if card.id == 0 {
        return insert_card(conn, card, templates).await;
    }
    let category = join_tags(&card.category);
    conn.execute(
        "UPDATE cards SET title = ?2, description = ?3, category = ?4, spec = ?5 WHERE id = ?1",
        params![
            card.id,
            card.title.as_str(),
            card.description.as_str(),
            category.as_str(),
            card.spec.as_str()
        ],
    )
    .await?;
    for template in templates {
        if template.id == 0 {
            let order = next_order(conn, card.id).await?;
            insert_template(conn, card.id, template, order).await?;
        } else {
            update_template(conn, template).await?;
        }
    }
    Ok(card.id)
}

/// Kartı ve şablonlarını, son komutlarıyla birlikte siler; yedeği döner.
async fn delete_card(conn: &Connection, id: i64) -> Result<Option<CardDetail>> {
    let Some(detail) = load_card(conn, id).await? else {
        return Ok(None);
    };
    conn.execute("DELETE FROM card_runs WHERE card_id = ?1", params![id])
        .await?;
    conn.execute("DELETE FROM templates WHERE card_id = ?1", params![id])
        .await?;
    conn.execute("DELETE FROM cards WHERE id = ?1", params![id])
        .await?;
    Ok(Some(detail))
}

/// Silinen kartı aynı kimlik ve sırayla geri koyar.
async fn restore_card(conn: &Connection, detail: &CardDetail) -> Result<()> {
    let card = &detail.card;
    let category = join_tags(&card.category);
    conn.execute(
        "INSERT OR REPLACE INTO cards
         (id, title, description, category, favorite, use_count, last_used, spec, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            card.id,
            card.title.as_str(),
            card.description.as_str(),
            category.as_str(),
            card.favorite as i64,
            card.use_count,
            card.last_used,
            card.spec.as_str(),
            card.state.as_str()
        ],
    )
    .await?;
    for (order, template) in detail.templates.iter().enumerate() {
        let source = template.source.to_json();
        conn.execute(
            "INSERT OR REPLACE INTO templates
             (id, card_id, title, description, command, source, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                template.id,
                card.id,
                template.title.as_str(),
                template.description.as_str(),
                template.command.as_str(),
                source.as_str(),
                order as i64
            ],
        )
        .await?;
    }
    for run in &detail.runs {
        let source = run.source.to_json();
        conn.execute(
            "INSERT OR REPLACE INTO card_runs (card_id, command, source, last_used, copied)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                card.id,
                run.command.as_str(),
                source.as_str(),
                run.last_used,
                run.copied as i64
            ],
        )
        .await?;
    }
    Ok(())
}

/// Kartın en altına eklenecek şablonun sırası.
async fn next_order(conn: &Connection, card_id: i64) -> Result<i64> {
    scalar(
        conn,
        "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM templates WHERE card_id = ?1",
        params![card_id],
    )
    .await
}

/// Yeni şablonu verilen sıraya ekler (en üst için `order`).
async fn insert_template(
    conn: &Connection,
    card_id: i64,
    template: &Template,
    order: i64,
) -> Result<i64> {
    let source = template.source.to_json();
    conn.execute(
        "INSERT INTO templates (card_id, title, description, command, source, sort_order)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            card_id,
            template.title.as_str(),
            template.description.as_str(),
            template.command.as_str(),
            source.as_str(),
            order
        ],
    )
    .await?;
    Ok(conn.last_insert_rowid())
}

async fn update_template(conn: &Connection, template: &Template) -> Result<()> {
    let source = template.source.to_json();
    conn.execute(
        "UPDATE templates SET title = ?2, description = ?3, command = ?4, source = ?5
         WHERE id = ?1",
        params![
            template.id,
            template.title.as_str(),
            template.description.as_str(),
            template.command.as_str(),
            source.as_str()
        ],
    )
    .await?;
    Ok(())
}

/// Yeni şablon (kimliği 0) kartın en üstüne eklenir; kimliği döner.
async fn put_template(conn: &Connection, template: &Template) -> Result<i64> {
    if template.id != 0 {
        update_template(conn, template).await?;
        return Ok(template.id);
    }
    let order = scalar(
        conn,
        "SELECT COALESCE(MIN(sort_order), 1) - 1 FROM templates WHERE card_id = ?1",
        params![template.card_id],
    )
    .await?;
    insert_template(conn, template.card_id, template, order).await
}

/// Kartın son komutuna ekler; aynı komut tek satır kalır, sınır aşılırsa en eskisi gider.
/// Kopya, aynı komutun çalıştırılmış kaydını ezmez; son çalıştırılan her zaman kalır.
async fn record_run(conn: &Connection, card_id: i64, run: &CardRun) -> Result<()> {
    let source = run.source.to_json();
    conn.execute(
        "INSERT INTO card_runs (card_id, command, source, last_used, copied)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (card_id, command) DO UPDATE SET
            source = excluded.source,
            last_used = excluded.last_used,
            copied = excluded.copied
         WHERE excluded.copied = 0 OR card_runs.copied = 1",
        params![
            card_id,
            run.command.as_str(),
            source.as_str(),
            run.last_used,
            run.copied as i64
        ],
    )
    .await?;
    conn.execute(
        "DELETE FROM card_runs WHERE card_id = ?1
         AND command NOT IN
           (SELECT command FROM card_runs WHERE card_id = ?1 ORDER BY last_used DESC LIMIT ?2)
         AND command NOT IN
           (SELECT command FROM card_runs WHERE card_id = ?1 AND copied = 0
            ORDER BY last_used DESC LIMIT 1)",
        params![card_id, RUN_LIMIT as i64],
    )
    .await?;
    Ok(())
}

/// Kullanıcının kategorileri, verilen sırayla; eskileri silinir.
async fn set_categories(conn: &Connection, names: &[String]) -> Result<()> {
    conn.execute("DELETE FROM categories", ()).await?;
    for (order, name) in names
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .enumerate()
    {
        conn.execute(
            "INSERT OR IGNORE INTO categories (name, sort_order) VALUES (?1, ?2)",
            params![name, order as i64],
        )
        .await?;
    }
    Ok(())
}

/// Veritabanındaki tanımlar; bozuk olanlar atlanır, açılışı bozmaz.
async fn stored_specs(conn: &Connection) -> Result<Vec<CommandSpec>> {
    let bodies: Vec<String> = select(conn, "SELECT body FROM specs ORDER BY id", (), |row| {
        row.get(0)
    })
    .await?;
    Ok(bodies
        .iter()
        .filter_map(|body| CommandSpec::parse(body).ok())
        .collect())
}

/// Tanım kimliğine göre etiketler; veritabanındaki yerleşiği ezer.
async fn spec_tags(conn: &Connection) -> Result<HashMap<String, Vec<String>>> {
    let mut specs = cmd_builder_core::builtin_specs();
    for spec in stored_specs(conn).await? {
        match specs.iter_mut().find(|slot| slot.id == spec.id) {
            Some(slot) => *slot = spec,
            None => specs.push(spec),
        }
    }
    Ok(specs.into_iter().map(|spec| (spec.id, spec.tags)).collect())
}

async fn categories(conn: &Connection) -> Result<Vec<(String, usize)>> {
    let rows: Vec<String> =
        select(conn, "SELECT category FROM cards", (), |row| row.get(0)).await?;
    let mut counts = HashMap::new();
    for tag in rows.iter().flat_map(|row| tags(row)) {
        *counts.entry(tag.to_string()).or_insert(0) += 1;
    }
    let mut out: Vec<(String, usize)> = counts.into_iter().collect();
    out.sort_by_cached_key(|(name, _)| fuzzy::fold(name));
    Ok(out)
}

async fn export(conn: &Connection, everything: bool) -> Result<Backup> {
    let snapshot = load(conn).await?;
    let ids: Vec<i64> = select(conn, "SELECT id FROM cards ORDER BY id", (), |row| {
        row.get(0)
    })
    .await?;
    let mut cards = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(detail) = load_card(conn, id).await? {
            cards.push(Card::new(detail, everything));
        }
    }
    let personal = if everything {
        Some(Personal {
            // Şema sürümü dosyanın değil, veritabanının bilgisidir.
            settings: snapshot
                .settings
                .into_iter()
                .filter(|(key, _)| key != "schema")
                .collect(),
            sessions: snapshot.sessions,
            terminals: snapshot.terminals,
            history: select(
                conn,
                "SELECT command, last_used, use_count FROM history ORDER BY last_used DESC, command",
                (),
                |row| history_at(row, 0),
            )
            .await?,
            session_history: select(
                conn,
                "SELECT session_id, command, last_used, use_count FROM session_history
                 ORDER BY session_id, last_used DESC, command",
                (),
                |row| Ok((row.get(0)?, history_at(row, 1)?)),
            )
            .await?,
            // Arşiv dahil.
            notes: Some(load_notes(conn, "ORDER BY id", ()).await?),
            chats: Some(snapshot.chats),
            vault: snapshot.vault,
        })
    } else {
        None
    };
    Ok(Backup {
        categories: snapshot.category_names,
        specs: snapshot.specs,
        cards,
        personal,
    })
}

async fn restore(conn: &Connection, backup: &Backup, mode: &RestoreMode) -> Result<Restored> {
    if let RestoreMode::Replace(current) = mode {
        export(conn, true)
            .await?
            .write(current, None)
            .with_context(|| tr!("backup.safety_failed", path = current.display()))?;
    }
    atomically(conn, async {
        let added = match mode {
            RestoreMode::Merge => merge_commands(conn, backup).await?,
            RestoreMode::Replace(_) => {
                replace_commands(conn, backup).await?;
                if let Some(personal) = &backup.personal {
                    replace_personal(conn, personal).await?;
                }
                backup.command_count()
            }
        };
        let snapshot = load(conn).await?;
        Ok(Restored { added, snapshot })
    })
    .await
}

/// Eksik kartları, kalıpları, tanımları ve kategorileri ekler. Kart tanımıyla, tanımı
/// yoksa başlığıyla eşleşir; kalıp komutuyla. Eklenen kalıp sayısını döner.
async fn merge_commands(conn: &Connection, backup: &Backup) -> Result<usize> {
    let mut added = 0;
    for spec in &backup.specs {
        conn.execute(
            "INSERT OR IGNORE INTO specs (id, body) VALUES (?1, ?2)",
            params![spec.id.as_str(), spec.to_json()],
        )
        .await?;
    }
    for card in &backup.cards {
        let existing = scalar(
            conn,
            "SELECT id FROM cards WHERE spec = ?1 AND (spec <> '' OR title = ?2)
             ORDER BY id LIMIT 1",
            params![card.spec.as_str(), card.title.as_str()],
        )
        .await?;
        // Kullanım bilgisi taşınmaz: birleştirme yalnız komutları ekler.
        let detail = card.detail();
        if existing == 0 {
            let fresh = SavedCommand {
                use_count: 0,
                last_used: 0,
                state: String::new(),
                ..detail.card
            };
            insert_card(conn, &fresh, &detail.templates).await?;
            added += detail.templates.len();
            continue;
        }
        for template in &detail.templates {
            let known = scalar(
                conn,
                "SELECT COUNT(*) FROM templates WHERE card_id = ?1 AND command = ?2",
                params![existing, template.command.as_str()],
            )
            .await?;
            if known == 0 {
                let order = next_order(conn, existing).await?;
                insert_template(conn, existing, template, order).await?;
                added += 1;
            }
        }
    }
    for name in &backup.categories {
        conn.execute(
            "INSERT OR IGNORE INTO categories (name, sort_order)
             VALUES (?1, (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM categories))",
            params![name.as_str()],
        )
        .await?;
    }
    Ok(added)
}

async fn replace_commands(conn: &Connection, backup: &Backup) -> Result<()> {
    for sql in [
        "DELETE FROM card_runs",
        "DELETE FROM templates",
        "DELETE FROM cards",
        "DELETE FROM specs",
    ] {
        conn.execute(sql, ()).await?;
    }
    for spec in &backup.specs {
        conn.execute(
            "INSERT OR REPLACE INTO specs (id, body) VALUES (?1, ?2)",
            params![spec.id.as_str(), spec.to_json()],
        )
        .await?;
    }
    for card in &backup.cards {
        let detail = card.detail();
        let id = insert_card(conn, &detail.card, &detail.templates).await?;
        for run in &detail.runs {
            record_run(conn, id, run).await?;
        }
    }
    set_categories(conn, &backup.categories).await
}

async fn replace_personal(conn: &Connection, personal: &Personal) -> Result<()> {
    for sql in [
        "DELETE FROM session_history",
        "DELETE FROM session_terminals",
        "DELETE FROM sessions",
        "DELETE FROM history",
        "DELETE FROM settings WHERE key <> 'schema'",
    ] {
        conn.execute(sql, ()).await?;
    }
    for (key, value) in personal.settings.iter().filter(|(key, _)| key != "schema") {
        put_setting(conn, key, value).await?;
    }
    for row in &personal.sessions {
        put_session(conn, row).await?;
    }
    for row in &personal.terminals {
        put_terminal(conn, row).await?;
    }
    match &personal.notes {
        Some(notes) => {
            conn.execute("DELETE FROM notes", ()).await?;
            for note in notes {
                put_note(conn, note).await?;
            }
        }
        // Eski sürüm yedeği: notlar kalır, oturum bağları kopar.
        None => {
            conn.execute("UPDATE notes SET session_id = NULL", ())
                .await?;
        }
    }
    if let Some(chats) = &personal.chats {
        conn.execute("DELETE FROM chats", ()).await?;
        for chat in chats {
            put_chat(conn, chat).await?;
        }
    }
    if let Some(vault) = &personal.vault {
        reset_vault(conn).await?;
        put_lock(conn, &vault.lock).await?;
        for row in &vault.secrets {
            put_secret(conn, row).await?;
        }
    }
    for entry in &personal.history {
        conn.execute(
            "INSERT OR REPLACE INTO history (command, last_used, use_count) VALUES (?1, ?2, ?3)",
            params![entry.command.as_str(), entry.last_used, entry.use_count],
        )
        .await?;
    }
    for (session, entry) in &personal.session_history {
        conn.execute(
            "INSERT OR REPLACE INTO session_history (session_id, command, last_used, use_count)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                *session,
                entry.command.as_str(),
                entry.last_used,
                entry.use_count
            ],
        )
        .await?;
    }
    Ok(())
}

async fn put_session(conn: &Connection, row: &SessionRow) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO sessions (id, name, position, layout)
         VALUES (?1, ?2, ?3, ?4)",
        params![row.id, row.name.as_str(), row.position, row.layout.as_str()],
    )
    .await?;
    Ok(())
}

async fn put_note(conn: &Connection, note: &Note) -> Result<()> {
    let items = serde_json::to_string(&note.items).unwrap_or_else(|_| "[]".into());
    let kind = match note.kind {
        NoteKind::Text => "text",
        NoteKind::Todo => "todo",
    };
    conn.execute(
        "INSERT OR REPLACE INTO notes (id, kind, title, body, items, session_id, updated, archived, sort_order)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            note.id,
            kind,
            note.title.as_str(),
            note.body.as_str(),
            items,
            note.session.map_or(Value::Null, Value::from),
            note.updated,
            note.archived.map_or(Value::Null, Value::from),
            note.order
        ],
    )
    .await?;
    Ok(())
}

async fn put_chat(conn: &Connection, chat: &Chat) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO chats (id, title, messages, updated) VALUES (?1, ?2, ?3, ?4)",
        params![
            chat.id,
            chat.title.as_str(),
            serde_json::to_string(&chat.messages)?,
            chat.updated
        ],
    )
    .await?;
    Ok(())
}

async fn put_terminal(conn: &Connection, row: &TerminalRow) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO session_terminals
         (id, session_id, name, cwd, last_command, position)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            row.id,
            row.session_id,
            row.name.as_str(),
            row.cwd.as_str(),
            row.last_command.as_str(),
            row.position
        ],
    )
    .await?;
    Ok(())
}

/// Komutu genel geçmişe ve (varsa) oturum geçmişine yazar; sayaçları artırır.
/// Gecikmeli yazmanın içinde çalışır, bu yüzden kendi işlemini açmaz.
async fn record(conn: &Connection, session: Option<i64>, command: &str, time: i64) -> Result<()> {
    let count = scalar(
        conn,
        "SELECT use_count FROM history WHERE command = ?1",
        params![command],
    )
    .await?;
    conn.execute(
        "INSERT OR REPLACE INTO history (command, last_used, use_count)
         VALUES (?1, ?2, ?3)",
        params![command, time, count + 1],
    )
    .await?;
    prune(conn, None).await?;
    if let Some(session) = session {
        let count = scalar(
            conn,
            "SELECT use_count FROM session_history WHERE session_id = ?1 AND command = ?2",
            params![session, command],
        )
        .await?;
        conn.execute(
            "INSERT OR REPLACE INTO session_history (session_id, command, last_used, use_count)
             VALUES (?1, ?2, ?3, ?4)",
            params![session, command, time, count + 1],
        )
        .await?;
        prune(conn, Some(session)).await?;
    }
    Ok(())
}

async fn history_limit(conn: &Connection) -> Result<i64> {
    let chosen = scalar(
        conn,
        "SELECT CAST(value AS INTEGER) FROM settings WHERE key = ?1",
        params![HISTORY_LIMIT_KEY],
    )
    .await?;
    Ok(if chosen > 0 {
        chosen
    } else {
        HISTORY_LIMIT as i64
    })
}

/// Sınır düşürülünce ortak geçmişi ve bütün oturumlarınkini kısaltır.
async fn prune_all(conn: &Connection) -> Result<()> {
    prune(conn, None).await?;
    let sessions: Vec<i64> = select(
        conn,
        "SELECT DISTINCT session_id FROM session_history",
        (),
        |row| row.get(0),
    )
    .await?;
    for session in sessions {
        prune(conn, Some(session)).await?;
    }
    Ok(())
}

async fn clean_history(conn: &Connection, before: Option<i64>) -> Result<usize> {
    let before = before.unwrap_or(i64::MAX);
    let removed = atomically(conn, async {
        let mut removed = 0;
        for table in ["history", "session_history"] {
            removed += conn
                .execute(
                    format!("DELETE FROM {table} WHERE last_used < ?1"),
                    params![before],
                )
                .await?;
        }
        Ok(removed as usize)
    })
    .await?;
    shrink(conn).await?;
    Ok(removed)
}

/// Günlük dosyasını (`-wal`) veritabanına işleyip boşaltır.
async fn shrink(conn: &Connection) -> Result<()> {
    select(conn, "PRAGMA wal_checkpoint(TRUNCATE)", (), |_| Ok(())).await?;
    Ok(())
}

/// `path` veritabanının ve yanındaki kopyaların kapladığı yer.
pub fn usage(path: &Path) -> std::io::Result<Usage> {
    let base = path.file_name().unwrap_or_default().to_string_lossy();
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut usage = Usage::default();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_copy(&name, &base) {
            usage.copies.push(entry.path());
            usage.copies_size += meta.len();
        } else if name == *base || name == format!("{base}-wal") || name == format!("{base}-shm") {
            usage.database += meta.len();
        }
    }
    usage.copies.sort();
    Ok(usage)
}

/// Sürüm geçişinde ([`backup`]) ya da geri yüklemeden önce alınmış kopya mı?
fn is_copy(name: &str, base: &str) -> bool {
    let upgrade = name
        .strip_prefix(base)
        .and_then(|rest| rest.strip_prefix(".v"))
        .and_then(|rest| rest.split_once(".bak"))
        .is_some_and(|(version, side)| {
            version.parse::<u32>().is_ok() && matches!(side, "" | "-wal" | "-shm")
        });
    let restore = name.starts_with(SAFETY_PREFIX)
        && (name.ends_with(".json") || name.ends_with(&format!(".{}", backup::EXTENSION)));
    upgrade || restore
}

/// Sınır aşılmışsa en eski kayıtları siler.
async fn prune(conn: &Connection, session: Option<i64>) -> Result<()> {
    let limit = history_limit(conn).await?;
    match session {
        None => {
            if scalar(conn, "SELECT COUNT(*) FROM history", ()).await? > limit {
                conn.execute(
                    "DELETE FROM history WHERE command NOT IN
                     (SELECT command FROM history ORDER BY last_used DESC LIMIT ?1)",
                    params![limit],
                )
                .await?;
            }
        }
        Some(session) => {
            let count = scalar(
                conn,
                "SELECT COUNT(*) FROM session_history WHERE session_id = ?1",
                params![session],
            )
            .await?;
            if count > limit {
                conn.execute(
                    "DELETE FROM session_history WHERE session_id = ?1 AND command NOT IN
                     (SELECT command FROM session_history WHERE session_id = ?1
                      ORDER BY last_used DESC LIMIT ?2)",
                    params![session, limit],
                )
                .await?;
            }
        }
    }
    Ok(())
}

/// Geçmişteki komutu her yerden siler; silinenleri geri almak için döner.
async fn delete_history(conn: &Connection, command: &str) -> Result<DeletedHistory> {
    atomically(conn, async {
        let global: Option<HistoryEntry> = select(
            conn,
            "SELECT command, last_used, use_count FROM history WHERE command = ?1",
            params![command],
            |row| history_at(row, 0),
        )
        .await?
        .into_iter()
        .next();
        conn.execute("DELETE FROM history WHERE command = ?1", params![command])
            .await?;

        let sessions: Vec<(i64, HistoryEntry)> = select(
            conn,
            "SELECT session_id, command, last_used, use_count
             FROM session_history WHERE command = ?1",
            params![command],
            |row| Ok((row.get(0)?, history_at(row, 1)?)),
        )
        .await?;
        conn.execute(
            "DELETE FROM session_history WHERE command = ?1",
            params![command],
        )
        .await?;

        Ok(DeletedHistory { global, sessions })
    })
    .await
}

async fn restore_history(conn: &Connection, deleted: &DeletedHistory) -> Result<()> {
    atomically(conn, async {
        if let Some(entry) = &deleted.global {
            conn.execute(
                "INSERT OR REPLACE INTO history (command, last_used, use_count)
                 VALUES (?1, ?2, ?3)",
                params![entry.command.as_str(), entry.last_used, entry.use_count],
            )
            .await?;
        }
        for (session, entry) in &deleted.sessions {
            conn.execute(
                "INSERT OR REPLACE INTO session_history (session_id, command, last_used, use_count)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    *session,
                    entry.command.as_str(),
                    entry.last_used,
                    entry.use_count
                ],
            )
            .await?;
        }
        Ok(())
    })
    .await
}

/// Girdiler en yeniden başlayarak eklenir; mevcut komutlara ve sınıra dokunulmaz.
async fn import_history(conn: &Connection, entries: &[HistoryEntry]) -> Result<usize> {
    atomically(conn, async {
        let current = scalar(conn, "SELECT COUNT(*) FROM history", ()).await?;
        let mut room = (history_limit(conn).await? - current).max(0) as usize;
        let mut added = 0;
        for entry in entries {
            if room == 0 {
                break;
            }
            let inserted = conn
                .execute(
                    "INSERT OR IGNORE INTO history (command, last_used, use_count)
                     VALUES (?1, ?2, ?3)",
                    params![entry.command.as_str(), entry.last_used, entry.use_count],
                )
                .await? as usize;
            added += inserted;
            room = room.saturating_sub(inserted);
        }
        Ok(added)
    })
    .await
}

/// `first` sütunundan başlayarak komut, zaman ve sayaç okur.
fn history_at(row: &Row, first: usize) -> turso::Result<HistoryEntry> {
    Ok(HistoryEntry {
        command: row.get(first)?,
        last_used: row.get(first + 1)?,
        use_count: row.get(first + 2)?,
    })
}

async fn search_commands(conn: &Connection, search: &Search) -> Result<SearchResult> {
    let query = search.query.trim();
    match &search.scope {
        Scope::Saved(filter) => search_saved(conn, query, filter).await,
        Scope::History {
            session,
            since,
            min_uses,
            recent,
        } => search_history(conn, query, *session, *since, *min_uses, *recent).await,
    }
}

async fn search_saved(
    conn: &Connection,
    query: &str,
    filter: &SavedFilter,
) -> Result<SearchResult> {
    let (clause, args): (&str, Vec<Value>) = match filter {
        SavedFilter::All => ("1 = 1", Vec::new()),
        SavedFilter::Favorites => ("favorite = 1", Vec::new()),
        SavedFilter::Category(name) => (
            "instr(', ' || category || ', ', ?1) > 0",
            vec![Value::from(format!(", {name}, "))],
        ),
    };
    let total = scalar(conn, "SELECT COUNT(*) FROM cards", ()).await? as usize;
    let order = "ORDER BY use_count DESC, favorite DESC, last_used DESC, title";
    let columns = "id, title, description, category, favorite, use_count, last_used, spec";
    let read = |row: &Row| -> turso::Result<Hit> {
        Ok(Hit {
            id: Some(row.get(0)?),
            title: row.get(1)?,
            description: row.get(2)?,
            category: row.get(3)?,
            favorite: row.get::<i64>(4)? != 0,
            use_count: row.get(5)?,
            last_used: row.get(6)?,
            spec: row.get(7)?,
            positions: Vec::new(),
            ..Default::default()
        })
    };

    if query.is_empty() {
        let matching = scalar(
            conn,
            format!("SELECT COUNT(*) FROM cards WHERE {clause}"),
            args.clone(),
        )
        .await? as usize;
        let mut hits = select(
            conn,
            &format!("SELECT {columns} FROM cards WHERE {clause} {order} LIMIT {TOP_LIMIT}"),
            args,
            read,
        )
        .await?;
        fill_saved(conn, &mut hits).await?;
        for hit in &mut hits {
            hit.positions = vec![Vec::new(); 5];
        }
        return Ok(SearchResult {
            hits,
            matching,
            total,
        });
    }

    let mut rows = select(
        conn,
        &format!("SELECT {columns} FROM cards WHERE {clause} {order}"),
        args,
        read,
    )
    .await?;
    let texts = fill_saved(conn, &mut rows).await?;
    let matches = fuzzy::search(
        query,
        rows.iter().zip(&texts).map(|(h, text)| {
            vec![
                fuzzy::Field {
                    text: &h.title,
                    weight: 3,
                },
                fuzzy::Field {
                    text: &h.command,
                    weight: 3,
                },
                fuzzy::Field {
                    text: &h.category,
                    weight: 2,
                },
                fuzzy::Field {
                    text: &h.description,
                    weight: 1,
                },
                fuzzy::Field {
                    text: text.as_str(),
                    weight: 1,
                },
            ]
        }),
    );
    let matching = matches.len();
    let hits = matches
        .into_iter()
        .take(SEARCH_LIMIT)
        .map(|m| {
            let mut hit = rows[m.index].clone();
            hit.positions = m.positions;
            hit
        })
        .collect();
    Ok(SearchResult {
        hits,
        matching,
        total,
    })
}

/// Kartların temsilî komutunu (son çalıştırılan, yoksa ilk şablon) ve son çalıştırılanını
/// doldurur. Dönen metin her kart için arama alanıdır: şablonların başlık ve komutları
/// ile tanımın etiketleri, her biri ayrı satırda.
async fn fill_saved(conn: &Connection, hits: &mut [Hit]) -> Result<Vec<String>> {
    let mut templates: HashMap<i64, Vec<(String, String)>> = HashMap::new();
    let rows: Vec<(i64, String, String)> = select(
        conn,
        "SELECT card_id, title, command FROM templates ORDER BY card_id, sort_order, id",
        (),
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .await?;
    for (card, title, command) in rows {
        templates.entry(card).or_default().push((title, command));
    }

    let mut last_runs: HashMap<i64, String> = HashMap::new();
    let runs: Vec<(i64, String)> = select(
        conn,
        "SELECT card_id, command FROM card_runs WHERE copied = 0 ORDER BY last_used DESC",
        (),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .await?;
    for (card, command) in runs {
        last_runs.entry(card).or_insert(command);
    }

    let tags = spec_tags(conn).await?;
    let mut texts = Vec::with_capacity(hits.len());
    for hit in hits.iter_mut() {
        let id = hit.id.unwrap_or(0);
        let own: &[(String, String)] = templates.get(&id).map(Vec::as_slice).unwrap_or(&[]);
        let last_run = last_runs.get(&id).cloned();
        hit.command = last_run
            .clone()
            .or_else(|| own.first().map(|(_, command)| command.clone()))
            .unwrap_or_default();
        hit.last_run = last_run;

        let mut text = String::new();
        for (title, command) in own {
            text.push_str(title);
            text.push('\n');
            text.push_str(command);
            text.push('\n');
        }
        if let Some(spec_tags) = tags.get(&hit.spec) {
            text.push_str(&spec_tags.join("\n"));
        }
        texts.push(text);
    }
    Ok(texts)
}

async fn search_history(
    conn: &Connection,
    query: &str,
    session: Option<i64>,
    since: i64,
    min_uses: i64,
    recent: bool,
) -> Result<SearchResult> {
    let total = match session {
        None => scalar(conn, "SELECT COUNT(*) FROM history", ()).await?,
        Some(session) => {
            scalar(
                conn,
                "SELECT COUNT(*) FROM session_history WHERE session_id = ?1",
                params![session],
            )
            .await?
        }
    } as usize;

    let mut args = vec![Value::from(since), Value::from(min_uses)];
    let mut conds = vec!["h.last_used >= ?1", "h.use_count >= ?2"];
    let from = match session {
        None => "history h",
        Some(session) => {
            args.push(Value::from(session));
            conds.push("h.session_id = ?3");
            "session_history h"
        }
    };
    let clause = conds.join(" AND ");
    let order = if recent {
        "ORDER BY h.last_used DESC, h.use_count DESC, h.command"
    } else {
        "ORDER BY h.use_count DESC, h.last_used DESC, h.command"
    };
    let read = |row: &Row| -> turso::Result<Hit> {
        let saved_id: i64 = row.get(3)?;
        Ok(Hit {
            id: (saved_id != 0).then_some(saved_id),
            command: row.get(0)?,
            last_used: row.get(1)?,
            use_count: row.get(2)?,
            title: row.get(4)?,
            description: row.get(5)?,
            category: row.get(6)?,
            favorite: row.get::<i64>(7)? != 0,
            positions: Vec::new(),
            ..Default::default()
        })
    };
    // Kayıtlı karşılık en küçük kimlikli kayıttan alınır; böylece satır çoğalmaz.
    let select_sql = format!(
        "SELECT h.command, h.last_used, h.use_count, COALESCE(c.id, 0),
                COALESCE(c.title, ''), COALESCE(c.description, ''),
                COALESCE(c.category, ''), COALESCE(c.favorite, 0)
         FROM {from}
         LEFT JOIN cards c ON c.id = (SELECT MIN(card_id) FROM templates t WHERE t.command = h.command)
         WHERE {clause} {order}"
    );

    if query.is_empty() {
        let matching = scalar(
            conn,
            format!("SELECT COUNT(*) FROM {from} WHERE {clause}"),
            args.clone(),
        )
        .await? as usize;
        let mut hits = select(conn, &format!("{select_sql} LIMIT {TOP_LIMIT}"), args, read).await?;
        for hit in &mut hits {
            hit.positions = vec![Vec::new()];
        }
        return Ok(SearchResult {
            hits,
            matching,
            total,
        });
    }

    let rows = select(conn, &select_sql, args, read).await?;
    let matches = fuzzy::search(
        query,
        rows.iter().map(|h| {
            vec![fuzzy::Field {
                text: &h.command,
                weight: 1,
            }]
        }),
    );
    let matching = matches.len();
    let hits = matches
        .into_iter()
        .take(SEARCH_LIMIT)
        .map(|m| {
            let mut hit = rows[m.index].clone();
            hit.positions = m.positions;
            hit
        })
        .collect();
    Ok(SearchResult {
        hits,
        matching,
        total,
    })
}

async fn put_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
        params![key, value],
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::chats::Message;

    use super::*;

    fn open(path: &Path) -> (Store, Snapshot) {
        Store::open(Some(path), async_channel::unbounded().0).unwrap()
    }

    /// Yanıtı bekleyen tek bir işlem gönderir.
    fn ask<T>(store: &Store, op: impl FnOnce(async_channel::Sender<T>) -> Op) -> T {
        let (tx, rx) = async_channel::bounded(1);
        store.send(op(tx));
        block_on(rx.recv()).unwrap()
    }

    fn search(store: &Store, scope: Scope, query: &str) -> SearchResult {
        ask(store, |tx| {
            Op::Search(
                Search {
                    query: query.into(),
                    scope,
                },
                tx,
            )
        })
    }

    fn history_scope(session: Option<i64>) -> Scope {
        Scope::History {
            session,
            since: 0,
            min_uses: 0,
            recent: false,
        }
    }

    fn card(title: &str, category: &str) -> SavedCommand {
        SavedCommand {
            title: title.into(),
            category: category.into(),
            ..Default::default()
        }
    }

    fn template(title: &str, command: &str) -> Template {
        Template {
            title: title.into(),
            command: command.into(),
            ..Default::default()
        }
    }

    fn all_cards(store: &Store) -> SearchResult {
        search(store, Scope::Saved(SavedFilter::All), "")
    }

    /// Tanım kimliğine bağlı kartın kimliği.
    fn card_of_spec(store: &Store, spec: &str) -> i64 {
        search(store, Scope::Saved(SavedFilter::All), spec)
            .hits
            .iter()
            .find(|hit| hit.spec == spec)
            .and_then(|hit| hit.id)
            .unwrap()
    }

    fn put_card(store: &Store, card: SavedCommand, templates: Vec<Template>) -> i64 {
        ask(store, |tx| Op::PutCard(card, templates, tx))
    }

    fn detail(store: &Store, id: i64) -> CardDetail {
        ask(store, |tx| Op::LoadCard(id, tx)).unwrap()
    }

    #[test]
    fn seeds_builtin_cards_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.db");
        let (store, snapshot) = open(&path);
        // Dil süreç genelindedir, başka bir test o sırada değiştirebilir.
        let archive = ["tr", "en"].map(|lang| seed::tag("Arşiv", lang));
        assert!(
            archive
                .iter()
                .any(|name| snapshot.category_names.contains(name))
        );
        let seeded = seed::cards("en").len();
        assert_eq!(all_cards(&store).total, seeded);
        let tar = card_of_spec(&store, "tar");
        let tar_detail = detail(&store, tar);
        assert_eq!(tar_detail.templates.len(), 7);
        assert!(tar_detail.runs.is_empty());
        assert_eq!(tar_detail.card.command, tar_detail.templates[0].command);
        drop(store);

        let (store, _) = open(&path);
        assert_eq!(all_cards(&store).total, seeded);
        assert_eq!(detail(&store, tar).templates.len(), 7);
    }

    /// Sürüm 5'te yalnız tar ve echo vardı.
    #[test]
    fn upgrade_adds_seeds_once_in_the_chosen_language_and_keeps_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.db");
        let (store, _) = open(&path);
        for hit in seed::cards("en").iter().map(|(card, _)| &card.title) {
            let found = search(&store, Scope::Saved(SavedFilter::All), hit);
            for card in found.hits.iter().filter(|card| card.title == *hit) {
                if card.spec != "echo" {
                    ask(&store, |tx| Op::DeleteCard(card.id.unwrap(), tx));
                }
            }
        }
        let echo = card_of_spec(&store, "echo");
        for old in detail(&store, echo).templates {
            store.send(Op::DeleteTemplate(old.id));
        }
        let own = Template {
            card_id: echo,
            ..template("benim", "echo benim")
        };
        ask(&store, |tx| Op::PutTemplate(own, tx));
        store.send(Op::SetSetting("language".into(), "tr".into()));
        store.send(Op::SetSetting("schema".into(), "5".into()));
        drop(store);

        let (store, snapshot) = open(&path);
        assert!(dir.path().join("commands.db.v5.bak").exists());
        assert_eq!(all_cards(&store).total, seed::cards("tr").len());
        assert!(snapshot.category_names.contains(&"Arşiv".to_string()));
        let titles: Vec<String> = detail(&store, echo)
            .templates
            .into_iter()
            .map(|template| template.title)
            .collect();
        assert_eq!(titles[0], "benim");
        assert!(titles.contains(&"Dosyaya satır ekle".to_string()));
        // Tanımın kendi kalıpları, kullanıcı sildiyse geri gelmez.
        assert!(!titles.contains(&"Metin yazdır".to_string()));
        drop(store);

        let (store, _) = open(&path);
        assert_eq!(all_cards(&store).total, seed::cards("tr").len());
        assert_eq!(detail(&store, echo).templates.len(), titles.len());
    }

    #[test]
    fn order_state_and_search_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.db");
        let (store, _) = open(&path);
        let id = put_card(
            &store,
            SavedCommand {
                title: "Deneme".into(),
                category: "A, B".into(),
                ..Default::default()
            },
            vec![
                template("bir", "echo bir"),
                template("iki", "echo iki"),
                template("üç", "echo uclu-benzersiz"),
            ],
        );
        let ids: Vec<i64> = detail(&store, id).templates.iter().map(|t| t.id).collect();
        store.send(Op::OrderTemplates(vec![ids[2], ids[0], ids[1]]));
        store.send(Op::PutState(id, "{\"sudo\":true}".into()));
        store.send(Op::SetCategories(vec!["A".into(), "B".into()]));
        // Gecikmeli yazma, aynı bağlantıdan yapılan okumada hemen görünür.
        assert_eq!(detail(&store, id).templates[0].title, "üç");
        assert!(
            search(&store, Scope::Saved(SavedFilter::All), "uclu")
                .hits
                .iter()
                .any(|hit| hit.title == "Deneme")
        );
        drop(store);

        let (store, snapshot) = open(&path);
        let after = detail(&store, id);
        let titles: Vec<&str> = after.templates.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["üç", "bir", "iki"]);
        assert_eq!(after.card.state, "{\"sudo\":true}");
        assert!(snapshot.categories.contains(&("A".to_string(), 1)));
        assert_eq!(snapshot.category_names, ["A", "B"]);
    }

    #[test]
    fn new_template_goes_on_top_and_updates_keep_order() {
        let (store, _) = Store::open(None, async_channel::unbounded().0).unwrap();
        let id = put_card(&store, card("Kart", ""), vec![template("bir", "echo 1")]);
        let top = ask(&store, |tx| {
            Op::PutTemplate(
                Template {
                    card_id: id,
                    ..template("yeni", "echo yeni")
                },
                tx,
            )
        });
        let found = detail(&store, id);
        assert_eq!(found.templates.len(), 2);
        assert_eq!(found.templates[0].id, top);
        let same = ask(&store, |tx| {
            Op::PutTemplate(
                Template {
                    id: top,
                    card_id: id,
                    ..template("değişti", "echo d")
                },
                tx,
            )
        });
        assert_eq!(same, top);
        let found = detail(&store, id);
        assert_eq!(found.templates[0].title, "değişti");
        assert_eq!(found.templates[0].id, top);
    }

    #[test]
    fn runs_are_unique_and_capped() {
        let (store, _) = Store::open(None, async_channel::unbounded().0).unwrap();
        let id = put_card(&store, card("Kart", ""), vec![template("t", "echo t")]);
        for n in 0..12 {
            store.send(Op::RecordRun(
                id,
                CardRun {
                    command: format!("komut {n}"),
                    last_used: n,
                    ..Default::default()
                },
            ));
        }
        store.send(Op::RecordRun(
            id,
            CardRun {
                command: "komut 5".into(),
                last_used: 100,
                copied: true,
                ..Default::default()
            },
        ));
        let found = detail(&store, id);
        assert_eq!(found.runs.len(), RUN_LIMIT);
        // Kopya, çalıştırılmış "komut 5" kaydını değiştirmez.
        assert_eq!(found.runs[0].command, "komut 11");
        let five: Vec<_> = found
            .runs
            .iter()
            .filter(|r| r.command == "komut 5")
            .collect();
        assert_eq!(five.len(), 1);
        assert!(!five[0].copied);
        assert!(!found.runs.iter().any(|r| r.command == "komut 0"));
        // Temsilî komut: son çalıştırılan (kopyalanmayan) komut.
        assert_eq!(found.card.command, "komut 11");
    }

    #[test]
    fn copy_keeps_last_run_visible() {
        let (store, _) = Store::open(None, async_channel::unbounded().0).unwrap();
        let id = put_card(&store, card("Kart", ""), vec![template("t", "echo t")]);
        let run = |command: &str, last_used: i64, copied: bool| CardRun {
            command: command.into(),
            last_used,
            copied,
            ..Default::default()
        };
        store.send(Op::RecordRun(id, run("calistir", 1, false)));
        store.send(Op::RecordRun(id, run("calistir", 2, true)));
        // Limit dışında kalacak kadar çok farklı kopya.
        for n in 0..12 {
            store.send(Op::RecordRun(id, run(&format!("kopya {n}"), 10 + n, true)));
        }
        let found = search(&store, Scope::Saved(SavedFilter::All), "");
        let hit = found.hits.iter().find(|h| h.id == Some(id)).unwrap();
        assert_eq!(hit.last_run.as_deref(), Some("calistir"));
        let loaded = detail(&store, id);
        assert_eq!(loaded.card.command, "calistir");
        assert_eq!(loaded.runs.len(), RUN_LIMIT);
    }

    #[test]
    fn deferred_writes_are_visible_at_once_and_durable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.db");
        let (store, _) = open(&path);
        let tar = card_of_spec(&store, "tar");
        store.send(Op::Record {
            session: None,
            command: "ls -la".into(),
            time: 5,
        });
        store.send(Op::MarkUsed(tar, 7));
        assert_eq!(
            search(&store, history_scope(None), "").hits[0].command,
            "ls -la"
        );
        assert_eq!(detail(&store, tar).card.use_count, 1);
        drop(store);

        let (store, _) = open(&path);
        assert_eq!(search(&store, history_scope(None), "").total, 1);
        assert_eq!(detail(&store, tar).card.use_count, 1);
        assert_eq!(detail(&store, tar).card.last_used, 7);
    }

    #[test]
    fn migrates_v4_with_backup_and_keeps_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.db");
        block_on(async {
            let db = turso::Builder::new_local(path.to_str().unwrap())
                .build()
                .await
                .unwrap();
            let conn = db.connect().unwrap();
            for sql in [
                "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
                "CREATE TABLE commands (id INTEGER PRIMARY KEY, title TEXT NOT NULL, command TEXT NOT NULL, description TEXT NOT NULL, category TEXT NOT NULL, favorite INTEGER NOT NULL, use_count INTEGER NOT NULL, last_used INTEGER NOT NULL)",
                "CREATE TABLE history (command TEXT PRIMARY KEY, last_used INTEGER NOT NULL, use_count INTEGER NOT NULL)",
                "CREATE TABLE sessions (id INTEGER PRIMARY KEY, name TEXT NOT NULL, position INTEGER NOT NULL, layout TEXT NOT NULL)",
                "INSERT INTO settings (key, value) VALUES ('schema', '4')",
                "INSERT INTO settings (key, value) VALUES ('tema', 'koyu')",
                "INSERT INTO commands (id, title, command, description, category, favorite, use_count, last_used) VALUES (1, 'Eski', 'echo eski', '', 'Eski', 1, 2, 3)",
                "INSERT INTO history (command, last_used, use_count) VALUES ('ls', 10, 2)",
                "INSERT INTO sessions (id, name, position, layout) VALUES (1, 'Oturum', 0, '')",
            ] {
                conn.execute(sql, ()).await.unwrap();
            }
        });

        let (store, snapshot) = open(&path);
        assert!(dir.path().join("commands.db.v4.bak").exists());
        assert!(snapshot.settings.contains(&("tema".into(), "koyu".into())));
        assert!(
            snapshot
                .settings
                .contains(&("schema".into(), seed::VERSION.to_string()))
        );
        assert_eq!(snapshot.sessions.len(), 1);
        assert_eq!(
            search(&store, history_scope(None), "").hits[0].command,
            "ls"
        );
        // Eski komutlar taşınmaz; yalnız hazır kartlar kalır.
        let all = all_cards(&store);
        assert_eq!(all.total, seed::cards("en").len());
        assert!(all.hits.iter().all(|hit| hit.title != "Eski"));
    }

    #[test]
    fn deleted_card_can_be_restored_with_its_templates_and_runs() {
        let (store, _) = Store::open(None, async_channel::unbounded().0).unwrap();
        let id = put_card(
            &store,
            card("Silinecek", "Geçici"),
            vec![template("a", "echo a"), template("b", "echo b")],
        );
        store.send(Op::RecordRun(
            id,
            CardRun {
                command: "echo b".into(),
                last_used: 1,
                ..Default::default()
            },
        ));
        let before = detail(&store, id);
        let deleted = ask(&store, |tx| Op::DeleteCard(id, tx));
        assert_eq!(deleted, before);
        assert!(ask(&store, |tx| Op::LoadCard(id, tx)).is_none());
        assert_eq!(all_cards(&store).total, seed::cards("en").len());
        store.send(Op::RestoreCard(deleted));
        assert_eq!(detail(&store, id), before);
    }

    #[test]
    fn stored_specs_survive_reopen_and_broken_ones_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.db");
        let (store, _) = open(&path);
        let own = CommandSpec {
            id: "ozel".into(),
            program: "ozel-komut".into(),
            ..Default::default()
        };
        store.send(Op::PutSpec("ozel".into(), own.to_json()));
        store.send(Op::PutSpec("bozuk".into(), "{".into()));
        drop(store);

        let (_, snapshot) = open(&path);
        assert!(snapshot.specs.iter().any(|spec| spec.id == "ozel"));
        assert!(!snapshot.specs.iter().any(|spec| spec.id == "bozuk"));
    }
    #[test]
    fn history_is_unique_ordered_and_capped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        let entry = |n: i64| HistoryEntry {
            command: format!("echo {n}"),
            last_used: n,
            use_count: 1,
        };
        // En yeni girdi başta; sınırı aşan eskiler eklenmez.
        let lines: Vec<HistoryEntry> = (0..1100).rev().map(entry).collect();
        let added = ask(&store, |tx| Op::ImportHistory(lines, tx));
        assert_eq!(added, HISTORY_LIMIT);
        assert_eq!(
            ask(&store, |tx| Op::ImportHistory(vec![entry(5000)], tx)),
            0
        );

        let result = search(&store, history_scope(None), "");
        assert_eq!(result.total, HISTORY_LIMIT);
        assert_eq!(result.matching, HISTORY_LIMIT);
        assert_eq!(result.hits.len(), TOP_LIMIT);
        assert_eq!(result.hits[0].command, "echo 1099");
        assert_eq!(result.hits[0].id, None);
        assert_eq!(result.hits[19].command, "echo 1080");
        assert!(search(&store, history_scope(None), "echo").matching > 0);
    }

    #[test]
    fn session_and_global_history_are_separate_and_capped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        store.send(Op::Record {
            session: Some(1),
            command: "ls -la".into(),
            time: 10,
        });
        store.send(Op::Record {
            session: None,
            command: "pwd".into(),
            time: 11,
        });
        store.send(Op::Record {
            session: Some(2),
            command: "ls -la".into(),
            time: 12,
        });
        let one = search(&store, history_scope(Some(1)), "");
        assert_eq!(one.total, 1);
        assert_eq!(one.hits[0].command, "ls -la");
        assert_eq!(one.hits[0].use_count, 1);
        assert_eq!(search(&store, history_scope(None), "").total, 2);

        // Oturum başına sınır: en eski kayıtlar budanır.
        for n in 0..1005 {
            store.send(Op::Record {
                session: Some(1),
                command: format!("cmd {n}"),
                time: 100 + n,
            });
        }
        assert_eq!(
            search(&store, history_scope(Some(1)), "").total,
            HISTORY_LIMIT
        );
        assert_eq!(search(&store, history_scope(Some(2)), "").total, 1);
    }

    #[test]
    fn history_can_be_sorted_by_use_or_by_time() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open(&dir.path().join("test.db"));
        for (command, time) in [("git pull", 1), ("git pull", 2), ("ls", 3), ("git push", 4)] {
            store.send(Op::Record {
                session: Some(1),
                command: command.into(),
                time,
            });
        }
        let order = |session, recent, query: &str| -> Vec<String> {
            let scope = Scope::History {
                session,
                since: 0,
                min_uses: 0,
                recent,
            };
            let hits = search(&store, scope, query).hits;
            hits.into_iter().map(|hit| hit.command).collect()
        };
        for session in [None, Some(1)] {
            assert_eq!(order(session, false, ""), ["git pull", "git push", "ls"]);
            assert_eq!(order(session, true, ""), ["git push", "ls", "git pull"]);
            // Aramada uyum önce gelir; eşit uyanları seçilen sıra dizer.
            assert_eq!(order(session, false, "git"), ["git pull", "git push"]);
            assert_eq!(order(session, true, "git"), ["git push", "git pull"]);
        }
    }

    #[test]
    fn deleted_history_can_be_restored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        store.send(Op::Record {
            session: Some(3),
            command: "pwd".into(),
            time: 1,
        });
        let deleted = ask(&store, |tx| Op::DeleteHistory("pwd".into(), tx));
        assert!(deleted.global.is_some());
        assert_eq!(deleted.sessions.len(), 1);
        assert_eq!(deleted.sessions[0].0, 3);
        assert_eq!(search(&store, history_scope(None), "").total, 0);
        assert_eq!(search(&store, history_scope(Some(3)), "").total, 0);

        store.send(Op::RestoreHistory(deleted));
        assert_eq!(search(&store, history_scope(None), "").total, 1);
        assert_eq!(search(&store, history_scope(Some(3)), "").total, 1);
    }

    #[test]
    fn sessions_and_terminals_are_kept_and_deleted_with_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        let session = SessionRow {
            id: 5,
            name: "Proje".into(),
            position: 0,
            layout: "1x3".into(),
        };
        let terminal = TerminalRow {
            id: 7,
            session_id: 5,
            name: String::new(),
            cwd: "/tmp".into(),
            last_command: "uptime".into(),
            position: 0,
        };
        store.send(Op::PutSession(session.clone()));
        store.send(Op::PutTerminal(terminal.clone()));
        store.send(Op::Record {
            session: Some(5),
            command: "uptime".into(),
            time: 1,
        });
        drop(store);

        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.sessions, vec![session]);
        assert_eq!(snapshot.terminals, vec![terminal]);
        store.send(Op::DeleteSession(5));
        drop(store);

        let (store, snapshot) = open(&path);
        assert!(snapshot.sessions.is_empty());
        assert!(snapshot.terminals.is_empty());
        assert_eq!(search(&store, history_scope(Some(5)), "").total, 0);
        // Genel geçmiş silinmez.
        assert_eq!(search(&store, history_scope(None), "").total, 1);
    }

    fn note(id: i64, title: &str, session: Option<i64>) -> Note {
        Note {
            id,
            title: title.into(),
            body: "gövde".into(),
            session,
            updated: 10,
            ..Default::default()
        }
    }

    #[test]
    fn notes_survive_reopen_and_can_be_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        let list = Note {
            kind: NoteKind::Todo,
            items: vec![TodoItem {
                text: "süt".into(),
                done: false,
                due: Some(jiff::civil::date(2026, 1, 2)),
            }],
            order: 7,
            ..note(2, "liste", Some(3))
        };
        store.send(Op::PutNote(note(1, "bir", None)));
        store.send(Op::PutNote(list.clone()));
        store.send(Op::PutNote(note(1, "değişti", None)));
        drop(store);

        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.notes, vec![note(1, "değişti", None), list]);
        store.send(Op::DeleteNote(1));
        drop(store);
        let (_, snapshot) = open(&path);
        assert_eq!(snapshot.notes.len(), 1);
        assert_eq!(snapshot.notes[0].id, 2);
    }

    fn archive(store: &Store, query: &str, page: usize) -> ArchivePage {
        ask(store, |tx| Op::ArchivedNotes(query.into(), page, tx))
    }

    fn archived(id: i64, title: &str, session: Option<i64>) -> Note {
        Note {
            archived: Some(100 + id),
            ..note(id, title, session)
        }
    }

    fn ids(page: &ArchivePage) -> Vec<i64> {
        page.notes.iter().map(|note| note.id).collect()
    }

    #[test]
    fn archive_is_paged_searched_and_left_out_of_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        store.send(Op::PutNote(note(1, "etkin", None)));
        for id in 2..=26 {
            let title = if id % 2 == 0 { "Çilek" } else { "elma" };
            store.send(Op::PutNote(archived(id, title, Some(5))));
        }
        store.send(Op::DeleteSession(5));

        let first = archive(&store, "", 1);
        assert_eq!((first.matching, first.pages()), (25, 3));
        assert_eq!(ids(&first), (17..=26).rev().collect::<Vec<_>>());
        assert!(first.notes.iter().all(|note| note.session.is_none()));
        // Olmayan sayfa yerine son sayfa.
        let last = archive(&store, " ", 9);
        assert_eq!((last.page, ids(&last)), (3, vec![6, 5, 4, 3, 2]));

        let found = archive(&store, "cilek", 2);
        assert_eq!((found.matching, found.page), (13, 2));
        assert_eq!(ids(&found), vec![6, 4, 2]);
        assert_eq!(archive(&store, "etkin", 1).matching, 0);

        // Arşivden çıkan not yeniden bellektedir.
        store.send(Op::PutNote(note(3, "elma", None)));
        assert_eq!(archive(&store, "", 1).matching, 24);
        drop(store);
        let (_, snapshot) = open(&path);
        assert_eq!(
            snapshot.notes,
            vec![note(1, "etkin", None), note(3, "elma", None)]
        );
        assert_eq!(snapshot.last_note, 26);
    }

    #[test]
    fn notes_table_without_newer_columns_is_upgraded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        store.send(Op::PutNote(note(1, "eski", None)));
        drop(store);
        block_on(async {
            let (_db, conn) = connect(Some(&path)).await.unwrap();
            for column in ["archived", "sort_order"] {
                conn.execute(format!("ALTER TABLE notes DROP COLUMN {column}"), ())
                    .await
                    .unwrap();
            }
        });

        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.notes, vec![note(1, "eski", None)]);
        store.send(Op::PutNote(archived(1, "eski", None)));
        assert_eq!(ids(&archive(&store, "", 1)), vec![1]);
    }

    #[test]
    fn deleting_a_session_keeps_and_unlinks_its_notes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        store.send(Op::PutNote(note(1, "a", Some(5))));
        store.send(Op::PutNote(note(2, "b", Some(6))));
        store.send(Op::DeleteSession(5));
        drop(store);

        let (_, snapshot) = open(&path);
        assert_eq!(snapshot.notes.len(), 2);
        assert_eq!(snapshot.notes[0].session, None);
        assert_eq!(snapshot.notes[1].session, Some(6));
    }

    #[test]
    fn full_backup_round_trips_notes() {
        let dir = tempfile::tempdir().unwrap();
        let source = used_store(&dir.path().join("a.db"));
        source.send(Op::PutNote(note(1, "not", Some(7))));
        source.send(Op::PutNote(archived(2, "arşiv", None)));
        let file = dir.path().join("yedek.cnemo");
        export(&source, true).write(&file, None).unwrap();
        let backup = read_backup(&file);
        assert_eq!(backup, export(&source, true));

        let path = dir.path().join("b.db");
        let (store, _) = open(&path);
        store.send(Op::PutNote(note(9, "yerel", None)));
        let safety = dir.path().join("onceki.cnemo");
        restore(&store, &backup, RestoreMode::Replace(safety)).unwrap();
        drop(store);

        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.notes, vec![note(1, "not", Some(7))]);
        assert_eq!(
            archive(&store, "", 1).notes,
            vec![archived(2, "arşiv", None)]
        );
    }

    #[test]
    fn commands_backup_has_no_notes_and_keeps_them_on_replace() {
        let dir = tempfile::tempdir().unwrap();
        let source = used_store(&dir.path().join("a.db"));
        let commands = export(&source, false);
        assert!(commands.personal.is_none());

        let path = dir.path().join("b.db");
        let (store, _) = open(&path);
        store.send(Op::PutNote(note(1, "yerel", Some(7))));
        let safety = dir.path().join("onceki.cnemo");
        restore(&store, &commands, RestoreMode::Replace(safety)).unwrap();
        drop(store);

        let (_, snapshot) = open(&path);
        assert_eq!(snapshot.notes, vec![note(1, "yerel", Some(7))]);
    }

    #[test]
    fn full_backup_without_notes_keeps_them_unlinked() {
        let dir = tempfile::tempdir().unwrap();
        let source = used_store(&dir.path().join("a.db"));
        let mut backup = export(&source, true);
        if let Some(personal) = backup.personal.as_mut() {
            personal.notes = None;
        }

        let path = dir.path().join("b.db");
        let (store, _) = open(&path);
        store.send(Op::PutNote(note(1, "yerel", Some(7))));
        let safety = dir.path().join("onceki.cnemo");
        restore(&store, &backup, RestoreMode::Replace(safety)).unwrap();
        drop(store);

        let (_, snapshot) = open(&path);
        assert_eq!(snapshot.notes, vec![note(1, "yerel", None)]);
    }

    fn chat(id: i64, question: &str) -> Chat {
        Chat {
            id,
            title: "ad".into(),
            messages: vec![Message {
                asked: 5,
                question: question.into(),
                answered: 6,
                answer: "```sh\nls\n```".into(),
                model: "deneme".into(),
            }],
            updated: 6,
        }
    }

    #[test]
    fn chats_survive_reopen_and_can_be_changed_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        store.send(Op::PutChat(chat(1, "bir")));
        store.send(Op::PutChat(chat(2, "iki")));
        store.send(Op::PutChat(chat(1, "değişti")));
        drop(store);
        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.chats, [chat(1, "değişti"), chat(2, "iki")]);
        store.send(Op::DeleteChat(1));
        drop(store);
        assert_eq!(open(&path).1.chats, [chat(2, "iki")]);
    }

    #[test]
    fn full_backup_replaces_chats_and_an_older_one_keeps_them() {
        let dir = tempfile::tempdir().unwrap();
        let source = used_store(&dir.path().join("a.db"));
        source.send(Op::PutChat(chat(1, "yedekteki")));
        let file = dir.path().join("yedek.cnemo");
        export(&source, true).write(&file, None).unwrap();
        let backup = read_backup(&file);
        assert!(export(&source, false).personal.is_none());

        let mut older = backup.clone();
        older.personal.as_mut().unwrap().chats = None;
        for (name, backup, expected) in [
            ("b", backup, chat(1, "yedekteki")),
            ("c", older, chat(9, "yerel")),
        ] {
            let path = dir.path().join(format!("{name}.db"));
            let (store, _) = open(&path);
            store.send(Op::PutChat(chat(9, "yerel")));
            let safety = dir.path().join(format!("{name}.cnemo"));
            restore(&store, &backup, RestoreMode::Replace(safety)).unwrap();
            drop(store);
            assert_eq!(open(&path).1.chats, [expected]);
        }
    }

    fn read_backup(path: &Path) -> Backup {
        match Backup::read(path).unwrap() {
            backup::File::Open(backup) => *backup,
            backup::File::Locked(_) => panic!("parolasız olmalı"),
        }
    }

    fn sealed() -> Sealed {
        Sealed {
            lock: Lock {
                salt: vec![0, 1, 255],
                key: vec![7; 40],
            },
            secrets: vec![SecretRow {
                id: 2,
                data: vec![0, 200, 3],
            }],
        }
    }

    #[test]
    fn vault_is_kept_backed_up_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.db");
        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.vault, None);
        store.send(Op::PutLock(sealed().lock));
        store.send(Op::PutSecret(sealed().secrets[0].clone()));
        store.send(Op::PutSecret(SecretRow {
            id: 3,
            data: vec![1],
        }));
        store.send(Op::DeleteSecret(3));
        assert!(export(&store, false).personal.is_none());
        let file = dir.path().join("yedek.cnemo");
        export(&store, true).write(&file, None).unwrap();
        drop(store);

        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.vault, Some(sealed()));
        store.send(Op::ResetVault);
        drop(store);
        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.vault, None);

        let safety = dir.path().join("onceki.cnemo");
        restore(&store, &read_backup(&file), RestoreMode::Replace(safety)).unwrap();
        drop(store);
        assert_eq!(open(&path).1.vault, Some(sealed()));
    }

    #[test]
    fn cleaning_removes_old_history_and_empties_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.db");
        let (store, _) = open(&path);
        for (command, time) in [("eski", 10), ("yeni", 100)] {
            store.send(Op::Record {
                session: Some(1),
                command: command.into(),
                time,
            });
        }
        let clean = |before| ask(&store, |tx| Op::CleanHistory(before, tx)).unwrap();
        assert_eq!(clean(Some(100)), 2);
        let left = search(&store, history_scope(None), "").hits;
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].command, "yeni");
        let wal = std::fs::metadata(dir.path().join("commands.db-wal"));
        assert_eq!(wal.map_or(0, |meta| meta.len()), 0);
        assert_eq!(clean(None), 2);
        assert_eq!(search(&store, history_scope(Some(1)), "").total, 0);
    }

    #[test]
    fn history_limit_can_be_lowered() {
        let (store, _) = Store::open(None, async_channel::unbounded().0).unwrap();
        for n in 0..5 {
            store.send(Op::Record {
                session: Some(1),
                command: format!("komut {n}"),
                time: n,
            });
        }
        store.send(Op::SetSetting(HISTORY_LIMIT_KEY.into(), "2".into()));
        for session in [None, Some(1)] {
            let found = search(&store, history_scope(session), "");
            assert_eq!(found.total, 2);
            assert!(found.hits.iter().any(|hit| hit.command == "komut 4"));
        }
    }

    #[test]
    fn usage_counts_only_our_own_copies() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "commands.db",
            "commands.db-wal",
            "commands.db.v4.bak",
            "commands.db.v4.bak-wal",
            "cmdnemo-before-restore-2026-12-20-214834.json",
            "cmdnemo-before-restore-2026-12-21-214834.cnemo",
            "commands.db.elle.bak",
            "cmdnemo-full-2026-12-20.cnemo",
            "not.txt",
        ] {
            std::fs::write(dir.path().join(name), "abc").unwrap();
        }
        let usage = usage(&dir.path().join("commands.db")).unwrap();
        assert_eq!(usage.database, 6);
        assert_eq!((usage.copies.len(), usage.copies_size), (4, 12));
    }

    fn export(store: &Store, everything: bool) -> Backup {
        ask(store, |tx| Op::Export(everything, tx)).unwrap()
    }

    fn restore(store: &Store, backup: &Backup, mode: RestoreMode) -> Result<Restored> {
        ask(store, |tx| Op::Restore(Box::new(backup.clone()), mode, tx))
    }

    /// Kullanımı, oturumu ve geçmişi olan bir veritabanı.
    fn used_store(path: &Path) -> Store {
        let (store, _) = open(path);
        let id = put_card(&store, card("benim", "Özel"), vec![template("a", "echo a")]);
        let run = CardRun {
            command: "echo gizli".into(),
            last_used: 5,
            ..Default::default()
        };
        store.send(Op::RecordRun(id, run));
        store.send(Op::MarkUsed(id, 5));
        store.send(Op::PutSession(SessionRow {
            id: 7,
            name: "iş".into(),
            ..Default::default()
        }));
        store.send(Op::PutTerminal(TerminalRow {
            id: 9,
            session_id: 7,
            cwd: "/tmp".into(),
            ..Default::default()
        }));
        store.send(Op::Record {
            session: Some(7),
            command: "echo gizli".into(),
            time: 5,
        });
        store.send(Op::SetSetting("theme".into(), "Ayu Dark".into()));
        store
    }

    #[test]
    fn full_backup_round_trips_and_stops_later_writes() {
        let dir = tempfile::tempdir().unwrap();
        let source = used_store(&dir.path().join("a.db"));
        let file = dir.path().join("yedek.cnemo");
        export(&source, true).write(&file, None).unwrap();
        let backup = read_backup(&file);
        assert_eq!(backup, export(&source, true));

        let path = dir.path().join("b.db");
        let (store, _) = open(&path);
        put_card(&store, card("eski", "x"), vec![template("e", "echo eski")]);
        let before = export(&store, true);
        let safety = dir.path().join("onceki.cnemo");
        restore(&store, &backup, RestoreMode::Replace(safety.clone())).unwrap();
        assert_eq!(read_backup(&safety), before);
        // Ekrandaki eski oturumun geç kalan yazması yok sayılır.
        store.send(Op::DeleteSession(7));
        drop(store);

        let (store, snapshot) = open(&path);
        assert_eq!(snapshot.sessions.len(), 1);
        assert_eq!(export(&store, true), backup);
    }

    #[test]
    fn commands_backup_has_no_personal_data_and_keeps_sessions_when_restored() {
        let dir = tempfile::tempdir().unwrap();
        let store = used_store(&dir.path().join("a.db"));
        let file = dir.path().join("komutlar.cnemo");
        let backup = export(&store, false);
        backup.write(&file, None).unwrap();
        let text = serde_json::to_string(&read_backup(&file)).unwrap();
        assert!(text.contains("echo a") && !text.contains("gizli") && !text.contains("/tmp"));

        put_card(&store, card("yeni", "x"), vec![template("y", "echo y")]);
        let mode = RestoreMode::Replace(dir.path().join("onceki.cnemo"));
        let restored = restore(&store, &backup, mode).unwrap();
        assert_eq!(restored.snapshot.sessions.len(), 1);
        assert_eq!(all_cards(&store).total, backup.cards.len());
        // Kuyruk açık kalır; geçmiş durur.
        assert_eq!(export(&store, true).personal.unwrap().history.len(), 1);
    }

    #[test]
    fn merge_adds_only_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open(&dir.path().join("a.db"));
        let id = put_card(&store, card("benim", "Özel"), vec![template("a", "echo a")]);
        let backup = export(&store, false);
        let total = all_cards(&store).total;
        assert_eq!(
            restore(&store, &backup, RestoreMode::Merge).unwrap().added,
            0
        );

        let tar = card_of_spec(&store, "tar");
        ask(&store, |tx| Op::DeleteCard(tar, tx));
        let mine = detail(&store, id).templates[0].clone();
        let edited = Template {
            command: "echo b".into(),
            ..mine
        };
        ask(&store, |tx| Op::PutTemplate(edited, tx));
        let restored = restore(&store, &backup, RestoreMode::Merge).unwrap();
        assert_eq!(restored.added, 7 + 1);
        assert_eq!(all_cards(&store).total, total);
        let commands: Vec<String> = detail(&store, id)
            .templates
            .into_iter()
            .map(|template| template.command)
            .collect();
        assert_eq!(commands, ["echo b", "echo a"]);
    }

    #[test]
    fn replace_needs_a_safety_copy_first() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open(&dir.path().join("a.db"));
        let total = all_cards(&store).total;
        let nowhere = RestoreMode::Replace(dir.path().join("yok/onceki.cnemo"));
        assert!(restore(&store, &Backup::default(), nowhere).is_err());
        assert_eq!(all_cards(&store).total, total);
    }

    #[test]
    fn copies_old_records_with_side_files() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("New"));
        std::fs::create_dir_all(old.join("yedek")).unwrap();
        std::fs::write(old.join("commands.db"), "a").unwrap();
        std::fs::write(old.join("commands.db-wal"), "b").unwrap();
        copy_records(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("commands.db")).unwrap(), b"a");
        assert_eq!(std::fs::read(new.join("commands.db-wal")).unwrap(), b"b");
        assert_eq!(std::fs::read_dir(&new).unwrap().count(), 2);
        assert!(old.join("commands.db").exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2);
    }
}
