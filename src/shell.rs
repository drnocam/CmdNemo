//! Kabuk kancaları: çalıştırılan komutları ve klasörü öğrenmek için her
//! konsola bir adlandırılmış boru (FIFO) verilir. Kullanıcının kabuk ayar
//! dosyalarına dokunulmaz; kanca betikleri geçici klasörden yüklenir.

use std::{
    collections::HashMap,
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{BufRead as _, BufReader, Write as _},
    os::unix::{ffi::OsStrExt as _, fs::DirBuilderExt as _},
    path::{Path, PathBuf},
};

use alacritty_terminal::tty;
use anyhow::{Context as _, Result};

use crate::i18n::tr;

#[derive(Debug, Clone, PartialEq)]
pub enum ShellEvent {
    /// Kullanıcı bir komut çalıştırdı.
    Started(String),
    /// Kabuk yeniden komut bekliyor.
    Prompt { code: i32, cwd: PathBuf },
}

const QUIT: &[u8] = b"Q\x1f\0";

/// Kanca betiklerinin durduğu, süreç ömrü boyunca yaşayan klasör.
pub struct Integration {
    dir: PathBuf,
}

impl Integration {
    pub fn install() -> Result<Self> {
        let base = dirs::runtime_dir().unwrap_or_else(std::env::temp_dir);
        let dir = base.join(format!("CmdNemo-{}", std::process::id()));
        // Aynı süreç numarasını kullanmış, çökmüş bir oturumdan kalmış olabilir.
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .with_context(|| tr!("error.create", path = dir.display()))?;
        for (name, body) in [
            (".zshenv", include_str!("../shell/zshenv")),
            ("cmdnemo.zsh", include_str!("../shell/cmdnemo.zsh")),
            ("cmdnemo.bash", include_str!("../shell/cmdnemo.bash")),
        ] {
            fs::write(dir.join(name), body)?;
        }
        Ok(Self { dir })
    }
}

impl Drop for Integration {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Açık bir kanca borusu. Düşürülünce okuyucu iş parçacığı sonlanır.
pub struct Hook {
    writer: File,
    path: PathBuf,
}

impl Drop for Hook {
    fn drop(&mut self) {
        let _ = self.writer.write_all(QUIT);
        let _ = fs::remove_file(&self.path);
    }
}

/// Klasöre geçme komutu. Baştaki boşluk onu geçmişin dışında tutar.
/// Metin olarak yazılamayan (UTF-8 olmayan, denetim karakterli) yolda `None`.
pub fn cd_command(dir: &Path) -> Option<String> {
    let dir = dir.to_str().filter(|dir| !dir.contains(char::is_control))?;
    Some(format!(" cd '{}'", dir.replace('\'', r"'\''")))
}

pub fn user_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".into())
}

/// Kullanıcının kabuğu için başlatma ayarlarını hazırlar. Kanca yalnız
/// desteklenen kabuklarda (zsh, bash) döner.
pub fn prepare(
    integration: Option<&Integration>,
    shell: &str,
    id: u64,
    cwd: Option<PathBuf>,
    events: async_channel::Sender<ShellEvent>,
) -> (tty::Options, Option<Hook>) {
    let mut env = HashMap::from([
        ("TERM".to_string(), "xterm-256color".to_string()),
        ("COLORTERM".to_string(), "truecolor".to_string()),
        ("TERM_PROGRAM".to_string(), "CmdNemo".to_string()),
    ]);
    let mut args = Vec::new();
    let mut hook = None;

    let name = shell.rsplit('/').next().unwrap_or_default();
    if let Some(integration) = integration
        && matches!(name, "zsh" | "bash")
    {
        let dir = integration.dir.to_string_lossy().into_owned();
        match open_hook(&integration.dir.join(format!("{id}.fifo")), events) {
            Ok(opened) => {
                env.insert("CMDNEMO_PIPE".into(), opened.path.to_string_lossy().into());
                env.insert("CMDNEMO_DIR".into(), dir.clone());
                if name == "zsh" {
                    if let Ok(original) = std::env::var("ZDOTDIR") {
                        env.insert("CMDNEMO_ZDOTDIR".into(), original);
                    }
                    env.insert("ZDOTDIR".into(), dir);
                } else {
                    args.extend(["--rcfile".into(), format!("{dir}/cmdnemo.bash")]);
                }
                hook = Some(opened);
            }
            Err(err) => eprintln!("{}", tr!("error.hook", error = format!("{err:#}"))),
        }
    }

    let options = tty::Options {
        shell: Some(tty::Shell::new(shell.to_string(), args)),
        working_directory: cwd.filter(|dir| dir.is_dir()).or_else(dirs::home_dir),
        drain_on_exit: true,
        env,
    };
    (options, hook)
}

fn open_hook(path: &Path, events: async_channel::Sender<ShellEvent>) -> Result<Hook> {
    let c_path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `c_path` çağrı boyunca geçerli, NUL ile biten bir dizidir.
    if unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) } != 0 {
        return Err(std::io::Error::last_os_error()).context("mkfifo");
    }
    // Okuma+yazma açmak FIFO'da beklemez; yazan ucun açık kalması da kabuk
    // her yazışta kapattığında okuyucunun dosya sonu görmesini engeller.
    let writer = OpenOptions::new().read(true).write(true).open(path)?;
    let reader = BufReader::new(writer.try_clone()?);
    std::thread::Builder::new()
        .name("shell-hook".into())
        .spawn(move || {
            for message in reader.split(0) {
                let Ok(message) = message else { break };
                if message == QUIT[..QUIT.len() - 1] {
                    break;
                }
                if let Some(event) = parse(&message)
                    && events.send_blocking(event).is_err()
                {
                    break;
                }
            }
        })?;
    Ok(Hook {
        writer,
        path: path.to_path_buf(),
    })
}

fn parse(message: &[u8]) -> Option<ShellEvent> {
    let text = String::from_utf8_lossy(message);
    let (kind, payload) = text.split_once('\x1f')?;
    match kind {
        "C" => Some(ShellEvent::Started(payload.to_string())),
        "D" => {
            let (code, cwd) = payload.split_once('\x1f')?;
            Some(ShellEvent::Prompt {
                code: code.parse().ok()?,
                cwd: cwd.into(),
            })
        }
        _ => None,
    }
}

/// Kabuğun kendi geçmiş dosyasını okur; eskiden yeniye `(komut, zaman)`.
/// Zaman yalnız dosyada yazılıysa döner.
pub fn read_shell_history() -> Result<Vec<(String, Option<i64>)>> {
    let home = dirs::home_dir().context(tr!("error.home_dir"))?;
    let is_bash = user_shell().ends_with("bash");
    let path = match std::env::var_os("HISTFILE") {
        Some(path) => PathBuf::from(path),
        None if is_bash => home.join(".bash_history"),
        None => home.join(".zsh_history"),
    };
    let bytes = fs::read(&path).with_context(|| tr!("error.read", path = path.display()))?;
    Ok(if is_bash {
        parse_bash_history(&String::from_utf8_lossy(&bytes))
    } else {
        parse_zsh_history(&bytes)
    })
}

fn parse_zsh_history(bytes: &[u8]) -> Vec<(String, Option<i64>)> {
    // zsh bazı baytları 0x83 işareti ve 32 ile XOR'lanmış değer olarak yazar.
    let mut plain = Vec::with_capacity(bytes.len());
    let mut iter = bytes.iter();
    while let Some(&byte) = iter.next() {
        match byte {
            0x83 => plain.extend(iter.next().map(|b| b ^ 32)),
            byte => plain.push(byte),
        }
    }
    let text = String::from_utf8_lossy(&plain);

    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let mut entry = line.to_string();
        // Çok satırlı komutlarda satır sonu ters bölüyle kaçırılır.
        while entry.ends_with('\\') {
            let Some(next) = lines.next() else { break };
            entry.pop();
            entry.push('\n');
            entry.push_str(next);
        }
        let extended = entry
            .strip_prefix(": ")
            .and_then(|rest| rest.split_once(';'))
            .and_then(|(meta, command)| {
                let time = meta.split(':').next()?.trim().parse().ok()?;
                Some((command.to_string(), Some(time)))
            });
        out.push(extended.unwrap_or((entry, None)));
    }
    out
}

fn parse_bash_history(text: &str) -> Vec<(String, Option<i64>)> {
    let mut time = None;
    let mut out = Vec::new();
    for line in text.lines() {
        match line.strip_prefix('#').map(str::parse::<i64>) {
            Some(Ok(stamp)) => time = Some(stamp),
            _ => out.push((line.to_string(), time.take())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cd_command_survives_special_characters() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("Ali'nin $(echo x) `y` \"klasörü\" {{z}}");
        fs::create_dir(&dir).unwrap();
        let command = cd_command(&dir).unwrap();
        assert!(command.starts_with(' '));
        let out = std::process::Command::new("sh")
            .args(["-c", &format!("{command} && pwd -P")])
            .output()
            .unwrap();
        let expected = dir.canonicalize().unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().trim_end(),
            expected.to_str().unwrap()
        );
        assert_eq!(cd_command(Path::new("/tmp/a\nb")), None);
    }

    #[test]
    fn zsh_history_handles_meta_bytes_and_multiline() {
        // "ş" = C5 9F; zsh 0x9F baytını 83 BF olarak yazar.
        let raw =
            b": 1700000000:0;echo \xc5\x83\xbf\n: 1700000001:2;for i in 1\\\ndo echo\nls -la\n";
        assert_eq!(
            parse_zsh_history(raw),
            vec![
                ("echo ş".to_string(), Some(1700000000)),
                ("for i in 1\ndo echo".to_string(), Some(1700000001)),
                ("ls -la".to_string(), None),
            ]
        );
    }

    #[test]
    fn bash_history_reads_timestamps() {
        assert_eq!(
            parse_bash_history("ls\n#1700000000\necho hi\n# yorum\n"),
            vec![
                ("ls".to_string(), None),
                ("echo hi".to_string(), Some(1700000000)),
                ("# yorum".to_string(), None),
            ]
        );
    }

    #[test]
    fn hook_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = async_channel::unbounded();
        let hook = open_hook(&dir.path().join("a.fifo"), tx).unwrap();
        for message in [&b"C\x1fecho a\nb\0"[..], b"D\x1f3\x1f/tmp\0"] {
            fs::write(&hook.path, message).unwrap();
        }
        assert_eq!(
            rx.recv_blocking().unwrap(),
            ShellEvent::Started("echo a\nb".into())
        );
        assert_eq!(
            rx.recv_blocking().unwrap(),
            ShellEvent::Prompt {
                code: 3,
                cwd: "/tmp".into()
            }
        );
        drop(hook);
        // Okuyucu sonlanınca kanal kapanır.
        assert!(rx.recv_blocking().is_err());
    }
}
