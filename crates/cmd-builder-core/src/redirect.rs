//! Çıktı yönlendirmeleri.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stdout {
    #[default]
    Screen,
    /// `> yol`
    File(String),
    /// `>> yol`
    Append(String),
    /// `>/dev/null`
    Null,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stderr {
    #[default]
    Screen,
    /// `2>&1`
    WithStdout,
    /// `2>/dev/null`
    Null,
    /// `2> yol`
    File(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Redirect {
    pub stdout: Stdout,
    pub stderr: Stderr,
}

impl Redirect {
    /// Tüm çıktıyı yok sayar: `>/dev/null 2>&1`
    pub fn silent() -> Self {
        Self {
            stdout: Stdout::Null,
            stderr: Stderr::WithStdout,
        }
    }

    /// Komutun sonuna eklenecek metin (baştaki boşlukla). Önce stdout, sonra
    /// stderr yazılır: `2>&1 >dosya` hataları dosyaya değil ekrana yollar.
    /// `piped` ise stdout boruya gittiğinden yönlendirilmez.
    pub fn suffix(&self, piped: bool) -> String {
        let mut out = String::new();
        if !piped {
            match &self.stdout {
                Stdout::Screen => {}
                Stdout::File(path) => out += &format!(" > {path}"),
                Stdout::Append(path) => out += &format!(" >> {path}"),
                Stdout::Null => out += " >/dev/null",
            }
        }
        match &self.stderr {
            Stderr::Screen => {}
            Stderr::WithStdout => out += " 2>&1",
            Stderr::Null => out += " 2>/dev/null",
            Stderr::File(path) => out += &format!(" 2> {path}"),
        }
        out
    }

    pub fn writes_file(&self) -> bool {
        matches!(self.stdout, Stdout::File(_) | Stdout::Append(_))
    }
}
