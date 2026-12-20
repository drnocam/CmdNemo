//! Komut kartları: bir kart, şablonları ve son çalışanlarıyla birlikte.

use cmd_builder_core::Source;
use serde::{Deserialize, Serialize};

use crate::db::SavedCommand;

/// Kart başına tutulan son çalıştırılan/kopyalanan komut sayısı.
pub const RUN_LIMIT: usize = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Template {
    /// 0 ise yeni; kimliği veritabanı verir ve kartın en üstüne yerleşir.
    pub id: i64,
    pub card_id: i64,
    pub title: String,
    pub description: String,
    pub command: String,
    pub source: Source,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardRun {
    pub command: String,
    pub source: Source,
    /// Unix zamanı (ms).
    pub last_used: i64,
    /// Çalıştırılmadı, yalnız kopyalandı.
    pub copied: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardDetail {
    pub card: SavedCommand,
    /// Kullanıcının sırasıyla.
    pub templates: Vec<Template>,
    /// Yeniden eskiye, en fazla [`RUN_LIMIT`].
    pub runs: Vec<CardRun>,
}
