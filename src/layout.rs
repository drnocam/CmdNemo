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

    /// Etkin gözdeki terminal.
    pub fn focused(&self) -> Option<i64> {
        self.slots.get(self.active).copied().flatten()
    }

    pub fn slot_of(&self, id: i64) -> Option<usize> {
        self.slots.iter().position(|s| *s == Some(id))
    }

    pub fn is_visible(&self, id: i64) -> bool {
        self.slot_of(id).is_some()
    }

    /// Izgarayı yeniden boyutlandırır. Görünen terminaller satır sırasıyla
    /// yeni gözlere geçer; sığmazsa etkin terminal son gözde kalır. Boş
    /// gözler `order` içindeki yerleşmemiş terminallerle dolar.
    pub fn set_grid(&mut self, rows: usize, cols: usize, order: &[i64]) {
        let rows = rows.clamp(1, MAX);
        let cols = cols.clamp(1, MAX);
        let cap = rows * cols;

        let visible: Vec<i64> = self.slots.iter().flatten().copied().collect();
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
    }

    pub fn focus(&mut self, slot: usize) {
        if slot < self.slots.len() {
            self.active = slot;
        }
    }

    /// Terminali gösterir: zaten bir gözdeyse o göz etkinleşir, değilse
    /// etkin göze konur (oradaki terminal gözden çıkar, sekmede kalır).
    pub fn show(&mut self, id: i64) {
        match self.slot_of(id) {
            Some(s) => self.active = s,
            None => self.slots[self.active] = Some(id),
        }
    }

    /// Yeni açılan terminal: önce etkin göz boşsa oraya, yoksa ilk boş
    /// göze; boş göz yoksa `show` gibi davranır.
    pub fn add(&mut self, id: i64) {
        if self.is_visible(id) {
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
    }

    /// Terminali gözünden çıkarır. 1x1 ise `order` içindeki komşusu
    /// (sonrakini, yoksa öncekini) gözü doldurmak için konur.
    pub fn remove(&mut self, id: i64, order: &[i64]) {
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
    }
}

/// Biçim: `"satır x sütun : etkin göz : gözler"`, örn. `"2x3:1:4,_,7,_,_,9"`.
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
        Ok(())
    }
}

impl FromStr for Layout {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let mut parts = text.split(':');
        let (Some(dims), Some(active), Some(cells), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(ParseError);
        };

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

        let mut ids: Vec<i64> = slots.iter().flatten().copied().collect();
        ids.sort_unstable();
        if ids.windows(2).any(|w| w[0] == w[1]) {
            return Err(ParseError);
        }

        Ok(Self {
            rows,
            cols,
            slots,
            active,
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
    fn show_focuses_existing_or_takes_active() {
        let mut l = grid(1, 2, &[Some(1), Some(2)], 0);
        l.show(2);
        assert_eq!((l.active(), l.slots()), (1, &[Some(1), Some(2)][..]));
        l.show(3);
        assert_eq!(l.slots(), &[Some(1), Some(3)]);
        assert!(!l.is_visible(2));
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
        assert_eq!(l.slots(), &[Some(3), Some(2)]);
        assert_eq!(l.active(), 0);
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
    }

    #[test]
    fn parse_rejects_broken_text() {
        for bad in [
            "",
            "1x1:0",
            "1x1:0:_:x",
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
