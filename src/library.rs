//! Kayıtlı komutlar, geçmiş ve ayarların model katmanı. Komut ve geçmiş
//! listesi tutmaz: aramalar veritabanı iş parçacığında sorgu olarak çalışır.
//! Her değişiklik kuyruğa yazılır, arayüz `cx.notify()` ile yeniden sorgular.

use std::{
    cmp::Reverse,
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

use async_channel::Receiver;
use cmd_builder_core::{CommandSpec, State};
use gpui_kit::{Context, SharedString};

use crate::backup::Backup;
use crate::cards::{CardDetail, CardRun, Template};
use crate::chats::{Chat, Message};
use crate::db::{
    ArchivePage, DeletedHistory, HistoryEntry, Op, RestoreMode, Restored, SavedCommand, Search,
    SearchResult, SessionRow, Snapshot, Store, TerminalRow,
};
use crate::i18n::tr;
use crate::notes::{self, Note};

pub struct Library {
    store: Store,
    categories: Vec<(String, usize)>,
    settings: HashMap<String, String>,
    specs: Vec<CommandSpec>,
    category_names: Vec<String>,
    notes: Vec<Note>,
    /// Bu süreçte verilen son not kimliği; kimlikler yeniden kullanılmaz.
    next_note: i64,
    /// Sırası önemsizdir; bkz. [`crate::chats::found`].
    chats: Vec<Chat>,
    next_chat: i64,
}

fn next_id(chats: &[Chat]) -> i64 {
    chats.iter().map(|chat| chat.id).max().unwrap_or(0) + 1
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
            specs: with_builtins(snapshot.specs),
            category_names: snapshot.category_names,
            next_note: snapshot.last_note + 1,
            notes: snapshot.notes,
            next_chat: next_id(&snapshot.chats),
            chats: snapshot.chats,
        }
    }

    // ---- Yedek ----

    /// `everything` oturumları, geçmişi ve ayarları da katar.
    pub fn export(&self, everything: bool) -> Receiver<anyhow::Result<Backup>> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::Export(everything, tx));
        rx
    }

    /// Yanıt gelince [`Self::restored`] çağrılmalı.
    pub fn restore(
        &mut self,
        backup: Backup,
        mode: RestoreMode,
    ) -> Receiver<anyhow::Result<Restored>> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::Restore(Box::new(backup), mode, tx));
        rx
    }

    /// Geri yüklenen komutları bellekteki özete alır.
    pub fn restored(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.categories = snapshot.categories;
        self.category_names = snapshot.category_names;
        self.specs = with_builtins(snapshot.specs);
        self.next_note = self.next_note.max(snapshot.last_note + 1);
        self.notes = snapshot.notes;
        self.next_chat = self.next_chat.max(next_id(&snapshot.chats));
        self.chats = snapshot.chats;
        cx.notify();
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

    // ---- Kartlar ----

    /// Kart, şablonları ve son komutları; kart yoksa `None`.
    pub fn load_card(&self, id: i64) -> Receiver<Option<CardDetail>> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::LoadCard(id, tx));
        rx
    }

    /// Kartı ekler (kimliği 0) ya da başlık/açıklama/etiket/tanımını günceller.
    /// `templates` verilen sırayla karta eklenir. Kartın kimliği kanalda döner.
    pub fn save_card(
        &mut self,
        card: SavedCommand,
        templates: Vec<Template>,
        cx: &mut Context<Self>,
    ) -> Receiver<i64> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::PutCard(card, templates, tx));
        self.refresh_categories(cx);
        cx.notify();
        rx
    }

    /// Silinen kart, geri almak için kanalda döner.
    pub fn delete_card(&mut self, id: i64, cx: &mut Context<Self>) -> Receiver<CardDetail> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::DeleteCard(id, tx));
        self.refresh_categories(cx);
        cx.notify();
        rx
    }

    pub fn restore_card(&mut self, detail: CardDetail, cx: &mut Context<Self>) {
        self.store.send(Op::RestoreCard(detail));
        self.refresh_categories(cx);
        cx.notify();
    }

    /// Yeni şablon (kimliği 0) kartın en üstüne eklenir; kimliği kanalda döner.
    pub fn put_template(&mut self, template: Template, cx: &mut Context<Self>) -> Receiver<i64> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::PutTemplate(template, tx));
        cx.notify();
        rx
    }

    pub fn delete_template(&mut self, id: i64, cx: &mut Context<Self>) {
        self.store.send(Op::DeleteTemplate(id));
        cx.notify();
    }

    /// Şablonların yeni sırası (kimlikler, üstten alta). Gecikmeli yazılır.
    pub fn order_templates(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        self.store.send(Op::OrderTemplates(ids));
        cx.notify();
    }

    /// Kartın son komutlarına ekler; aynı komut yinelenmez, en üste çıkar. Gecikmeli yazılır.
    pub fn record_run(&mut self, card_id: i64, run: CardRun, cx: &mut Context<Self>) {
        self.store.send(Op::RecordRun(card_id, run));
        cx.notify();
    }

    pub fn clear_runs(&mut self, card_id: i64, cx: &mut Context<Self>) {
        self.store.send(Op::ClearRuns(card_id));
        cx.notify();
    }

    /// Oluşturucunun son durumunu saklar. Gecikmeli yazılır.
    pub fn put_state(&mut self, card_id: i64, state: &State) {
        let json = serde_json::to_string(state).unwrap_or_default();
        self.store.send(Op::PutState(card_id, json));
    }

    // ---- Notlar ----

    /// Arşivde olmayan notlar. Sıralı değildir; sıralamayı arayüz yapar.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Bugün geçmiş tüm yapılacak maddelerin sayısı.
    pub fn overdue_count(&self) -> usize {
        let today = notes::today();
        self.notes.iter().map(|note| note.overdue(today)).sum()
    }

    /// Arşivin bir sayfası; veritabanı kuyruğu işlenince gelir.
    pub fn archived_notes(&self, query: String, page: usize) -> Receiver<ArchivePage> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::ArchivedNotes(query, page, tx));
        rx
    }

    /// Notu ekler (kimliği 0) ya da aynı kimlikli olanın yerine koyar. Kimliği döner.
    /// `archived` doluysa not bellekten çıkar, yalnız veritabanında durur.
    pub fn save_note(&mut self, mut note: Note, cx: &mut Context<Self>) -> i64 {
        if note.id == 0 {
            note.id = self.next_note;
            self.next_note += 1;
        }
        let id = note.id;
        let slot = self.notes.iter().position(|slot| slot.id == id);
        match (slot, note.archived) {
            (Some(ix), None) => self.notes[ix] = note.clone(),
            (None, None) => self.notes.push(note.clone()),
            (Some(ix), Some(_)) => {
                self.notes.remove(ix);
            }
            (None, Some(_)) => {}
        }
        self.store.send(Op::PutNote(note));
        cx.notify();
        id
    }

    /// Notu listede `target` notunun hemen üstüne ya da altına taşır.
    pub fn move_note(&mut self, id: i64, target: i64, above: bool, cx: &mut Context<Self>) {
        for (id, order) in notes::reordered(&self.notes, id, target, above) {
            if let Some(note) = self.notes.iter_mut().find(|note| note.id == id) {
                note.order = order;
                self.store.send(Op::PutNote(note.clone()));
            }
        }
        cx.notify();
    }

    /// Arşivdeki notu da siler. Geri almak için not [`Self::save_note`] ile aynı kimlikle konur.
    pub fn delete_note(&mut self, id: i64, cx: &mut Context<Self>) {
        self.notes.retain(|note| note.id != id);
        self.store.send(Op::DeleteNote(id));
        cx.notify();
    }

    /// Silinen oturumun notları bağlantısız kalır; veritabanı tarafı oturum silinince yapılır.
    pub fn unlink_notes(&mut self, session: i64, cx: &mut Context<Self>) {
        for note in &mut self.notes {
            if note.session == Some(session) {
                note.session = None;
            }
        }
        cx.notify();
    }

    // ---- Yapay zekâ sohbetleri ----

    pub fn chats(&self) -> &[Chat] {
        &self.chats
    }

    pub fn chat(&self, id: i64) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    /// Sohbeti ekler (kimliği 0) ya da aynı kimlikli olanın yerine koyar. Kimliği döner.
    pub fn save_chat(&mut self, mut chat: Chat, cx: &mut Context<Self>) -> i64 {
        if chat.id == 0 {
            chat.id = self.next_chat;
            self.next_chat += 1;
        }
        let id = chat.id;
        self.store.send(Op::PutChat(chat.clone()));
        match self.chats.iter_mut().find(|slot| slot.id == id) {
            Some(slot) => *slot = chat,
            None => self.chats.push(chat),
        }
        cx.notify();
        id
    }

    /// Geri almak için sohbet [`Self::save_chat`] ile aynı kimlikle konur.
    pub fn delete_chat(&mut self, id: i64, cx: &mut Context<Self>) {
        self.chats.retain(|chat| chat.id != id);
        self.store.send(Op::DeleteChat(id));
        cx.notify();
    }

    /// Soruyu yanıtıyla siler; sohbette başka soru yoksa sohbet de silinir.
    pub fn delete_message(&mut self, id: i64, asked: i64, cx: &mut Context<Self>) {
        let Some(mut chat) = self.chat(id).cloned() else {
            return;
        };
        chat.messages.retain(|message| message.asked != asked);
        if chat.messages.is_empty() {
            self.delete_chat(id, cx);
        } else {
            self.save_chat(chat, cx);
        }
    }

    /// Silinen soruyu yerine koyar. `chat` silmeden önceki hâldir; bu arada sohbete
    /// eklenenler korunur.
    pub fn restore_message(&mut self, chat: &Chat, message: Message, cx: &mut Context<Self>) {
        let mut chat = self.chat(chat.id).cloned().unwrap_or_else(|| Chat {
            messages: Vec::new(),
            ..chat.clone()
        });
        chat.messages.push(message);
        chat.messages.sort_by_key(|message| message.asked);
        self.save_chat(chat, cx);
    }

    // ---- Parametrik tanımlar ve kategoriler ----

    pub fn specs(&self) -> &[CommandSpec] {
        &self.specs
    }

    pub fn spec(&self, id: &str) -> Option<&CommandSpec> {
        self.specs.iter().find(|spec| spec.id == id)
    }

    /// Tanımı ekler ya da aynı kimlikli olanın yerine koyar.
    /// Boş kimlik üretir: `base`, doluysa `base-2`, `base-3`…
    pub fn fresh_spec_id(&self, base: &str) -> String {
        let mut id = base.to_string();
        let mut n = 2;
        while self.spec(&id).is_some() {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }

    pub fn save_spec(&mut self, spec: CommandSpec, cx: &mut Context<Self>) {
        self.store
            .send(Op::PutSpec(spec.id.clone(), spec.to_json()));
        match self.specs.iter_mut().find(|slot| slot.id == spec.id) {
            Some(slot) => *slot = spec,
            None => self.specs.push(spec),
        }
        cx.notify();
    }

    /// Veritabanındaki kaydı siler. Yerleşiğin üzerine yazılmışsa yerleşik geri gelir.
    pub fn delete_spec(&mut self, id: &str, cx: &mut Context<Self>) {
        self.store.send(Op::DeleteSpec(id.to_string()));
        match cmd_builder_core::builtin_specs()
            .into_iter()
            .find(|spec| spec.id == id)
        {
            Some(builtin) => match self.specs.iter_mut().find(|slot| slot.id == id) {
                Some(slot) => *slot = builtin,
                None => self.specs.push(builtin),
            },
            None => self.specs.retain(|spec| spec.id != id),
        }
        cx.notify();
    }

    /// Kullanıcının tanımladığı kategoriler, kendi sırasıyla.
    pub fn category_names(&self) -> &[String] {
        &self.category_names
    }

    pub fn set_category_names(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        self.store.send(Op::SetCategories(names.clone()));
        self.category_names = names;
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

    /// Yanıtı ya da bellekte karşılığı olmayan yazma; kasa bunu kullanır.
    pub fn write(&self, op: Op) {
        self.store.send(op);
    }

    /// Geçmişi ortak listeden ve bütün oturumlardan siler, bkz. [`Op::CleanHistory`].
    pub fn clean_history(
        &mut self,
        before: Option<i64>,
        cx: &mut Context<Self>,
    ) -> Receiver<anyhow::Result<usize>> {
        let (tx, rx) = async_channel::bounded(1);
        self.store.send(Op::CleanHistory(before, tx));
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

/// Yerleşik tanımlar; veritabanındaki aynı kimlikli tanım onların yerine geçer.
fn with_builtins(stored: Vec<CommandSpec>) -> Vec<CommandSpec> {
    let mut specs = cmd_builder_core::builtin_specs();
    for spec in stored {
        match specs.iter_mut().find(|slot| slot.id == spec.id) {
            Some(slot) => *slot = spec,
            None => specs.push(spec),
        }
    }
    specs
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
