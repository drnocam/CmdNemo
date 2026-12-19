//! Kalıcı katman: Turso (SQLite uyumlu) veritabanı.
//!
//! Arayüz bellekteki modeli kullanır. Yazmalar sırası korunarak tek bir iş
//! parçacığında uygulanır, böylece disk beklemesi arayüzü dondurmaz. Komut ve
//! geçmiş listeleri bellekte tutulmaz; aramalar aynı kuyrukta sorgu olarak çalışır.

use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    sync::mpsc,
    thread::JoinHandle,
};

use anyhow::{Context as _, Result};
use futures_lite::future::block_on;
use turso::{Connection, IntoParams, Row, Value, params};

use crate::{fuzzy, i18n::tr, instance, seed};

/// Geçmişte tutulan en fazla (benzersiz) komut sayısı, genel ve oturum başına.
pub const HISTORY_LIMIT: usize = 1000;
/// Boş sorguda gösterilen en çok kullanılan kayıt sayısı.
pub const TOP_LIMIT: usize = 20;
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryEntry {
    pub command: String,
    /// Unix zamanı (ms).
    pub last_used: i64,
    pub use_count: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionRow {
    pub id: i64,
    pub name: String,
    pub position: i64,
    /// Döşeme düzeni, bkz. layout.rs
    pub layout: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalRow {
    pub id: i64,
    pub session_id: i64,
    /// Boşsa ad kendiliğinden belirlenir.
    pub name: String,
    pub cwd: String,
    pub last_command: String,
    pub position: i64,
}

/// Açılışta bellekte tutulan küçük özet; komut ve geçmiş listeleri yoktur.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// Alfabetik etiketler ve taşıyan komut sayısı. Çok etiketli komut her birinde sayılır.
    pub categories: Vec<(String, usize)>,
    pub settings: Vec<(String, String)>,
    /// Position, id sıralı.
    pub sessions: Vec<SessionRow>,
    /// Position, id sıralı.
    pub terminals: Vec<TerminalRow>,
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

/// Silinen geçmiş kaydı; geri almak için saklanır.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeletedHistory {
    pub global: Option<HistoryEntry>,
    pub sessions: Vec<(i64, HistoryEntry)>,
}

#[derive(Debug)]
pub enum Op {
    /// Kimliği 0 olan kayıt yenidir; kimliği veritabanı verir.
    PutCommand(SavedCommand),
    DeleteCommand(i64),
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
    /// Zaten olanlara dokunmadan ekler; eklenen sayıyı yanıtlar.
    ImportHistory(Vec<HistoryEntry>, async_channel::Sender<usize>),
    SetSetting(String, String),
    PutSession(SessionRow),
    DeleteSession(i64),
    PutTerminal(TerminalRow),
    DeleteTerminal(i64),
    Search(Search, async_channel::Sender<SearchResult>),
    Categories(async_channel::Sender<Vec<(String, usize)>>),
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
            let conn = connect(path).await?;
            migrate(&conn).await.context(tr!("error.schema"))?;
            let snapshot = load(&conn).await.context(tr!("error.load"))?;
            anyhow::Ok((conn, snapshot))
        })?;

        let (tx, rx) = mpsc::channel::<Op>();
        let worker = std::thread::Builder::new()
            .name("db".into())
            .spawn(move || {
                while let Ok(op) = rx.recv() {
                    if let Err(err) = block_on(apply(&conn, op)) {
                        let _ = errors.try_send(format!("{err:#}"));
                    }
                }
            })?;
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

async fn connect(path: Option<&Path>) -> Result<Connection> {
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
    Ok(db.connect()?)
}

async fn migrate(conn: &Connection) -> Result<()> {
    for sql in [
        "CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
        "CREATE TABLE IF NOT EXISTS commands (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            command TEXT NOT NULL,
            description TEXT NOT NULL,
            category TEXT NOT NULL,
            favorite INTEGER NOT NULL,
            use_count INTEGER NOT NULL,
            last_used INTEGER NOT NULL
        )",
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
        // Geçmişteki komutun kayıtlı karşılığı her aramada buradan bulunur.
        "CREATE INDEX IF NOT EXISTS commands_command ON commands (command)",
    ] {
        conn.execute(sql, ()).await?;
    }

    // Hazır komutlar her sürümde bir kez eklenir; silinenler geri gelmez.
    let schema = scalar(
        conn,
        "SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'schema'",
        (),
    )
    .await?;
    let fresh = match schema {
        0 => seed::commands(),
        version @ 1..seed::VERSION => seed::added_after(version),
        _ => return Ok(()),
    };
    atomically(conn, async {
        if matches!(schema, 1 | 2) {
            // Sürüm 3 çoklu etiket getirdi. Eski hazır komutlara yeni etiketleri; etiketi değiştirilmiş olana dokunulmaz.
            for command in seed::commands() {
                let first = tags(&command.category)[0];
                conn.execute(
                    "UPDATE commands SET category = ?1 WHERE command = ?2 AND category = ?3",
                    params![command.category.as_str(), command.command.as_str(), first],
                )
                .await?;
            }
        }
        for mut command in fresh {
            let known = scalar(
                conn,
                "SELECT COUNT(*) FROM commands WHERE command = ?1",
                params![command.command.as_str()],
            )
            .await?;
            if known > 0 {
                continue;
            }
            // Kullanıcının kayıtlarıyla çakışmasın diye kimliği veritabanı verir.
            command.id = 0;
            put_command(conn, &command).await?;
        }
        put_setting(conn, "schema", &seed::VERSION.to_string()).await
    })
    .await
}

async fn load(conn: &Connection) -> Result<Snapshot> {
    Ok(Snapshot {
        categories: categories(conn).await?,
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
        Op::PutCommand(command) => put_command(conn, &command).await?,
        Op::DeleteCommand(id) => {
            conn.execute("DELETE FROM commands WHERE id = ?1", params![id])
                .await?;
        }
        Op::ToggleFavorite(id) => {
            conn.execute(
                "UPDATE commands SET favorite = 1 - favorite WHERE id = ?1",
                params![id],
            )
            .await?;
        }
        Op::MarkUsed(id, time) => {
            conn.execute(
                "UPDATE commands SET use_count = use_count + 1, last_used = ?2 WHERE id = ?1",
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
        Op::ImportHistory(entries, reply) => {
            let added = import_history(conn, &entries).await?;
            let _ = reply.try_send(added);
        }
        Op::SetSetting(key, value) => put_setting(conn, &key, &value).await?,
        Op::PutSession(row) => {
            conn.execute(
                "INSERT OR REPLACE INTO sessions (id, name, position, layout)
                 VALUES (?1, ?2, ?3, ?4)",
                params![row.id, row.name.as_str(), row.position, row.layout.as_str()],
            )
            .await?;
        }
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
                Ok(())
            })
            .await?;
        }
        Op::PutTerminal(row) => {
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
        }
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
    }
    Ok(())
}

async fn put_command(conn: &Connection, c: &SavedCommand) -> Result<()> {
    let category = join_tags(&c.category);
    if c.id == 0 {
        conn.execute(
            "INSERT INTO commands
             (title, command, description, category, favorite, use_count, last_used)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                c.title.as_str(),
                c.command.as_str(),
                c.description.as_str(),
                category.as_str(),
                c.favorite as i64,
                c.use_count,
                c.last_used
            ],
        )
        .await?;
    } else {
        conn.execute(
            "INSERT OR REPLACE INTO commands
             (id, title, command, description, category, favorite, use_count, last_used)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                c.id,
                c.title.as_str(),
                c.command.as_str(),
                c.description.as_str(),
                category.as_str(),
                c.favorite as i64,
                c.use_count,
                c.last_used
            ],
        )
        .await?;
    }
    Ok(())
}

async fn categories(conn: &Connection) -> Result<Vec<(String, usize)>> {
    let rows: Vec<String> =
        select(conn, "SELECT category FROM commands", (), |row| row.get(0)).await?;
    let mut counts = HashMap::new();
    for tag in rows.iter().flat_map(|row| tags(row)) {
        *counts.entry(tag.to_string()).or_insert(0) += 1;
    }
    let mut out: Vec<(String, usize)> = counts.into_iter().collect();
    out.sort_by_cached_key(|(name, _)| fuzzy::fold(name));
    Ok(out)
}

/// Komutu genel geçmişe ve (varsa) oturum geçmişine yazar; sayaçları artırır.
async fn record(conn: &Connection, session: Option<i64>, command: &str, time: i64) -> Result<()> {
    atomically(conn, async {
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
    })
    .await
}

/// Sınır aşılmışsa en eski kayıtları siler.
async fn prune(conn: &Connection, session: Option<i64>) -> Result<()> {
    let limit = HISTORY_LIMIT as i64;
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
        let mut room = HISTORY_LIMIT.saturating_sub(current.max(0) as usize);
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
        } => search_history(conn, query, *session, *since, *min_uses).await,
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
    let total = scalar(conn, "SELECT COUNT(*) FROM commands", ()).await? as usize;
    let order = "ORDER BY use_count DESC, favorite DESC, last_used DESC, title";
    let columns = "id, title, command, description, category, favorite, use_count, last_used";
    let read = |row: &Row| -> turso::Result<Hit> {
        Ok(Hit {
            id: Some(row.get(0)?),
            title: row.get(1)?,
            command: row.get(2)?,
            description: row.get(3)?,
            category: row.get(4)?,
            favorite: row.get::<i64>(5)? != 0,
            use_count: row.get(6)?,
            last_used: row.get(7)?,
            positions: Vec::new(),
        })
    };

    if query.is_empty() {
        let matching = scalar(
            conn,
            format!("SELECT COUNT(*) FROM commands WHERE {clause}"),
            args.clone(),
        )
        .await? as usize;
        let mut hits = select(
            conn,
            &format!("SELECT {columns} FROM commands WHERE {clause} {order} LIMIT {TOP_LIMIT}"),
            args,
            read,
        )
        .await?;
        for hit in &mut hits {
            hit.positions = vec![Vec::new(); 4];
        }
        return Ok(SearchResult {
            hits,
            matching,
            total,
        });
    }

    let rows = select(
        conn,
        &format!("SELECT {columns} FROM commands WHERE {clause} {order}"),
        args,
        read,
    )
    .await?;
    let matches = fuzzy::search(
        query,
        rows.iter().map(|h| {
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

async fn search_history(
    conn: &Connection,
    query: &str,
    session: Option<i64>,
    since: i64,
    min_uses: i64,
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
    let order = "ORDER BY h.use_count DESC, h.last_used DESC, h.command";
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
        })
    };
    // Kayıtlı karşılık en küçük kimlikli kayıttan alınır; böylece satır çoğalmaz.
    let select_sql = format!(
        "SELECT h.command, h.last_used, h.use_count, COALESCE(c.id, 0),
                COALESCE(c.title, ''), COALESCE(c.description, ''),
                COALESCE(c.category, ''), COALESCE(c.favorite, 0)
         FROM {from}
         LEFT JOIN commands c ON c.id = (SELECT MIN(id) FROM commands WHERE command = h.command)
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
        }
    }

    #[test]
    fn persists_across_reopen_and_seeds_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/test.db");
        let (store, first) = open(&path);
        let seeded = seed::commands().len();
        assert_eq!(
            search(&store, Scope::Saved(SavedFilter::All), "").total,
            seeded
        );
        assert!(first.categories.len() > 1);
        for command in seed::commands() {
            store.send(Op::DeleteCommand(command.id));
        }
        let mine = SavedCommand {
            id: 99,
            title: "Işık".into(),
            command: "echo 'it''s'; ls".into(),
            description: "çok\nsatır".into(),
            category: "Özel".into(),
            favorite: true,
            use_count: 3,
            last_used: 42,
        };
        store.send(Op::PutCommand(mine.clone()));
        store.send(Op::SetSetting("theme".into(), "a".into()));
        store.send(Op::SetSetting("theme".into(), "b".into()));
        drop(store);

        let (store, second) = open(&path);
        assert_eq!(second.categories, vec![("Özel".to_string(), 1)]);
        assert!(second.settings.contains(&("theme".into(), "b".into())));
        let all = search(&store, Scope::Saved(SavedFilter::All), "");
        assert_eq!(all.total, 1);
        assert_eq!(all.matching, 1);
        assert_eq!(all.hits.len(), 1);
        assert_eq!(all.hits[0].id, Some(99));
        assert_eq!(all.hits[0].title, "Işık");
        assert_eq!(all.hits[0].description, "çok\nsatır");
        assert_eq!(all.hits[0].use_count, 3);
        assert_eq!(all.hits[0].last_used, 42);
        assert_eq!(
            search(
                &store,
                Scope::Saved(SavedFilter::Category("Yok".into())),
                ""
            )
            .matching,
            0
        );
        assert_eq!(
            search(&store, Scope::Saved(SavedFilter::Favorites), "").matching,
            1
        );
        // Türkçe harfler: ı, ş ile i, s eşleşir.
        assert_eq!(
            search(&store, Scope::Saved(SavedFilter::All), "isik").hits[0].id,
            Some(99)
        );
        assert_eq!(
            search(&store, Scope::Saved(SavedFilter::All), "ışık").matching,
            1
        );

        store.send(Op::ToggleFavorite(99));
        store.send(Op::MarkUsed(99, 77));
        let hit = search(&store, Scope::Saved(SavedFilter::All), "")
            .hits
            .remove(0);
        assert!(!hit.favorite);
        assert_eq!(hit.use_count, 4);
        assert_eq!(hit.last_used, 77);
    }

    #[test]
    fn command_is_found_under_each_of_its_tags() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open(&dir.path().join("test.db"));
        store.send(Op::PutCommand(SavedCommand {
            command: "x".into(),
            category: " Bir,İki Üç ,, Bir".into(),
            ..Default::default()
        }));
        let count = |name: &str| {
            let scope = Scope::Saved(SavedFilter::Category(name.into()));
            search(&store, scope, "").matching
        };
        assert_eq!((count("Bir"), count("İki Üç")), (1, 1));
        // Etiketin bir parçası eşleşmez.
        assert_eq!(count("İki"), 0);
        let categories = ask(&store, Op::Categories);
        assert!(categories.contains(&("Bir".to_string(), 1)));
        assert!(categories.contains(&("İki Üç".to_string(), 1)));
    }

    #[test]
    fn upgrade_from_v2_retags_without_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let (store, _) = open(&path);
        let seeded = seed::commands();
        let find = |text: &str| seeded.iter().find(|c| c.command == text).unwrap().clone();
        // Eski tek etiketli kayıt, etiketi kullanıcıca değiştirilmiş kayıt.
        let mut old = find("echo $?");
        let current = old.category.clone();
        old.category = "Temel".into();
        let mut mine = find("journalctl -f");
        mine.category = "Benim".into();
        store.send(Op::PutCommand(old.clone()));
        store.send(Op::PutCommand(mine.clone()));
        store.send(Op::SetSetting("schema".into(), "2".into()));
        drop(store);

        let (store, _) = open(&path);
        let result = search(&store, Scope::Saved(SavedFilter::All), "");
        assert_eq!(result.total, seeded.len());
        let category = |text: &str| {
            let hits = search(&store, Scope::Saved(SavedFilter::All), text).hits;
            hits.into_iter()
                .find(|h| h.command == text)
                .unwrap()
                .category
        };
        assert_eq!(category("echo $?"), current);
        assert_eq!(category("journalctl -f"), "Benim");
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

    #[test]
    fn keeps_data_from_old_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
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
                "INSERT INTO settings (key, value) VALUES ('schema', '1')",
                "INSERT INTO commands (id, title, command, description, category, favorite, use_count, last_used) VALUES (1, 'Eski', 'echo eski', '', 'Eski', 1, 2, 3)",
                "INSERT INTO history (command, last_used, use_count) VALUES ('ls', 10, 2)",
            ] {
                conn.execute(sql, ()).await.unwrap();
            }
        });

        let (store, snapshot) = open(&path);
        assert!(snapshot.categories.contains(&("Eski".to_string(), 1)));
        // Yeni sürümün hazır komutları eklenir, eskiden silinenler dönmez.
        let added = seed::added_after(1).len();
        let all = search(&store, Scope::Saved(SavedFilter::All), "");
        assert_eq!(all.total, 1 + added);
        assert!(
            snapshot
                .settings
                .contains(&("schema".into(), seed::VERSION.to_string()))
        );
        assert_eq!(
            search(&store, Scope::Saved(SavedFilter::All), "").hits[0].title,
            "Eski"
        );
        assert_eq!(
            search(&store, history_scope(None), "").hits[0].command,
            "ls"
        );
    }
}
