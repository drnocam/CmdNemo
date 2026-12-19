//! alacritty_terminal üzerine kurulu konsol görünümü.

mod keys;
mod paint;
mod palette;
mod session;
mod view;

pub use palette::Palette;
pub use view::{TerminalEvent, TerminalView, init};
