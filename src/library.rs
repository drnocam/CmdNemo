//! Kayıtlı komutlar, geçmiş ve ayarların model katmanı. Komut ve geçmiş
//! listesi tutmaz: aramalar veritabanı iş parçacığında sorgu olarak çalışır.
//! Her değişiklik kuyruğa yazılır, arayüz `cx.notify()` ile yeniden sorgular.

use std::{
    cmp::Reverse,
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

use async_channel::Receiver;
use gpui_kit::{Context, SharedString};

use crate::db::{
    DeletedHistory, HistoryEntry, Op, SavedCommand, Search, SearchResult, SessionRow, Snapshot,
    Store, TerminalRow,
};
use crate::i18n::tr;

pub struct Library {
    store: Store,
    categories: Vec<(String, usize)>,
    settings: HashMap<String, String>,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

impl Library {
    pub fn new(store: Store, snapshot: Snapshot) -> Self {
        Self {
            store,
            categories: snapshot.categories,
            settings: snapshot.settings.into_iter().collect(),
        }
    }

    /// Arama sonucu, veritabanı kuyruğu işlenince gelir.
    pub fn search(&self, search: Search) -> Receiver<SearchResult> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::Search(search, tx));
        rx
    }

    /// Alfabetik etiketler ve taşıyan komut sayısı (son tazelemeye göre).
    pub fn categories(&self) -> Vec<(String, usize)> {
        self.categories.clone()
    }

    /// Komutu ekler ya da günceller. Kimliği 0 olan kayıt yenidir.
    pub fn save(&mut self, command: SavedCommand, cx: &mut Context<Self>) {
        self.store.send(Op::PutCommand(command));
        self.refresh_categories(cx);
        cx.notify();
    }

    pub fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        self.store.send(Op::DeleteCommand(id));
        self.refresh_categories(cx);
        cx.notify();
    }

    pub fn toggle_favorite(&mut self, id: i64, cx: &mut Context<Self>) {
        self.store.send(Op::ToggleFavorite(id));
        cx.notify();
    }

    pub fn mark_used(&mut self, id: i64, cx: &mut Context<Self>) {
        self.store.send(Op::MarkUsed(id, now()));
        cx.notify();
    }

    /// Çalıştırılan komutu geçmişe alır. Boşlukla başlayan komutlar,
    /// kabuklardaki alışkanlığa uyarak kaydedilmez.
    pub fn record(&mut self, session: Option<i64>, command: &str, cx: &mut Context<Self>) {
        if command.starts_with(char::is_whitespace) || command.trim().is_empty() {
            return;
        }
        self.store.send(Op::Record {
            session,
            command: command.trim_end().to_string(),
            time: now(),
        });
        cx.notify();
    }

    /// Silinen geçmiş kaydı, geri almak için yanıt kanalında döner.
    pub fn delete_history(
        &mut self,
        command: &str,
        cx: &mut Context<Self>,
    ) -> Receiver<DeletedHistory> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::DeleteHistory(command.to_string(), tx));
        cx.notify();
        rx
    }

    pub fn restore_history(&mut self, deleted: DeletedHistory, cx: &mut Context<Self>) {
        self.store.send(Op::RestoreHistory(deleted));
        cx.notify();
    }

    pub fn clear_history(&mut self, session: Option<i64>, cx: &mut Context<Self>) {
        self.store.send(Op::ClearHistory(session));
        cx.notify();
    }

    /// Kabuk geçmişini (eskiden yeniye) katar. Eklenen komut sayısı kanalda döner.
    /// Zamanı bilinmeyen kayıtlar bilinenlerin gerisine yerleşir.
    pub fn import(
        &mut self,
        lines: Vec<(String, Option<i64>)>,
        cx: &mut Context<Self>,
    ) -> Receiver<usize> {
        let mut merged: HashMap<String, HistoryEntry> = HashMap::new();
        for (ix, (command, seconds)) in lines.into_iter().enumerate() {
            if command.starts_with(char::is_whitespace) || command.trim().is_empty() {
                continue;
            }
            let time = seconds.map_or(ix as i64, |s| s * 1000);
            let entry = merged
                .entry(command.trim_end().to_string())
                .or_insert_with_key(|command| HistoryEntry {
                    command: command.clone(),
                    last_used: time,
                    use_count: 0,
                });
            entry.last_used = entry.last_used.max(time);
            entry.use_count += 1;
        }
        let mut entries: Vec<HistoryEntry> = merged.into_values().collect();
        entries.sort_by_key(|e| Reverse(e.last_used));

        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::ImportHistory(entries, tx));
        cx.notify();
        rx
    }

    pub fn put_session(&self, row: SessionRow) {
        self.store.send(Op::PutSession(row));
    }

    pub fn delete_session(&self, id: i64) {
        self.store.send(Op::DeleteSession(id));
    }

    pub fn put_terminal(&self, row: TerminalRow) {
        self.store.send(Op::PutTerminal(row));
    }

    pub fn delete_terminal(&self, id: i64) {
        self.store.send(Op::DeleteTerminal(id));
    }

    /// Etiket sayılarını veritabanından yeniden okur; değişmişse arayüzü tazeler.
    fn refresh_categories(&self, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::Categories(tx));
        cx.spawn(async move |this, cx| {
            if let Ok(categories) = rx.recv().await {
                let _ = this.update(cx, |library, cx| {
                    if library.categories != categories {
                        library.categories = categories;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn setting(&self, key: &str) -> Option<&str> {
        self.settings.get(key).map(String::as_str)
    }

    pub fn set_setting(&mut self, key: &str, value: impl ToString) {
        let value = value.to_string();
        if self.setting(key) != Some(&value) {
            self.store.send(Op::SetSetting(key.into(), value.clone()));
            self.settings.insert(key.into(), value);
        }
    }

    /// Kapanıştan önce bekleyen yazmaları tamamlar.
    pub fn flush(&mut self) {
        self.store.flush();
    }
}

/// "3 dk önce" biçiminde kısa süre.
pub fn ago(time: i64, now: i64) -> SharedString {
    let minutes = (now - time).max(0) / 60_000;
    match minutes {
        // İçe aktarılan, zamanı bilinmeyen kayıtlar.
        _ if time < 1_000_000_000 => tr!("time.old"),
        0 => tr!("time.now"),
        1..60 => tr!("time.minutes", n = minutes),
        60..1440 => tr!("time.hours", n = minutes / 60),
        1440..43200 => tr!("time.days", n = minutes / 1440),
        43200..525600 => tr!("time.months", n = minutes / 43200),
        _ => tr!("time.years", n = minutes / 525600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_picks_a_readable_unit() {
        let now = 1_800_000_000_000;
        let minute = 60_000;
        // Dil süreç genelindedir; testlerde yalnız burada değiştirilir.
        rust_i18n::set_locale("en");
        assert_eq!(ago(now - 59 * minute, now), "59 min ago");
        rust_i18n::set_locale("tr");
        assert_eq!(ago(now, now), "az önce");
        assert_eq!(ago(now + 5000, now), "az önce");
        assert_eq!(ago(now - 59 * minute, now), "59 dk önce");
        assert_eq!(ago(now - 60 * minute, now), "1 sa önce");
        assert_eq!(ago(now - 1440 * minute, now), "1 gün önce");
        assert_eq!(ago(now - 366 * 1440 * minute, now), "1 yıl önce");
        assert_eq!(ago(42, now), "eski");
    }
}
