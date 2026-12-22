//! Tuş vuruşlarını ve fare olaylarını PTY'ye giden baytlara çevirir.

use alacritty_terminal::term::TermMode;
use gpui_kit::{Keystroke, Modifiers};

/// Düz metin üretmeyen tuşların karşılığı. `None` dönen tuşlar girdi
/// yöntemine (IME) bırakılır; ölü tuşlar ve AltGr orada çözülür.
pub fn keystroke_bytes(keystroke: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let mods = keystroke.modifiers;
    let key = keystroke.key.as_str();
    let alt = |bytes: &[u8]| {
        let mut out = Vec::with_capacity(bytes.len() + 1);
        if mods.alt {
            out.push(0x1b);
        }
        out.extend_from_slice(bytes);
        Some(out)
    };

    match key {
        "enter" => return alt(b"\r"),
        "escape" => return alt(b"\x1b"),
        "backspace" if mods.control => return alt(b"\x08"),
        "backspace" => return alt(b"\x7f"),
        "tab" if mods.shift => return Some(b"\x1b[Z".to_vec()),
        "tab" => return alt(b"\t"),
        "space" if mods.control => return alt(b"\0"),
        _ => {}
    }

    // xterm: 1 + shift(1) + alt(2) + ctrl(4)
    let code = 1 + mods.shift as u8 + 2 * mods.alt as u8 + 4 * mods.control as u8;
    let letter = match key {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        _ => None,
    };
    if let Some(letter) = letter {
        return Some(
            match (code, mode.contains(TermMode::APP_CURSOR)) {
                (1, true) => format!("\x1bO{letter}"),
                (1, false) => format!("\x1b[{letter}"),
                _ => format!("\x1b[1;{code}{letter}"),
            }
            .into_bytes(),
        );
    }
    let function = match key {
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    };
    if let Some(letter) = function {
        return Some(
            match code {
                1 => format!("\x1bO{letter}"),
                _ => format!("\x1b[1;{code}{letter}"),
            }
            .into_bytes(),
        );
    }
    let number = match key {
        "insert" => Some(2),
        "delete" => Some(3),
        "pageup" => Some(5),
        "pagedown" => Some(6),
        "f5" => Some(15),
        "f6" => Some(17),
        "f7" => Some(18),
        "f8" => Some(19),
        "f9" => Some(20),
        "f10" => Some(21),
        "f11" => Some(23),
        "f12" => Some(24),
        _ => None,
    };
    if let Some(number) = number {
        return Some(
            match code {
                1 => format!("\x1b[{number}~"),
                _ => format!("\x1b[{number};{code}~"),
            }
            .into_bytes(),
        );
    }

    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    // Kabuk bunları Ctrl+harften ayıramaz: Ctrl+Shift+D'ye yanlışlıkla basmak
    // kabuğu kapatırdı.
    if mods.control && mods.shift && c.is_ascii_alphabetic() {
        return None;
    }
    if mods.control {
        let byte = match c {
            'a'..='z' | 'A'..='Z' => c.to_ascii_uppercase() as u8 - b'@',
            '@' | '2' => 0,
            '[' | '3' => 0x1b,
            '\\' | '4' => 0x1c,
            ']' | '5' => 0x1d,
            '^' | '6' => 0x1e,
            '_' | '/' | '-' | '7' => 0x1f,
            '8' => 0x7f,
            _ => return None,
        };
        return alt(&[byte]);
    }
    if mods.alt {
        let text = match &keystroke.key_char {
            Some(text) => text.clone(),
            None if mods.shift => c.to_uppercase().collect(),
            None => c.to_string(),
        };
        return alt(text.as_bytes());
    }
    None
}

/// Yapıştırılacak metni hazırlar. Kaçış karakterleri atılır; böylece metin
/// parantezli yapıştırmadan çıkıp kendi başına komut çalıştıramaz.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let clean: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    if bracketed {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.replace('\n', "\r").into_bytes()
    }
}

/// Fare düğmesi/hareketi raporu (SGR ya da eski X10 biçimi).
pub fn mouse_report(
    button: u8,
    pressed: bool,
    column: usize,
    line: usize,
    mods: Modifiers,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let button = button + 4 * mods.shift as u8 + 8 * mods.alt as u8 + 16 * mods.control as u8;
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if pressed { 'M' } else { 'm' };
        return Some(format!("\x1b[<{button};{};{}{end}", column + 1, line + 1).into_bytes());
    }
    let button = if pressed { button } else { button | 3 };
    let cell = |n: usize| u8::try_from(n + 33).ok();
    Some(vec![
        0x1b,
        b'[',
        b'M',
        button + 32,
        cell(column)?,
        cell(line)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(key: &'static str, mode: TermMode) -> Option<String> {
        keystroke_bytes(&Keystroke::parse(key).unwrap(), mode)
            .map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn encodes_special_keys() {
        let none = TermMode::empty();
        assert_eq!(bytes("ctrl-c", none).unwrap(), "\x03");
        assert_eq!(bytes("ctrl-shift-d", none), None);
        assert_eq!(bytes("up", none).unwrap(), "\x1b[A");
        assert_eq!(bytes("up", TermMode::APP_CURSOR).unwrap(), "\x1bOA");
        assert_eq!(bytes("ctrl-right", none).unwrap(), "\x1b[1;5C");
        assert_eq!(bytes("alt-b", none).unwrap(), "\x1bb");
        assert_eq!(bytes("shift-tab", none).unwrap(), "\x1b[Z");
        assert_eq!(bytes("ctrl-delete", none).unwrap(), "\x1b[3;5~");
    }

    #[test]
    fn plain_text_goes_to_the_input_method() {
        assert_eq!(bytes("a", TermMode::empty()), None);
        assert_eq!(bytes("ş", TermMode::empty()), None);
        assert_eq!(bytes("space", TermMode::empty()), None);
    }

    #[test]
    fn paste_cannot_break_out_of_brackets() {
        let evil = "ls\x1b[201~\nrm x";
        assert_eq!(
            paste_bytes(evil, true),
            b"\x1b[200~ls[201~\nrm x\x1b[201~".to_vec()
        );
        assert_eq!(paste_bytes("a\r\nb", false), b"a\rb".to_vec());
    }
}
