//! Bir PTY ve ona bağlı alacritty terminal durumu.

use std::{fs::File, path::PathBuf, sync::Arc};

use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::Dimensions,
    sync::FairMutex,
    term::{Config, Term, TermMode},
    tty,
};
use anyhow::{Context as _, Result};

use super::remote;
use crate::i18n::tr;
use crate::shell::{self, Hook, Integration, ShellEvent};

#[derive(Clone)]
pub struct Listener(async_channel::Sender<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.0.try_send(event);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridSize {
    pub columns: usize,
    pub lines: usize,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Default for GridSize {
    fn default() -> Self {
        Self {
            columns: 80,
            lines: 24,
            cell_width: 8,
            cell_height: 18,
        }
    }
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

impl From<GridSize> for WindowSize {
    fn from(size: GridSize) -> Self {
        Self {
            num_lines: size.lines as u16,
            num_cols: size.columns as u16,
            cell_width: size.cell_width,
            cell_height: size.cell_height,
        }
    }
}

/// Uzun süre bakılmayan boştaki terminalde tutulan satır sayısı.
const IDLE_HISTORY: usize = 1000;
const SCROLLBACK: usize = 10_000;

pub struct Session {
    pub term: Arc<FairMutex<Term<Listener>>>,
    pub size: GridSize,
    pty: EventLoopSender,
    hook: Option<Hook>,
    /// Ön plandaki programı sormak için; okunup yazılmaz.
    master: Option<File>,
}

pub struct SessionEvents {
    pub terminal: async_channel::Receiver<Event>,
    pub shell: async_channel::Receiver<ShellEvent>,
}

impl Session {
    pub fn spawn(
        integration: Option<&Integration>,
        id: u64,
        cwd: Option<PathBuf>,
        size: GridSize,
    ) -> Result<(Self, SessionEvents)> {
        let shell = shell::user_shell();
        let (shell_tx, shell_rx) = async_channel::unbounded();
        let (options, hook) = shell::prepare(integration, &shell, id, cwd, shell_tx);
        let pty = tty::new(&options, size.into(), id)
            .with_context(|| tr!("error.shell", shell = shell))?;

        let master = pty.file().try_clone().ok();

        let (tx, rx) = async_channel::unbounded();
        let listener = Listener(tx);
        let config = Config {
            scrolling_history: SCROLLBACK,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let pty = event_loop.channel();
        event_loop.spawn();

        Ok((
            Self {
                term,
                size,
                pty,
                hook,
                master,
            },
            SessionEvents {
                terminal: rx,
                shell: shell_rx,
            },
        ))
    }

    /// Kabuk çalıştırılan komutları kendisi mi bildiriyor?
    pub fn reports_commands(&self) -> bool {
        self.hook.is_some()
    }

    /// Ön planda SSH gibi bir uzak bağlantı mı var?
    pub fn is_remote(&self) -> bool {
        self.master.as_ref().is_some_and(remote::is_remote)
    }

    pub fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.pty.send(Msg::Input(bytes.into()));
        }
    }

    pub fn resize(&mut self, size: GridSize) {
        if size != self.size {
            self.size = size;
            let _ = self.pty.send(Msg::Resize(size.into()));
            self.term.lock().resize(size);
        }
    }

    /// Kabuk durumunu bildiriyorsa ve tam ekran program açık değilse
    /// kaydırma geçmişini son `IDLE_HISTORY` satıra indirir.
    pub fn trim(&mut self) {
        if !self.reports_commands() {
            return;
        }
        let mut term = self.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        trim_grid(&mut term);
    }
}

/// Boşta kalmış konsolun kaydırma geçmişini küçültür; seçim de kalkar.
fn trim_grid<L: EventListener>(term: &mut Term<L>) {
    term.selection = None;
    let grid = term.grid_mut();
    grid.update_history(IDLE_HISTORY);
    grid.truncate();
    grid.update_history(SCROLLBACK);
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.pty.send(Msg::Shutdown);
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::vte::ansi::Processor;

    use super::*;

    #[test]
    fn idle_trim_shrinks_then_regrows_history() {
        let (tx, _rx) = async_channel::unbounded();
        let size = GridSize {
            columns: 40,
            lines: 10,
            ..Default::default()
        };
        let config = Config {
            scrolling_history: SCROLLBACK,
            ..Default::default()
        };
        let mut term = Term::new(config, &size, Listener(tx));
        let mut parser: Processor = Processor::new();
        for n in 0..5000 {
            parser.advance(&mut term, format!("satir {n}\r\n").as_bytes());
        }
        assert!(term.grid().history_size() > IDLE_HISTORY);

        trim_grid(&mut term);
        assert_eq!(term.grid().history_size(), IDLE_HISTORY);

        for n in 0..12_000 {
            parser.advance(&mut term, format!("yeni {n}\r\n").as_bytes());
        }
        assert_eq!(term.grid().history_size(), SCROLLBACK);
    }
}
