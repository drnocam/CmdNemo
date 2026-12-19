//! Terminal renkleri bir arayüz temasından türetilir.

use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor, Rgb},
};
use gpui_kit::{Hsla, Rgba, component::Theme, rgb};

#[derive(Clone)]
pub struct Palette {
    pub ansi: [Hsla; 16],
    pub foreground: Hsla,
    pub background: Hsla,
    pub cursor: Hsla,
    pub selection: Hsla,
}

impl Palette {
    pub fn new(theme: &Theme) -> Self {
        let (black, white, bright_black, bright_white) = if theme.is_dark() {
            (
                theme.secondary,
                theme.foreground.opacity(0.85),
                theme.muted_foreground,
                theme.foreground,
            )
        } else {
            // Açık temada "beyaz" metin zeminde kaybolmamalı.
            (
                theme.foreground,
                theme.muted_foreground,
                theme.muted_foreground,
                theme.foreground.opacity(0.8),
            )
        };
        // Temaların "light" tonları açık zeminde okunmaz; orada ana ton kullanılır.
        let bright = |base: Hsla| {
            if theme.is_dark() {
                Hsla {
                    l: (base.l + 0.08).min(0.95),
                    ..base
                }
            } else {
                base
            }
        };
        Self {
            ansi: [
                black,
                theme.red,
                theme.green,
                theme.yellow,
                theme.blue,
                theme.magenta,
                theme.cyan,
                white,
                bright_black,
                bright(theme.red),
                bright(theme.green),
                bright(theme.yellow),
                bright(theme.blue),
                bright(theme.magenta),
                bright(theme.cyan),
                bright_white,
            ],
            foreground: theme.foreground,
            background: theme.background,
            cursor: theme.caret,
            selection: theme.selection,
        }
    }

    /// `overrides`: programların OSC 4/10/11 ile değiştirdiği renkler.
    pub fn resolve(&self, color: Color, overrides: &Colors) -> Hsla {
        match color {
            Color::Spec(c) => from_rgb(c),
            Color::Indexed(ix) => overrides[ix as usize]
                .map(from_rgb)
                .unwrap_or_else(|| self.indexed(ix as usize)),
            Color::Named(name) => overrides[name]
                .map(from_rgb)
                .unwrap_or_else(|| self.named(name)),
        }
    }

    /// OSC renk sorgularına verilecek yanıt.
    pub fn query(&self, index: usize) -> Rgb {
        let color: Rgba = match index {
            0..=255 => self.indexed(index),
            257 => self.background,
            258 => self.cursor,
            _ => self.foreground,
        }
        .into();
        let byte = |v: f32| (v * 255.).round() as u8;
        Rgb {
            r: byte(color.r),
            g: byte(color.g),
            b: byte(color.b),
        }
    }

    fn named(&self, name: NamedColor) -> Hsla {
        match name {
            NamedColor::Foreground | NamedColor::BrightForeground => self.foreground,
            NamedColor::Background => self.background,
            NamedColor::Cursor => self.cursor,
            NamedColor::DimForeground => self.foreground.opacity(0.65),
            name => {
                let ix = name as usize;
                if ix < 16 {
                    self.ansi[ix]
                } else {
                    // DimBlack..DimWhite
                    self.ansi[ix - NamedColor::DimBlack as usize].opacity(0.65)
                }
            }
        }
    }

    fn indexed(&self, ix: usize) -> Hsla {
        match ix {
            0..=15 => self.ansi[ix],
            16..=231 => {
                let ix = ix - 16;
                let level = |n: usize| if n == 0 { 0 } else { 55 + 40 * n as u32 };
                let (r, g, b) = (level(ix / 36), level(ix / 6 % 6), level(ix % 6));
                rgb(r << 16 | g << 8 | b).into()
            }
            _ => {
                let v = 8 + 10 * (ix as u32 - 232);
                rgb(v << 16 | v << 8 | v).into()
            }
        }
    }
}

fn from_rgb(c: Rgb) -> Hsla {
    rgb((c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32).into()
}
