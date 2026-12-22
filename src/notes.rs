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
    /// Elle sıralamadaki yeri; büyük olan önce. 0 ise yerine `updated` geçer.
    pub order: i64,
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
    /// Listedeki yeri; bkz. [`Note::order`].
    pub fn rank(&self) -> i64 {
        if self.order == 0 {
            self.updated
        } else {
            self.order
        }
    }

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

    /// "tamamlanan/toplam" madde sayısı.
    pub fn progress(&self) -> String {
        let done = self.items.iter().filter(|item| item.done).count();
        format!("{done}/{}", self.items.len())
    }

    /// Kartta görünen en çok `max` maddenin dizinleri, liste sırasıyla. Yer
    /// yetmezse önce gecikenler, sonra bekleyenler, en son tamamlananlar seçilir.
    pub fn preview_items(&self, max: usize, today: Date) -> Vec<usize> {
        let mut picked: Vec<usize> = (0..self.items.len()).collect();
        picked.sort_by_key(|&ix| {
            let item = &self.items[ix];
            (item.done, !item.is_overdue(today))
        });
        picked.truncate(max);
        picked.sort_unstable();
        picked
    }

    /// Gövdenin kartta görünen en çok `max` dolu satırı ve geride kalanların sayısı.
    pub fn preview_lines(&self, max: usize) -> (Vec<&str>, usize) {
        let mut lines = self.body.lines().filter(|line| !line.trim().is_empty());
        let shown = lines.by_ref().take(max).collect();
        (shown, lines.count())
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

/// Önce geçmiş maddesi olanlar, sonra kullanıcının sırası; yeni not üsttedir.
pub fn sorted(notes: &[Note], today: Date) -> Vec<&Note> {
    let mut sorted: Vec<&Note> = notes.iter().collect();
    sorted.sort_by_key(|note| {
        (
            Reverse(note.overdue(today) > 0),
            Reverse(note.rank()),
            Reverse(note.id),
        )
    });
    sorted
}

/// Notu `target` notunun hemen üstüne (`above`) ya da altına taşır. Yeri değişen
/// notların kimliğini ve yeni `order` değerini döner; ötekiler olduğu gibi kalır.
pub fn reordered(notes: &[Note], id: i64, target: i64, above: bool) -> Vec<(i64, i64)> {
    let mut list: Vec<&Note> = notes.iter().collect();
    list.sort_by_key(|note| (Reverse(note.rank()), Reverse(note.id)));
    let ranks: Vec<i64> = list.iter().map(|note| note.rank()).collect();
    let Some(from) = list.iter().position(|note| note.id == id) else {
        return Vec::new();
    };
    let moved = list.remove(from);
    let Some(to) = list.iter().position(|note| note.id == target) else {
        return Vec::new();
    };
    list.insert(if above { to } else { to + 1 }, moved);

    // Yerlerin değerleri korunur; eşit olanlar alttan yukarı ayrıştırılır.
    let mut below = 0;
    let mut changed = Vec::new();
    for (note, rank) in list.iter().zip(ranks).rev() {
        below = rank.max(below + 1);
        if note.rank() != below {
            changed.push((note.id, below));
        }
    }
    changed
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
    fn moved_notes_keep_the_rest_in_order() {
        let mut notes = vec![
            todo(1, 5, Vec::new()),
            todo(2, 5, Vec::new()),
            todo(3, 9, Vec::new()),
            todo(4, 0, Vec::new()),
        ];
        let mut go = |id, target, above| {
            for (id, order) in reordered(&notes, id, target, above) {
                notes.iter_mut().find(|n| n.id == id).unwrap().order = order;
            }
            let ids: Vec<i64> = sorted(&notes, date(2026, 5, 10))
                .iter()
                .map(|n| n.id)
                .collect();
            ids
        };
        assert_eq!(go(1, 2, true), [3, 1, 2, 4]);
        assert_eq!(go(3, 1, false), [1, 3, 2, 4]);
        // Aradaki not süzgeçle gizliyken iki sıra birden atlanır.
        assert_eq!(go(4, 3, true), [1, 4, 3, 2]);
        assert_eq!(go(1, 2, false), [4, 3, 2, 1]);
        assert_eq!(go(1, 99, true), [4, 3, 2, 1]);
    }

    #[test]
    fn cards_show_the_start_of_long_notes() {
        let today = date(2026, 5, 10);
        let list = todo(
            1,
            0,
            vec![
                item("bitti", true, None),
                item("bekleyen", false, None),
                item("biten geciken", true, Some(date(2026, 5, 1))),
                item("öteki", false, None),
                item("geciken", false, Some(date(2026, 5, 1))),
            ],
        );
        assert_eq!(list.preview_items(1, today), [4]);
        assert_eq!(list.preview_items(2, today), [1, 4]);
        assert_eq!(list.preview_items(4, today), [0, 1, 3, 4]);
        assert_eq!(list.preview_items(9, today), [0, 1, 2, 3, 4]);
        assert_eq!(list.progress(), "2/5");

        let text = Note {
            body: "bir\n\n  iki\n \nüç\ndört\n".into(),
            ..Default::default()
        };
        assert_eq!(text.preview_lines(2), (vec!["bir", "  iki"], 2));
        assert_eq!(text.preview_lines(4).1, 0);
        assert_eq!(Note::default().preview_lines(4), (vec![], 0));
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
