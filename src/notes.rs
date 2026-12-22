//! Notlar: metin notları ve yapılacaklar listeleri. Bir not isteğe bağlı olarak
//! bir oturuma bağlanır. Notlar bellekte tutulur; sıralama ve arama burada yapılır.
//! Arşivdekiler belleğe alınmaz, veritabanından sayfa sayfa okunur.

use std::{cmp::Reverse, iter};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::fuzzy;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteKind {
    #[default]
    Text,
    Todo,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoItem {
    pub text: String,
    pub done: bool,
    /// Hedef tarih; yoksa madde süresiz.
    pub due: Option<Date>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub id: i64,
    pub kind: NoteKind,
    pub title: String,
    pub body: String,
    /// Yalnız yapılacaklar listesinde dolu.
    pub items: Vec<TodoItem>,
    /// `None`: tüm oturumlar için geçerli.
    pub session: Option<i64>,
    /// Son düzenleme zamanı (ms).
    pub updated: i64,
    /// Arşive kaldırılma zamanı (ms); `None`: arşivde değil.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<i64>,
}

impl TodoItem {
    /// Tamamlanmamış ve hedef tarihi geçmiş. Bugün olan tarih geçmiş sayılmaz.
    pub fn is_overdue(&self, today: Date) -> bool {
        !self.done && self.due.is_some_and(|due| due < today)
    }
}

impl Note {
    /// Geçmiş maddelerin sayısı; metin notlarında her zaman 0.
    pub fn overdue(&self, today: Date) -> usize {
        match self.kind {
            NoteKind::Text => 0,
            NoteKind::Todo => self
                .items
                .iter()
                .filter(|item| item.is_overdue(today))
                .count(),
        }
    }

    /// Başlık, gövde ve madde metinlerinde büyük/küçük harf ve Türkçe harf
    /// farkı gözetmeden geçiyorsa `true`. Boş sorgu her notla eşleşir.
    pub fn matches(&self, query: &str) -> bool {
        let query = fuzzy::fold(query.trim());
        if query.is_empty() {
            return true;
        }
        iter::once(self.title.as_str())
            .chain(iter::once(self.body.as_str()))
            .chain(self.items.iter().map(|item| item.text.as_str()))
            .any(|text| fuzzy::fold(text).contains(&query))
    }
}

/// Bugünün yerel tarihi.
pub fn today() -> Date {
    jiff::ZonedDateTime::now().date()
}

/// Önce geçmiş maddesi olanlar, sonra son düzenlemeye göre (yenisi önce).
pub fn sorted(notes: &[Note], today: Date) -> Vec<&Note> {
    let mut sorted: Vec<&Note> = notes.iter().collect();
    sorted.sort_by_key(|note| {
        (
            Reverse(note.overdue(today) > 0),
            Reverse(note.updated),
            Reverse(note.id),
        )
    });
    sorted
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn item(text: &str, done: bool, due: Option<Date>) -> TodoItem {
        TodoItem {
            text: text.into(),
            done,
            due,
        }
    }

    fn todo(id: i64, updated: i64, items: Vec<TodoItem>) -> Note {
        Note {
            id,
            kind: NoteKind::Todo,
            title: format!("liste {id}"),
            items,
            updated,
            ..Default::default()
        }
    }

    #[test]
    fn overdue_is_before_today_and_not_done() {
        let today = date(2026, 5, 10);
        assert!(item("a", false, Some(date(2026, 5, 9))).is_overdue(today));
        assert!(!item("b", false, Some(today)).is_overdue(today));
        assert!(!item("c", true, Some(date(2026, 5, 1))).is_overdue(today));
        assert!(!item("d", false, None).is_overdue(today));
    }

    #[test]
    fn text_notes_are_never_overdue_and_todos_count_items() {
        let today = date(2026, 5, 10);
        let text = Note {
            body: "eski".into(),
            items: vec![item("a", false, Some(date(2026, 1, 1)))],
            ..Default::default()
        };
        assert_eq!(text.overdue(today), 0);
        let list = todo(
            1,
            0,
            vec![
                item("a", false, Some(date(2026, 1, 1))),
                item("b", false, Some(today)),
                item("c", true, Some(date(2026, 1, 1))),
                item("d", false, Some(date(2026, 1, 2))),
            ],
        );
        assert_eq!(list.overdue(today), 2);
    }

    #[test]
    fn overdue_notes_come_first_then_newest() {
        let today = date(2026, 5, 10);
        let late = todo(1, 100, vec![item("a", false, Some(date(2026, 5, 1)))]);
        let fresh = todo(2, 300, Vec::new());
        let old = todo(3, 50, Vec::new());
        let newer_late = todo(4, 200, vec![item("b", false, Some(date(2026, 5, 2)))]);
        let notes = vec![old, fresh, late, newer_late];
        let ids: Vec<i64> = sorted(&notes, today).iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![4, 1, 2, 3]);
    }

    #[test]
    fn same_time_is_broken_by_id() {
        let today = date(2026, 5, 10);
        let notes = vec![todo(1, 5, Vec::new()), todo(2, 5, Vec::new())];
        let ids: Vec<i64> = sorted(&notes, today).iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![2, 1]);
    }

    #[test]
    fn matching_ignores_case_and_turkish_letters() {
        let note = Note {
            title: "Market Listesi".into(),
            body: "Çilek ve şeker".into(),
            items: vec![item("Süt al", false, None)],
            ..Default::default()
        };
        assert!(note.matches(""));
        assert!(note.matches("  market "));
        assert!(note.matches("CILEK"));
        assert!(note.matches("sut"));
        assert!(note.matches("ŞEKER"));
        assert!(!note.matches("elma"));
    }
}
