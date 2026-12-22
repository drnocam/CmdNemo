//! alacritty_terminal üzerine kurulu konsol görünümü.

mod keys;
mod paint;
mod palette;
mod path;
mod remote;
mod search;
mod session;
mod view;

pub use palette::Palette;
pub use search::{FoundLine, Output};
pub use view::{SearchOutput, TerminalEvent, TerminalView, init};
