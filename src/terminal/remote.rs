//! Terminalin o an uzak bir makineye bağlı olup olmadığını süreçlerden anlar.
//! Komut metnine bakılmaz: takma adla ya da betikle açılan bağlantı da bulunur.

use std::{collections::HashMap, fs, fs::File, os::fd::AsRawFd as _};

const CLIENTS: [&str; 6] = ["ssh", "slogin", "mosh-client", "et", "telnet", "dbclient"];
/// Asıl programı kendi alt süreci olarak, başka bir süreç grubunda çalıştırabilenler.
const WRAPPERS: [&str; 5] = ["sudo", "doas", "su", "sshpass", "autossh"];

#[derive(Debug, PartialEq)]
struct Process {
    parent: i32,
    group: i32,
    name: String,
}

/// Ön plandaki program bir uzak bağlantı mı? `pty`, terminalin ana ucudur.
pub fn is_remote(pty: &File) -> bool {
    // SAFETY: tanıtıcı `pty` yaşadıkça açıktır; çağrı yalnız bir sayı döndürür.
    let group = unsafe { libc::tcgetpgrp(pty.as_raw_fd()) };
    group > 0 && runs_client(&processes(), group)
}

fn processes() -> HashMap<i32, Process> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return HashMap::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            // Ad UTF-8 olmayabilir.
            let stat = fs::read(entry.path().join("stat")).ok()?;
            Some((pid, parse(&String::from_utf8_lossy(&stat))?))
        })
        .collect()
}

/// `/proc/<pid>/stat`: `pid (ad) durum üst grup …`. Ad boşluk ve ayraç içerebilir.
fn parse(stat: &str) -> Option<Process> {
    let (head, tail) = stat.rsplit_once(')')?;
    let mut fields = tail.split_whitespace().skip(1);
    Some(Process {
        name: head.split_once('(')?.1.to_string(),
        parent: fields.next()?.parse().ok()?,
        group: fields.next()?.parse().ok()?,
    })
}

fn runs_client(all: &HashMap<i32, Process>, group: i32) -> bool {
    let mut open: Vec<i32> = all
        .iter()
        .filter(|(_, process)| process.group == group)
        .map(|(pid, _)| *pid)
        .collect();
    let mut seen = Vec::new();
    while let Some(pid) = open.pop() {
        if seen.contains(&pid) {
            continue;
        }
        seen.push(pid);
        let name = all[&pid].name.as_str();
        if CLIENTS.contains(&name) {
            return true;
        }
        if WRAPPERS.contains(&name) {
            let children = all.iter().filter(|(_, process)| process.parent == pid);
            open.extend(children.map(|(pid, _)| *pid));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(list: &[(i32, i32, i32, &str)]) -> HashMap<i32, Process> {
        list.iter()
            .map(|&(pid, parent, group, name)| {
                let stat = format!("{pid} ({name}) S {parent} {group} 1 34816");
                (pid, parse(&stat).unwrap())
            })
            .collect()
    }

    #[test]
    fn finds_the_client_in_the_foreground() {
        let shell = (10, 1, 10, "zsh");
        assert!(runs_client(&all(&[shell, (20, 10, 20, "ssh")]), 20));
        // Betik içinden
        let script = [shell, (20, 10, 20, "sunucu (1).sh"), (21, 20, 20, "ssh")];
        assert!(runs_client(&all(&script), 20));
        // sudo, programı ayrı bir grupta çalıştırır.
        let sudo = [shell, (20, 10, 20, "sudo"), (21, 20, 21, "ssh")];
        assert!(runs_client(&all(&sudo), 20));
    }

    #[test]
    fn ignores_clients_in_the_background() {
        let tunnel = [(10, 1, 10, "zsh"), (20, 10, 20, "ssh")];
        assert!(!runs_client(&all(&tunnel), 10));
        let agent = [(10, 1, 10, "ssh-agent"), (11, 1, 10, "vim")];
        assert!(!runs_client(&all(&agent), 10));
    }
}
