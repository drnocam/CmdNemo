//! Komut üreticinin arayüzsüz çekirdeği. Arayüz, dosya, saat ve pano bilmez;
//! wasm'a da derlenir. Komuta özgü hiçbir şey kodda değildir, hepsi tanımdadır.

mod chain;
mod edit;
mod man;
mod redirect;
mod spec;

pub use chain::{Body, Chain, ChainWarning, Link, Node};
pub use man::{ManOption, ManPage};
pub use redirect::{Redirect, Stderr, Stdout};
pub use spec::{
    Availability, CommandSpec, Group, Opt, Place, Rule, Select, SpecTemplate, State, Text, Warning,
};

use serde::{Deserialize, Serialize};

/// Şablonun neyle üretildiği; aynı düzenleyiciyle açılabilsin diye saklanır.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    #[default]
    Plain,
    Param {
        spec: String,
        state: State,
    },
    Chain {
        chain: Chain,
    },
}

impl Source {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Okunamayan kayıt düz metin sayılır; komutun kendisi zaten ayrıca saklıdır.
    pub fn from_json(json: &str) -> Self {
        serde_json::from_str(json).unwrap_or_default()
    }
}

/// Uygulamayla gelen tanımlar.
pub fn builtin_specs() -> Vec<CommandSpec> {
    [
        include_str!("../specs/tar.json"),
        include_str!("../specs/echo.json"),
        include_str!("../specs/cp.json"),
        include_str!("../specs/curl.json"),
        include_str!("../specs/df.json"),
        include_str!("../specs/diff.json"),
        include_str!("../specs/du.json"),
        include_str!("../specs/find.json"),
        include_str!("../specs/free.json"),
        include_str!("../specs/grep.json"),
        include_str!("../specs/head.json"),
        include_str!("../specs/journalctl.json"),
        include_str!("../specs/ln.json"),
        include_str!("../specs/ls.json"),
        include_str!("../specs/lsblk.json"),
        include_str!("../specs/lsof.json"),
        include_str!("../specs/mkdir.json"),
        include_str!("../specs/mv.json"),
        include_str!("../specs/rm.json"),
        include_str!("../specs/rsync.json"),
        include_str!("../specs/scp.json"),
        include_str!("../specs/sort.json"),
        include_str!("../specs/ssh.json"),
        include_str!("../specs/ssh-keygen.json"),
        include_str!("../specs/tail.json"),
        include_str!("../specs/unzip.json"),
        include_str!("../specs/wc.json"),
    ]
    .into_iter()
    .map(|json| CommandSpec::parse(json).expect("yerleşik tanım geçerli olmalı"))
    .collect()
}
