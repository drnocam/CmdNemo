//! Terminal ızgarası: hangi terminal hangi gözde, hangisi etkin.
//! gpui'den bağımsız; yalnız terminal kimliklerini (i64) tutar.

use std::fmt;
use std::str::FromStr;

/// Izgara boyutunun üst sınırı (satır ve sütun ayrı ayrı).
pub const MAX: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    rows: usize,
    cols: usize,
    /// Satır satır, `rows * cols` uzunlukta.
    slots: Vec<Option<i64>>,
    /// Etkin göz; klavye girdisi ve yeni terminaller buraya gider.
    active: usize,
    /// Bölünmüş ızgaranın önünde tek başına duran sekme; ızgara arkada bozulmadan
    /// bekler. 1x1 düzende hep `None`, hiçbir zaman gözlerden birindeki terminal değil.
    solo: Option<i64>,
}

/// Metin biçimi bozuksa döner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseError;

impl Default for Layout {
    fn default() -> Self {
        Self {
            rows: 1,
            cols: 1,
            slots: vec![None],
            active: 0,
            solo: None,
        }
    }
}

impl Layout {
    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn slots(&self) -> &[Option<i64>] {
        &self.slots
    }

    pub fn active(&self) -> usize {
        self.active
    }

    /// Izgara birden çok gözden oluşuyor.
    pub fn is_split(&self) -> bool {
        self.slots.len() > 1
    }

    /// Izgaranın önünde tek başına gösterilen terminal.
    pub fn solo(&self) -> Option<i64> {
        self.solo
    }

    /// Öndeki sekmeyi bırakıp ızgaraya döner.
    pub fn show_split(&mut self) {
        self.solo = None;
    }

    /// Klavye girdisini alan terminal: öndeki sekme, yoksa etkin göz.
    pub fn focused(&self) -> Option<i64> {
        self.solo
            .or_else(|| self.slots.get(self.active).copied().flatten())
    }

    pub fn slot_of(&self, id: i64) -> Option<usize> {
        self.slots.iter().position(|s| *s == Some(id))
    }

    /// Şu anda ekranda; ızgara arkada beklerken içindekiler görünmez.
    pub fn is_visible(&self, id: i64) -> bool {
        match self.solo {
            Some(solo) => solo == id,
            None => self.slot_of(id).is_some(),
        }
    }

    /// Izgarayı yeniden boyutlandırır. Gözlerdeki terminaller satır sırasıyla
    /// yeni gözlere geçer, öndeki sekme de onlara katılır; sığmazsa etkin
    /// terminal son gözde kalır. Boş gözler `order` içindeki yerleşmemiş
    /// terminallerle dolar.
    pub fn set_grid(&mut self, rows: usize, cols: usize, order: &[i64]) {
        let rows = rows.clamp(1, MAX);
        let cols = cols.clamp(1, MAX);
        let cap = rows * cols;

        let visible: Vec<i64> = self
            .slots
            .iter()
            .copied()
            .chain([self.solo])
            .flatten()
            .collect();
        let focused = self.focused();
        let mut keep: Vec<i64> = visible.iter().take(cap).copied().collect();
        if let Some(f) = focused {
            // Etkin terminal sığmadıysa son gözün yerine geçer.
            if visible.contains(&f) && !keep.contains(&f) {
                keep[cap - 1] = f;
            }
        }

        let mut unplaced: Vec<i64> = Vec::new();
        for &id in order {
            if !keep.contains(&id) && !unplaced.contains(&id) {
                unplaced.push(id);
            }
        }

        let mut slots: Vec<Option<i64>> = vec![None; cap];
        for (dst, id) in slots.iter_mut().zip(&keep) {
            *dst = Some(*id);
        }
        let mut rest = unplaced.into_iter();
        for dst in slots.iter_mut().filter(|s| s.is_none()) {
            match rest.next() {
                Some(id) => *dst = Some(id),
                None => break,
            }
        }

        self.active = focused
            .and_then(|f| slots.iter().position(|s| *s == Some(f)))
            .unwrap_or(0);
        self.rows = rows;
        self.cols = cols;
        self.slots = slots;
        self.solo = None;
    }

    pub fn focus(&mut self, slot: usize) {
        if slot < self.slots.len() {
            self.active = slot;
        }
    }

    /// Terminali gösterir: zaten bir gözdeyse o göz etkinleşir. Değilse
    /// bölünmüş ızgaranın önüne tek başına gelir; 1x1'de gözü alır.
    pub fn show(&mut self, id: i64) {
        self.solo = None;
        match self.slot_of(id) {
            Some(s) => self.active = s,
            None if self.is_split() => self.solo = Some(id),
            None => self.slots[0] = Some(id),
        }
    }

    /// Yeni açılan terminal: ızgara görünüyorsa önce etkin göz boşsa oraya,
    /// yoksa ilk boş göze; boş göz yoksa `show` gibi davranır.
    pub fn add(&mut self, id: i64) {
        if self.solo.is_some() || self.slot_of(id).is_some() {
            self.show(id);
        } else if self.slots[self.active].is_none() {
            self.slots[self.active] = Some(id);
        } else if let Some(free) = self.slots.iter().position(Option::is_none) {
            self.slots[free] = Some(id);
            self.active = free;
        } else {
            self.show(id);
        }
    }

    /// Sürükle-bırak: `id` başka gözdeyse iki göz yer değiştirir, değilse
    /// hedef gözdeki terminalin yerine geçer. Etkin göz `slot` olur.
    pub fn place(&mut self, id: i64, slot: usize) {
        if slot >= self.slots.len() {
            return;
        }
        match self.slot_of(id) {
            Some(src) => self.slots.swap(src, slot),
            None => self.slots[slot] = Some(id),
        }
        self.active = slot;
        self.solo = None;
    }

    /// Gözdeki terminali sekmelere döndürür; tümüyle boşalan satır ve sütunlar
    /// kapanır, tek terminal kalınca bölünme biter.
    pub fn detach(&mut self, id: i64) {
        let Some(slot) = self.slot_of(id).filter(|_| self.is_split()) else {
            return;
        };
        let active = self.slots[self.active].filter(|active| *active != id);
        self.slots[slot] = None;
        let filled = |row: usize, col: usize| self.slots[row * self.cols + col].is_some();
        let rows: Vec<usize> = (0..self.rows)
            .filter(|&row| (0..self.cols).any(|col| filled(row, col)))
            .collect();
        let cols: Vec<usize> = (0..self.cols)
            .filter(|&col| (0..self.rows).any(|row| filled(row, col)))
            .collect();
        if rows.is_empty() {
            // Izgaradaki tek terminaldi; kendisi sıradan bir sekme olarak kalır.
            *self = Self {
                slots: vec![Some(self.solo.unwrap_or(id))],
                ..Self::default()
            };
            return;
        }
        let slots: Vec<_> = rows
            .iter()
            .flat_map(|row| cols.iter().map(move |col| (row, col)))
            .map(|(row, col)| self.slots[row * self.cols + col])
            .collect();
        (self.rows, self.cols, self.slots) = (rows.len(), cols.len(), slots);
        self.active = active
            .and_then(|active| self.slot_of(active))
            .or_else(|| self.slots.iter().position(Option::is_some))
            .unwrap_or(0);
        if !self.is_split()
            && let Some(solo) = self.solo.take()
        {
            self.slots[0] = Some(solo);
        }
    }

    /// Terminali düzenden çıkarır. 1x1 ise `order` içindeki komşusu
    /// (sonrakini, yoksa öncekini) gözü doldurmak için konur.
    pub fn remove(&mut self, id: i64, order: &[i64]) {
        if self.solo == Some(id) {
            self.solo = None;
            return;
        }
        let Some(s) = self.slot_of(id) else {
            return;
        };
        if self.slots.len() == 1 {
            let neighbor = order
                .iter()
                .position(|&x| x == id)
                .and_then(|p| {
                    order
                        .get(p + 1)
                        .or_else(|| p.checked_sub(1).and_then(|q| order.get(q)))
                })
                .copied();
            self.slots[0] = neighbor;
            return;
        }
        self.slots[s] = None;
        if self.active == s
            && let Some(first) = self.slots.iter().position(Option::is_some)
        {
            self.active = first;
        }
    }

    /// Terminal başka oturuma gidiyor: gözü de kapanır.
    pub fn take_out(&mut self, id: i64, order: &[i64]) {
        self.detach(id);
        self.remove(id, order);
    }

    /// Bilinmeyen ve yinelenen kimlikleri gözlerden çıkarır (yüklemede).
    pub fn retain(&mut self, known: &[i64]) {
        let mut seen: Vec<i64> = Vec::new();
        for slot in self.slots.iter_mut() {
            if let Some(id) = *slot {
                if known.contains(&id) && !seen.contains(&id) {
                    seen.push(id);
                } else {
                    *slot = None;
                }
            }
        }
        self.solo = self
            .solo
            .filter(|id| self.slots.len() > 1 && known.contains(id) && !seen.contains(id));
    }
}

/// Biçim: `"satır x sütun : etkin göz : gözler"`, örn. `"2x3:1:4,_,7,_,_,9"`.
/// Izgaranın önünde bir sekme varsa sona eklenir: `"1x2:0:4,7:9"`.
impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}:{}:", self.rows, self.cols, self.active)?;
        for (i, slot) in self.slots.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            match slot {
                Some(id) => write!(f, "{id}")?,
                None => f.write_str("_")?,
            }
        }
        if let Some(solo) = self.solo {
            write!(f, ":{solo}")?;
        }
        Ok(())
    }
}

impl FromStr for Layout {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let mut parts = text.split(':');
        let (Some(dims), Some(active), Some(cells), solo, None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(ParseError);
        };
        let solo: Option<i64> = solo
            .map(|id| id.parse().map_err(|_| ParseError))
            .transpose()?;

        let (r, c) = dims.split_once('x').ok_or(ParseError)?;
        let rows: usize = r.parse().map_err(|_| ParseError)?;
        let cols: usize = c.parse().map_err(|_| ParseError)?;
        if !(1..=MAX).contains(&rows) || !(1..=MAX).contains(&cols) {
            return Err(ParseError);
        }
        let active: usize = active.parse().map_err(|_| ParseError)?;

        let slots = cells
            .split(',')
            .map(|cell| {
                if cell == "_" {
                    Ok(None)
                } else {
                    cell.parse::<i64>().map(Some).map_err(|_| ParseError)
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        if slots.len() != rows * cols || active >= slots.len() {
            return Err(ParseError);
        }

        if solo.is_some() && slots.len() == 1 {
            return Err(ParseError);
        }

        let mut ids: Vec<i64> = slots.iter().copied().chain([solo]).flatten().collect();
        ids.sort_unstable();
        if ids.windows(2).any(|w| w[0] == w[1]) {
            return Err(ParseError);
        }

        Ok(Self {
            rows,
            cols,
            slots,
            active,
            solo,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(rows: usize, cols: usize, slots: &[Option<i64>], active: usize) -> Layout {
        Layout {
            rows,
            cols,
            slots: slots.to_vec(),
            active,
            solo: None,
        }
    }

    #[test]
    fn default_is_empty_1x1() {
        let l = Layout::default();
        assert_eq!((l.rows(), l.cols(), l.active()), (1, 1, 0));
        assert_eq!(l.slots(), &[None]);
        assert_eq!(l.focused(), None);
    }

    #[test]
    fn focused_and_visibility() {
        let l = grid(1, 2, &[Some(5), Some(7)], 1);
        assert_eq!(l.focused(), Some(7));
        assert_eq!(l.slot_of(5), Some(0));
        assert_eq!(l.slot_of(9), None);
        assert!(l.is_visible(7));
        assert!(!l.is_visible(9));
    }

    #[test]
    fn set_grid_moves_visible_in_row_order() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.set_grid(2, 2, &[1, 2, 3]);
        assert_eq!(l.slots(), &[Some(1), Some(2), Some(3), None]);
        assert_eq!(l.active(), 0);
    }

    #[test]
    fn set_grid_keeps_active_when_overflowing() {
        // 3 görünen, 1x2'ye sığmıyor; etkin (3) son gözün yerine geçer.
        let mut l = grid(1, 3, &[Some(1), Some(2), Some(3)], 2);
        l.set_grid(1, 2, &[1, 2, 3]);
        assert_eq!(l.slots(), &[Some(1), Some(3)]);
        assert_eq!(l.active(), 1);
    }

    #[test]
    fn set_grid_fills_empty_from_order_and_clamps() {
        let mut l = Layout::default();
        l.set_grid(9, 0, &[4, 5]);
        assert_eq!((l.rows(), l.cols()), (MAX, 1));
        assert_eq!(l.slots(), &[Some(4), Some(5), None]);
        assert_eq!(l.active(), 0);
    }

    #[test]
    fn set_grid_active_follows_or_resets() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 1);
        l.set_grid(2, 1, &[1, 2]);
        assert_eq!(l.focused(), Some(2));
        let mut l = grid(1, 1, &[Some(9)], 0);
        l.set_grid(1, 2, &[9]);
        assert_eq!(l.active(), 0);
    }

    #[test]
    fn focus_ignores_out_of_range() {
        let mut l = grid(1, 2, &[None, None], 0);
        l.focus(1);
        assert_eq!(l.active(), 1);
        l.focus(5);
        assert_eq!(l.active(), 1);
    }

    #[test]
    fn show_focuses_existing_or_goes_in_front() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.show(2);
        assert_eq!((l.active(), l.slots()), (1, &[Some(1), Some(2)][..]));
        l.show(3);
        // Izgara bozulmaz; yalnız 3 görünür ve klavyeyi alır.
        assert_eq!(l.slots(), &[Some(1), Some(2)]);
        assert_eq!((l.solo(), l.focused()), (Some(3), Some(3)));
        assert!(l.is_visible(3) && !l.is_visible(2));
        l.show_split();
        assert_eq!(l.focused(), Some(2));

        let mut l = grid(1, 1, &[Some(1)], 0);
        l.show(2);
        assert_eq!((l.slots(), l.solo()), (&[Some(2)][..], None));
    }

    #[test]
    fn detach_closes_the_slot_and_ends_a_split_of_one() {
        let mut l = grid(1, 3, &[Some(1), Some(2), Some(3)], 2);
        l.detach(1);
        assert_eq!(l, grid(1, 2, &[Some(2), Some(3)], 1));
        l.detach(3);
        assert_eq!(l, grid(1, 1, &[Some(2)], 0));
        l.detach(2);
        assert_eq!(l, grid(1, 1, &[Some(2)], 0));

        // Satırı da sütunu da dolu kalan göz boş durur.
        let mut l = grid(2, 2, &[Some(1), Some(2), Some(3), Some(4)], 0);
        l.detach(1);
        assert_eq!(l, grid(2, 2, &[None, Some(2), Some(3), Some(4)], 1));
        l.detach(2);
        assert_eq!(l, grid(1, 2, &[Some(3), Some(4)], 0));

        let mut l = grid(1, 2, &[Some(1), None], 0);
        l.detach(1);
        assert_eq!(l, grid(1, 1, &[Some(1)], 0));
    }

    #[test]
    fn solo_survives_changes_behind_it() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.show(3);
        l.detach(1);
        assert_eq!(l, grid(1, 1, &[Some(3)], 0));

        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.show(3);
        l.remove(3, &[1, 2, 3]);
        assert_eq!(l, grid(1, 2, &[Some(1), Some(2)], 0));

        // Bakılan sekme, yeni seçilen düzende yer alır.
        l.show(3);
        l.set_grid(1, 2, &[1, 2, 3]);
        assert_eq!(l, grid(1, 2, &[Some(1), Some(3)], 1));
    }

    #[test]
    fn take_out_leaves_no_trace() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.take_out(1, &[1, 2]);
        assert_eq!(l, grid(1, 1, &[Some(2)], 0));
        l.take_out(2, &[2, 3]);
        assert_eq!(l, grid(1, 1, &[Some(3)], 0));
        l.take_out(3, &[3]);
        assert_eq!(l, Layout::default());
    }

    #[test]
    fn add_prefers_empty_active_then_first_empty() {
        let mut l = grid(1, 2, &[Some(1), None], 1);
        l.add(2);
        assert_eq!(l.slots(), &[Some(1), Some(2)]);
        let mut l = grid(1, 2, &[None, Some(1)], 1);
        l.add(2);
        assert_eq!(l.slots(), &[Some(2), Some(1)]);
        assert_eq!(l.active(), 0);
    }

    #[test]
    fn add_without_empty_slot_acts_as_show() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.add(3);
        assert_eq!(l.slots(), &[Some(1), Some(2)]);
        assert_eq!(l.solo(), Some(3));
    }

    #[test]
    fn place_swaps_when_visible_elsewhere() {
        let mut l = grid(1, 3, &[Some(1), Some(2), None], 0);
        l.place(1, 2);
        assert_eq!(l.slots(), &[None, Some(2), Some(1)]);
        assert_eq!(l.active(), 2);
    }

    #[test]
    fn place_replaces_target_when_new() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.place(9, 1);
        assert_eq!(l.slots(), &[Some(1), Some(9)]);
        assert_eq!(l.active(), 1);
    }

    #[test]
    fn remove_in_grid_empties_slot_and_moves_active() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.remove(1, &[1, 2]);
        assert_eq!(l.slots(), &[None, Some(2)]);
        assert_eq!(l.active(), 1);
    }

    #[test]
    fn remove_last_in_1x1_uses_neighbor() {
        let mut l = grid(1, 1, &[Some(2)], 0);
        l.remove(2, &[1, 2, 3]);
        assert_eq!(l.slots(), &[Some(3)]);
        let mut l = grid(1, 1, &[Some(3)], 0);
        l.remove(3, &[1, 2, 3]);
        assert_eq!(l.slots(), &[Some(2)]);
        let mut l = grid(1, 1, &[Some(7)], 0);
        l.remove(7, &[7]);
        assert_eq!(l.slots(), &[None]);
        assert_eq!(l.active(), 0);
    }

    #[test]
    fn retain_drops_unknown_and_duplicates() {
        let mut l = grid(1, 4, &[Some(1), Some(9), Some(1), Some(2)], 0);
        l.retain(&[1, 2]);
        assert_eq!(l.slots(), &[Some(1), None, None, Some(2)]);
    }

    #[test]
    fn text_roundtrip() {
        let l = grid(2, 3, &[Some(4), None, Some(7), None, None, Some(9)], 1);
        let text = l.to_string();
        assert_eq!(text, "2x3:1:4,_,7,_,_,9");
        assert_eq!(text.parse::<Layout>(), Ok(l));
        assert_eq!(Layout::default().to_string(), "1x1:0:_");

        let mut l = grid(1, 2, &[Some(4), Some(7)], 0);
        l.show(9);
        assert_eq!(l.to_string(), "1x2:0:4,7:9");
        assert_eq!("1x2:0:4,7:9".parse::<Layout>(), Ok(l));
    }

    #[test]
    fn parse_rejects_broken_text() {
        for bad in [
            "",
            "1x1:0",
            "1x1:0:_:x",
            "1x1:0:_:5",
            "1x2:0:1,2:1",
            "1x2:0:1,2:3:4",
            "4x1:0:_,_,_,_",
            "1x2:0:_",
            "1x2:2:_,_",
            "1x2:0:1,a",
            "1x2:0:1,1",
            "axb:0:_",
        ] {
            assert_eq!(bad.parse::<Layout>(), Err(ParseError), "{bad}");
        }
    }
}
