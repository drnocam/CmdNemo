//! Zincir: komut düğümlerini boru ve denetim işleçleriyle bağlar.

use serde::{Deserialize, Serialize};

use crate::{CommandSpec, Redirect, State, Stderr, Stdout};

/// Düğümü sonrakine bağlayan işleç.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// `|`: çıktı sonrakinin girdisi olur.
    #[default]
    Pipe,
    /// `&&`: başarılıysa sonraki.
    And,
    /// `||`: başarısızsa sonraki.
    Or,
    /// `;`: her durumda sonraki.
    Then,
}

impl Link {
    pub const ALL: [Self; 4] = [Self::Pipe, Self::And, Self::Or, Self::Then];

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Pipe => "|",
            Self::And => "&&",
            Self::Or => "||",
            Self::Then => ";",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    Plain { command: String },
    Param { spec: String, state: State },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub body: Body,
    /// Parametrik düğümde `state.redirect` yerine bu kullanılır.
    #[serde(default)]
    pub redirect: Redirect,
    /// Sonraki düğüme bağlantı; son düğümde yok sayılır.
    #[serde(default)]
    pub link: Link,
}

impl Node {
    pub fn plain(command: impl Into<String>) -> Self {
        Self::new(Body::Plain {
            command: command.into(),
        })
    }

    pub fn param(spec: &CommandSpec) -> Self {
        Self::new(Body::Param {
            spec: spec.id.clone(),
            state: spec.default_state(),
        })
    }

    fn new(body: Body) -> Self {
        Self {
            body,
            redirect: Redirect::default(),
            link: Link::default(),
        }
    }

    /// Yönlendirmesiz komut. Tanımı silinmiş düğüm boş döner.
    pub fn command(&self, specs: &[CommandSpec]) -> String {
        match &self.body {
            Body::Plain { command } => command.trim().to_string(),
            Body::Param { spec, state } => specs
                .iter()
                .find(|known| known.id == *spec)
                .map(|spec| spec.build_bare(state))
                .unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chain {
    /// İlk komutun girdi dosyası: `< yol`
    pub input: Option<String>,
    pub nodes: Vec<Node>,
    /// Zincirin bütününün çıktısı; çıkış düğümünde seçilir.
    pub output: Redirect,
    /// Dosyaya `| sudo tee` ile yazılır; çıktı dosyaya gitmiyorsa yok sayılır.
    pub output_sudo: bool,
}

/// Sayılar düğümün sırasıdır (0'dan).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChainWarning {
    /// Komutu boş ya da tanımı silinmiş; zincirden atlanır.
    Empty(usize),
    /// `sudo … > dosya`: dosyayı yetkisiz kabuk açar, `| sudo tee` gerekir.
    SudoRedirect,
    /// `a && b | c`: boruya yalnız `b` yazar.
    PipeTakesLast(usize),
}

impl Chain {
    /// `ix` düğümünün çıktısı sonrakine borulanıyor mu?
    pub fn piped(&self, ix: usize) -> bool {
        ix + 1 < self.nodes.len() && self.nodes[ix].link == Link::Pipe
    }

    /// Düğüm yönlendirmelerini çıkış düğümüyle tutarlı kılar: borulanmayan düğümde
    /// `2>&1` anlamsızdır, son düğümünki ise zincirin çıktısıdır (eski kayıtlar).
    pub fn normalize(&mut self) {
        for ix in 0..self.nodes.len() {
            let piped = self.piped(ix);
            let redirect = &mut self.nodes[ix].redirect;
            if !piped && redirect.stdout == Stdout::Screen && redirect.stderr == Stderr::WithStdout
            {
                redirect.stderr = Stderr::Screen;
            }
        }
        let count = self.nodes.len();
        let only_pipes = (0..count.saturating_sub(1)).all(|ix| self.piped(ix));
        if let Some(last) = self.nodes.last_mut()
            && self.output == Redirect::default()
            && only_pipes
            // Borulu zincirde `2>` yalnız son komuta uygulanırdı; anlamı değişmesin.
            && (count == 1 || last.redirect.stderr == Stderr::Screen)
        {
            self.output = std::mem::take(&mut last.redirect);
        }
    }

    pub fn build(&self, specs: &[CommandSpec]) -> String {
        let nodes: Vec<(&Node, String)> = self
            .nodes
            .iter()
            .map(|node| (node, node.command(specs)))
            .filter(|(_, command)| !command.is_empty())
            .collect();
        let mut out = String::new();
        // Çıkış yönlendirmesi yalnız son parçaya değil zincirin tümüne uygulanmalı.
        let mut group = nodes.len() > 1 && self.output.stderr != Stderr::Screen;
        for (ix, (node, command)) in nodes.iter().enumerate() {
            let last = ix + 1 == nodes.len();
            let mut suffix = String::new();
            if let (0, Some(input)) = (ix, &self.input) {
                suffix += &format!(" < {input}");
            }
            suffix += &node.redirect.suffix(!last && node.link == Link::Pipe);
            // Bileşik düz komutta yönlendirme yalnız son parçaya uygulanmasın.
            if is_compound(command) && !suffix.is_empty() {
                out += &grouped(command);
            } else {
                out += command;
                group |= is_compound(command);
            }
            out += &suffix;
            if !last {
                group |= node.link != Link::Pipe;
                let space = if node.link == Link::Then { "" } else { " " };
                out += &format!("{space}{} ", node.link.symbol());
            }
        }
        if out.is_empty() || self.output == Redirect::default() {
            return out;
        }
        if group {
            out = grouped(&out);
        }
        match (&self.output.stdout, self.output_sudo) {
            (Stdout::File(path), true) => {
                out += &self.output.suffix(true);
                out + &format!(" | sudo tee {path} >/dev/null")
            }
            (Stdout::Append(path), true) => {
                out += &self.output.suffix(true);
                out + &format!(" | sudo tee -a {path} >/dev/null")
            }
            _ => out + &self.output.suffix(false),
        }
    }

    pub fn warnings(&self, specs: &[CommandSpec]) -> Vec<ChainWarning> {
        let mut out = Vec::new();
        let mut sudo = false;
        for (ix, node) in self.nodes.iter().enumerate() {
            let command = node.command(specs);
            if command.is_empty() {
                out.push(ChainWarning::Empty(ix));
            }
            let piped = self.piped(ix);
            sudo |= !piped && command.starts_with("sudo ");
            if piped && ix > 0 && self.nodes[ix - 1].link != Link::Pipe {
                out.push(ChainWarning::PipeTakesLast(ix));
            }
        }
        if sudo && self.output.writes_file() && !self.output_sudo {
            out.push(ChainWarning::SudoRedirect);
        }
        out
    }
}

fn grouped(command: &str) -> String {
    format!("{{ {}; }}", command.trim_end_matches([';', ' ']))
}

/// Tırnak dışında `|`, `;`, `&` ya da satır sonu var mı? `2>&1` sayılmaz.
fn is_compound(command: &str) -> bool {
    let mut quote = None;
    let mut previous = ' ';
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some('"') if c == '\\' => {
                chars.next();
            }
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None => match c {
                '\\' => {
                    chars.next();
                }
                '\'' | '"' => quote = Some(c),
                '&' if previous == '>' || previous == '<' || chars.peek() == Some(&'>') => {}
                '|' | ';' | '&' | '\n' => return true,
                _ => {}
            },
        }
        previous = c;
    }
    false
}
