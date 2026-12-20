//! Oturum ve terminallerin bellekteki hâli. Terminalin kabuğu yalnız bir göze
//! yerleşip çizildiğinde başlar; başlamamış terminal sadece bir kayıttır.

use std::{path::PathBuf, time::Instant};

use gpui_kit::{component::resizable::ResizableState, *};

use crate::{
    db::{SessionRow, TerminalRow},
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
}

impl Terminal {
    pub fn new(id: i64, cwd: PathBuf) -> Self {
        Self {
            id,
            name: String::new(),
            cwd,
            last_command: String::new(),
            live: None,
            error: None,
            queued: None,
            idle_since: None,
        }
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
    pub name: String,
    pub open: bool,
    pub layout: Layout,
    pub terminals: Vec<Terminal>,
    pub dividers: Dividers,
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

    /// Ekrandaki sıra: önce bölünmüş terminaller, sonra sekmeler.
    pub fn shown_order(&self) -> Vec<i64> {
        if !self.layout.is_split() {
            return self.order();
        }
        let mut ids: Vec<i64> = self.layout.slots().iter().flatten().copied().collect();
        ids.extend(
            self.terminals
                .iter()
                .map(|t| t.id)
                .filter(|id| self.layout.slot_of(*id).is_none()),
        );
        ids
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

pub fn load(sessions: Vec<SessionRow>, terminals: Vec<TerminalRow>) -> Vec<Session> {
    let mut out: Vec<Session> = sessions
        .into_iter()
        .map(|row| Session {
            id: row.id,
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
    use super::{Layout, SessionRow, TerminalRow, load};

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
