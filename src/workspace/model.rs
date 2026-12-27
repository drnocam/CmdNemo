//! Oturum ve terminallerin bellekteki hâli. Terminalin kabuğu yalnız bir göze
//! yerleşip çizildiğinde başlar; başlamamış terminal sadece bir kayıttır.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui_kit::{component::resizable::ResizableState, *};

use crate::{
    db::{SessionRow, TerminalRow},
    fuzzy,
    layout::Layout,
    terminal::TerminalView,
};

/// Çalışan bir kabuk ve olay dinleyicileri.
pub struct Live {
    pub view: Entity<TerminalView>,
    pub _subscriptions: [Subscription; 2],
}

pub struct Terminal {
    pub id: i64,
    /// Oturum içindeki sıra numarası; aralıklı olabilir.
    pub position: i64,
    /// Kullanıcının verdiği ad; boşsa terminalin durumu gösterilir.
    pub name: String,
    pub cwd: PathBuf,
    pub last_command: String,
    pub live: Option<Live>,
    /// Kabuk başlatılamadı; her çizimde yeniden denenmez.
    pub error: Option<SharedString>,
    /// Kabuk hazır olunca gönderilecek komut ve çalıştırılıp çalıştırılmayacağı.
    pub queued: Option<(String, bool)>,
    /// Boşta ve görünmez olduğu ilk an.
    pub idle_since: Option<Instant>,
    /// Görünmezken bir komutu bitti ve terminale henüz bakılmadı.
    pub unseen: bool,
    /// `unseen` işareti biten komuttan değil, çalışan programın zilinden.
    pub waiting: bool,
    /// Zil bildirildi; terminale bakılana ya da pencere değişene dek yinelenmez.
    pub bell_sent: bool,
}

impl Terminal {
    pub fn new(id: i64, cwd: PathBuf) -> Self {
        Self {
            id,
            position: id,
            name: String::new(),
            cwd,
            last_command: String::new(),
            live: None,
            error: None,
            queued: None,
            idle_since: None,
            unseen: false,
            waiting: false,
            bell_sent: false,
        }
    }

    /// Bakılmayan terminalde zil çaldı. Bildirilecekse `true` döner;
    /// ajan bekledikçe zili yinelese de o zamana dek bir kez bildirilir.
    pub fn ring(&mut self, notify: bool) -> bool {
        self.unseen = true;
        self.waiting = true;
        let send = notify && !self.bell_sent;
        self.bell_sent |= send;
        send
    }

    /// Bakılmayan terminalde komut bitti; sonraki programın zili yeniden bildirilir.
    pub fn finish(&mut self) {
        self.unseen = true;
        self.waiting = false;
        self.bell_sent = false;
    }

    /// Pencere öne geldi ya da arkaya geçti: nokta kalır, sonraki zil yeniden bildirilir.
    pub fn rearm(&mut self) {
        self.bell_sent = false;
    }

    /// Terminale bakıldı.
    pub fn mark_seen(&mut self) {
        self.unseen = false;
        self.bell_sent = false;
    }

    pub fn label(&self, cx: &App) -> SharedString {
        if !self.name.is_empty() {
            let mark = self
                .live
                .as_ref()
                .and_then(|live| live.view.read(cx).title_mark());
            return match mark {
                Some(mark) => format!("{mark} {}", self.name).into(),
                None => self.name.clone().into(),
            };
        }
        match &self.live {
            Some(live) => live.view.read(cx).label(),
            None => folder_name(&self.cwd),
        }
    }

    /// Şu anda çalışan komut.
    pub fn running(&self, cx: &App) -> Option<String> {
        self.live.as_ref()?.view.read(cx).running.clone()
    }

    pub fn failed(&self, cx: &App) -> bool {
        self.error.is_some()
            || self.live.as_ref().is_some_and(|live| {
                let view = live.view.read(cx);
                view.running.is_none() && !matches!(view.last_code, 0 | 130)
            })
    }
}

pub struct Session {
    pub id: i64,
    /// Listedeki sıra numarası; aralıklı olabilir.
    pub position: i64,
    pub name: String,
    pub open: bool,
    pub layout: Layout,
    pub terminals: Vec<Terminal>,
    pub dividers: Dividers,
}

/// Oturum listesindeki öbek; küçük olan üstte durur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Bir süredir komut çalışıyor.
    Busy,
    Open,
    Closed,
}

impl Group {
    /// `busiest`: en uzun süredir çalışan komutun süresi. Kısa komutlarda
    /// kart yer değiştirmesin diye `long` süresi beklenir.
    fn new(open: bool, busiest: Option<Duration>, long: Duration) -> Self {
        match busiest {
            _ if !open => Self::Closed,
            Some(time) if time >= long => Self::Busy,
            _ => Self::Open,
        }
    }
}

/// Sekme çubuğundaki bir sekme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKey {
    /// Bölünmüş terminallerin ortak sekmesi.
    Split,
    Terminal(i64),
}

/// Izgara ayırıcılarının yerleri: önce satırlar, sonra her satırın sütunları.
/// Araya bir sekme girip ızgara çizilmese de korunur.
#[derive(Default)]
pub struct Dividers {
    size: (usize, usize),
    pub states: Vec<Entity<ResizableState>>,
}

impl Session {
    /// Düzen değiştiyse ayırıcılar eşit bölünmüş başlar.
    pub fn sync_dividers(&mut self, cx: &mut App) {
        let size = (self.layout.rows(), self.layout.cols());
        if self.dividers.size != size {
            let states = (0..=size.0).map(|_| cx.new(|_| ResizableState::default()));
            self.dividers = Dividers {
                size,
                states: states.collect(),
            };
        }
    }

    /// Sekme çubuğundaki sıra. Bölünmüş sekme, ilk dolu gözündeki terminalin
    /// yerinde durur; ızgaradaki öteki terminallerin ayrı sekmesi olmaz.
    pub fn tabs(&self) -> Vec<TabKey> {
        if !self.layout.is_split() {
            return self.order().into_iter().map(TabKey::Terminal).collect();
        }
        let first = self.layout.slots().iter().flatten().next().copied();
        let mut tabs: Vec<TabKey> = self
            .order()
            .into_iter()
            .filter_map(|id| {
                if Some(id) == first {
                    Some(TabKey::Split)
                } else {
                    self.layout
                        .slot_of(id)
                        .is_none()
                        .then_some(TabKey::Terminal(id))
                }
            })
            .collect();
        if first.is_none() {
            tabs.insert(0, TabKey::Split);
        }
        tabs
    }

    /// Önde duran sekme.
    pub fn active_tab(&self) -> Option<TabKey> {
        if self.layout.is_split() && self.layout.solo().is_none() {
            return Some(TabKey::Split);
        }
        self.layout.focused().map(TabKey::Terminal)
    }

    /// Sekmenin terminalleri; bölünmüş sekmede göz sırasıyla.
    pub fn tab_terminals(&self, tab: TabKey) -> Vec<i64> {
        match tab {
            TabKey::Split => self.layout.slots().iter().copied().flatten().collect(),
            TabKey::Terminal(id) => vec![id],
        }
    }

    /// Ekrandaki sıra: bölünmüş terminaller kendi sekmelerinin yerinde.
    pub fn shown_order(&self) -> Vec<i64> {
        self.tabs()
            .into_iter()
            .flat_map(|tab| self.tab_terminals(tab))
            .collect()
    }

    /// Sekmenin `terminals` içindeki yeri; sürüklemenin yönü buna göre bulunur.
    pub fn tab_rank(&self, tab: TabKey) -> usize {
        self.tab_terminals(tab)
            .first()
            .and_then(|id| self.terminals.iter().position(|t| t.id == *id))
            .unwrap_or(0)
    }

    /// Sürüklenen sekmeyi `to` sekmesinin yerine koyar: sağa gidiyorsa ardına,
    /// sola gidiyorsa önüne. Gözden sürüklenen terminal önce sekmelere döner.
    /// Sıra değiştiyse `true` döner.
    pub fn move_tab(&mut self, from: TabKey, to: TabKey) -> bool {
        let moving = self.tab_terminals(from);
        let target = self.tab_terminals(to).first().copied();
        if moving.is_empty()
            || moving.iter().any(|id| self.terminal(*id).is_none())
            || self.tab_terminals(to).iter().any(|id| moving.contains(id))
        {
            return false;
        }
        let forward = self.tab_rank(from) < self.tab_rank(to);
        if let TabKey::Terminal(id) = from {
            self.layout.detach(id);
        }

        let mut positions: Vec<i64> = self.terminals.iter().map(|t| t.position).collect();
        positions.sort_unstable();
        let (mut block, mut rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.terminals)
            .into_iter()
            .partition(|t| moving.contains(&t.id));
        block.sort_by_key(|t| moving.iter().position(|id| *id == t.id));
        let at = rest
            .iter()
            .position(|t| Some(t.id) == target)
            .map_or(0, |ix| ix + usize::from(forward));
        rest.splice(at..at, block);
        self.terminals = rest;

        // Aynı sıra numaraları yeniden dağıtılır; eşit kalanlar ayrıştırılır.
        let mut previous = i64::MIN;
        for (terminal, position) in self.terminals.iter_mut().zip(positions) {
            terminal.position = position.max(previous.saturating_add(1));
            previous = terminal.position;
        }
        true
    }

    pub fn order(&self) -> Vec<i64> {
        self.terminals.iter().map(|t| t.id).collect()
    }

    pub fn terminal(&self, id: i64) -> Option<&Terminal> {
        self.terminals.iter().find(|t| t.id == id)
    }

    pub fn running(&self, cx: &App) -> Vec<String> {
        self.terminals
            .iter()
            .filter_map(|t| t.running(cx))
            .collect()
    }
}

impl Session {
    pub fn group(&self, long: Duration, cx: &App) -> Group {
        let live = self.terminals.iter().filter_map(|t| t.live.as_ref());
        let busiest = live.filter_map(|l| l.view.read(cx).running_for()).max();
        Group::new(self.open, busiest, long)
    }

    /// Sorgunun her kelimesi oturumun adında, terminallerinden birinin adında
    /// ya da klasöründe geçiyor mu?
    pub fn matches(&self, query: &str, cx: &App) -> bool {
        let mut text = fuzzy::fold(&self.name);
        for terminal in &self.terminals {
            for part in [terminal.label(cx), folder_name(&terminal.cwd)] {
                text.push('\n');
                text.push_str(&fuzzy::fold(&part));
            }
        }
        contains_words(&text, query)
    }
}

/// `text` önceden [`fuzzy::fold`] ile sadeleştirilmiş olmalı.
fn contains_words(text: &str, query: &str) -> bool {
    let query = fuzzy::fold(query);
    query.split_whitespace().all(|word| text.contains(word))
}

/// Oturumu `to` oturumunun yerine taşır, aradakiler kayar. Sıra numaraları
/// yerlerinde kalır; eşit olanlar ayrıştırılır.
pub fn move_session(sessions: &mut Vec<Session>, from: i64, to: i64) -> bool {
    let place = |id| sessions.iter().position(|s| s.id == id);
    let (Some(source), Some(target)) = (place(from), place(to)) else {
        return false;
    };
    if source == target {
        return false;
    }
    let positions: Vec<i64> = sessions.iter().map(|s| s.position).collect();
    let moved = sessions.remove(source);
    sessions.insert(target, moved);
    let mut previous = i64::MIN;
    for (session, position) in sessions.iter_mut().zip(positions) {
        session.position = position.max(previous.saturating_add(1));
        previous = session.position;
    }
    true
}

pub fn load(sessions: Vec<SessionRow>, terminals: Vec<TerminalRow>) -> Vec<Session> {
    let mut out: Vec<Session> = sessions
        .into_iter()
        .map(|row| Session {
            id: row.id,
            position: row.position,
            name: row.name,
            open: false,
            layout: row.layout.parse().unwrap_or_default(),
            terminals: Vec::new(),
            dividers: Dividers::default(),
        })
        .collect();
    for row in terminals {
        if let Some(session) = out.iter_mut().find(|s| s.id == row.session_id) {
            session.terminals.push(Terminal {
                position: row.position,
                name: row.name,
                last_command: row.last_command,
                ..Terminal::new(row.id, row.cwd.into())
            });
        }
    }
    for session in &mut out {
        let order = session.order();
        session.layout.retain(&order);
    }
    out
}

fn folder_name(path: &std::path::Path) -> SharedString {
    if Some(path) == dirs::home_dir().as_deref() {
        return "~".into();
    }
    path.file_name()
        .map_or("/".into(), |name| name.to_string_lossy().into_owned())
        .into()
}

/// Ev klasörünü "~" olarak kısaltır.
pub fn short_path(path: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(PathBuf::from)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        Group, Layout, Session, SessionRow,
        TabKey::{Split, Terminal as One},
        TerminalRow, contains_words, load, move_session,
    };

    fn session(layout: &str, ids: &[i64]) -> Session {
        let row = SessionRow {
            id: 1,
            name: String::new(),
            position: 1,
            layout: layout.into(),
        };
        let terminals = ids.iter().map(|id| TerminalRow {
            id: *id,
            session_id: 1,
            position: *id,
            ..Default::default()
        });
        load(vec![row], terminals.collect()).remove(0)
    }

    #[test]
    fn repeated_bells_are_sent_once_until_return() {
        let mut terminal = super::Terminal::new(1, std::path::PathBuf::new());
        // Bildirim kapalıyken yalnız işaretlenir.
        assert!(!terminal.ring(false));
        assert!(terminal.unseen && terminal.waiting);
        assert!(terminal.ring(true));
        assert!(!terminal.ring(true));
        // Pencereye dönüp bu terminale bakmadan ayrılmak yeter.
        terminal.rearm();
        assert!(terminal.unseen && terminal.waiting);
        assert!(terminal.ring(true));
        assert!(!terminal.ring(true));
        terminal.mark_seen();
        assert!(!terminal.unseen);
        assert!(terminal.ring(true));
        terminal.finish();
        assert!(terminal.unseen && !terminal.waiting);
        assert!(terminal.ring(true));
    }

    #[test]
    fn splitting_a_tab_keeps_the_tab_order() {
        let mut s = session("1x1:0:3", &[1, 2, 3, 4]);
        s.layout.set_grid(1, 2);
        assert_eq!(s.layout.slots(), [Some(3), None]);
        assert_eq!(s.tabs(), [One(1), One(2), Split, One(4)]);
        assert_eq!(s.shown_order(), [1, 2, 3, 4]);
        assert_eq!(s.active_tab(), Some(Split));
        s.layout.show(4);
        assert_eq!(s.active_tab(), Some(One(4)));

        s.layout.place(1, 1);
        assert_eq!(s.tabs(), [One(2), Split, One(4)]);
        assert_eq!(s.shown_order(), [2, 3, 1, 4]);
        s.layout.set_grid(1, 1);
        assert_eq!(s.tabs(), [One(1), One(2), One(3), One(4)]);
    }

    #[test]
    fn long_commands_come_first() {
        let group = |open, seconds: Option<u64>| {
            Group::new(
                open,
                seconds.map(Duration::from_secs),
                Duration::from_secs(10),
            )
        };
        assert_eq!(group(true, Some(10)), Group::Busy);
        assert_eq!(group(true, Some(9)), Group::Open);
        assert_eq!(group(true, None), Group::Open);
        assert_eq!(group(false, None), Group::Closed);
        assert!(Group::Busy < Group::Open && Group::Open < Group::Closed);
    }

    #[test]
    fn filter_needs_every_word() {
        let text = crate::fuzzy::fold("API Sunucusu\nweb");
        for query in ["", "  ", "sunucu", "SUNUCU", "web api"] {
            assert!(contains_words(&text, query), "{query}");
        }
        assert!(!contains_words(&text, "api belge"));
    }

    #[test]
    fn move_session_takes_the_place_of_the_target() {
        let mut list: Vec<Session> = [(1, 1), (2, 1), (5, 5)]
            .map(|(id, position)| Session {
                id,
                position,
                ..session("", &[])
            })
            .into();
        let state = |list: &[Session]| list.iter().map(|s| (s.id, s.position)).collect::<Vec<_>>();
        assert!(move_session(&mut list, 1, 5));
        assert_eq!(state(&list), [(2, 1), (5, 2), (1, 5)]);
        assert!(move_session(&mut list, 1, 2));
        assert_eq!(state(&list), [(1, 1), (2, 2), (5, 5)]);
        assert!(!move_session(&mut list, 2, 2));
        assert!(!move_session(&mut list, 9, 2));
    }

    #[test]
    fn move_tab_takes_the_place_of_the_target() {
        let mut s = session("1x1:0:1", &[1, 2, 5]);
        assert!(s.move_tab(One(1), One(5)));
        assert_eq!(s.order(), [2, 5, 1]);
        assert!(s.move_tab(One(1), One(5)));
        assert_eq!(s.order(), [2, 1, 5]);
        assert!(!s.move_tab(One(2), One(2)));
        assert!(!s.move_tab(One(9), One(2)));
        // Saklanan numaralar bellekteki sırayı verir.
        let positions: Vec<_> = s.terminals.iter().map(|t| t.position).collect();
        assert_eq!(positions, [1, 2, 5]);
        assert_eq!(s.layout.focused(), Some(1));
    }

    #[test]
    fn move_tab_with_a_split() {
        let mut s = session("1x2:0:3,1", &[1, 2, 3, 4]);
        assert_eq!(s.tabs(), [One(2), Split, One(4)]);
        assert!(s.move_tab(Split, One(4)));
        assert_eq!(s.tabs(), [One(2), One(4), Split]);
        assert_eq!(s.order(), [2, 4, 3, 1]);
        assert!(s.move_tab(One(2), Split));
        assert_eq!(s.tabs(), [One(4), Split, One(2)]);

        // Izgaradaki terminal kendi sekmesine bırakılamaz; başka sekmeye
        // bırakılınca ızgaradan çıkar.
        assert!(!s.move_tab(One(1), Split));
        assert!(s.move_tab(One(1), One(4)));
        assert!(!s.layout.is_split());
        assert_eq!(s.tabs(), [One(1), One(4), One(3), One(2)]);
    }

    #[test]
    fn load_groups_terminals_and_repairs_the_layout() {
        let session = |id, layout: &str| SessionRow {
            id,
            name: format!("s{id}"),
            position: id,
            layout: layout.into(),
        };
        let terminal = |id, session_id| TerminalRow {
            id,
            session_id,
            ..Default::default()
        };
        let loaded = load(
            vec![session(1, "1x2:1:10,99"), session(2, "bozuk")],
            vec![terminal(10, 1), terminal(20, 2), terminal(30, 7)],
        );
        assert_eq!(loaded[0].order(), [10]);
        assert_eq!(loaded[0].layout.slots(), [Some(10), None]);
        assert_eq!(loaded[1].order(), [20]);
        assert_eq!(loaded[1].layout, Layout::default());
        assert!(loaded.iter().all(|s| !s.open));
    }
}
