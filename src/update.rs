//! GitHub'daki yeni sürümü haber verir, istenince indirip kurar.
//!
//! Açılıştan biraz sonra ve program açık kaldıkça günde bir kez kendiliğinden denetlenir.
//! Kurulum yalnız kullanıcı isteyince yapılır; çalışan terminallere dokunmaz, yeni sürüm
//! sonraki açılışta geçerli olur.

use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use sha2::{Digest as _, Sha256};

use crate::{
    i18n::tr,
    library::{Library, now},
};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Açılışı yavaşlatmamak için ilk denetim biraz bekler.
const FIRST_CHECK: Duration = Duration::from_secs(10);
/// Vaktin gelip gelmediğine bakma aralığı. Bilgisayar uyuyunca zamanlayıcı da
/// durduğundan tek bir günlük bekleme yerine saat başı takvime bakılır; ağ yokken
/// başarısız olan denetim de böylece bir saat sonra yinelenir.
const TICK: Duration = Duration::from_secs(60 * 60);
/// İki denetim arasındaki süre (ms).
const EVERY: i64 = 24 * 60 * 60 * 1000;
/// Paket bundan büyükse indirme kesilir.
const MAX_PACKAGE: u64 = 300 * 1024 * 1024;

const ENABLED: &str = "update_check";
const CHECKED_AT: &str = "update_checked_at";
/// Bulunup henüz kurulmamış olabilecek sürüm.
const FOUND: &str = "update_found";

type Version = (u64, u64, u64);

#[derive(Clone, Debug, PartialEq)]
struct Release {
    version: String,
    page: String,
    /// Bu bilgisayara uyan paket; yoksa yalnız sayfası açılabilir.
    package: Option<Package>,
}

#[derive(Clone, Debug, PartialEq)]
struct Package {
    url: String,
    sha256: String,
}

enum State {
    Idle,
    Checking,
    Latest,
    Available(Release),
    /// Yüzde olarak indirme; 100 olunca kuruluyor.
    Installing(Release, u8),
    Installed(Release),
    /// Sürüm biliniyorsa kurulum, yoksa denetim başarısız olmuştur.
    Failed(Option<Release>, SharedString),
}

enum Step {
    Percent(u8),
    Done(Result<()>),
}

pub struct Updater {
    library: Entity<Library>,
    state: State,
    /// Açılıştaki program dosyası: kurulumdan sonra /proc/self/exe silinmiş görünür.
    program: Option<PathBuf>,
    _schedule: Task<()>,
    _work: Option<Task<()>>,
}

struct Shared(Entity<Updater>);

impl Global for Shared {}

pub fn init(library: Entity<Library>, cx: &mut App) {
    let program = env::current_exe().ok();
    if let Some(program) = &program {
        cx.set_restart_path(program.clone());
    }
    let updater = cx.new(|cx| Updater {
        library,
        state: State::Idle,
        program,
        _schedule: cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_CHECK).await;
            let mut first = true;
            while this
                .update(cx, |this: &mut Updater, cx| this.check_if_due(first, cx))
                .is_ok()
            {
                first = false;
                cx.background_executor().timer(TICK).await;
            }
        }),
        _work: None,
    });
    cx.set_global(Shared(updater));
}

pub fn shared(cx: &App) -> Entity<Updater> {
    cx.global::<Shared>().0.clone()
}

pub fn enabled(library: &Library) -> bool {
    library.setting(ENABLED) != Some("false")
}

pub fn set_enabled(library: &mut Library, enabled: bool) {
    library.set_setting(ENABLED, enabled);
}

impl Updater {
    /// Kullanıcının ilgilenmesi gereken sürüm; başlık çubuğunda gösterilir.
    pub fn pending(&self) -> Option<&str> {
        match &self.state {
            State::Available(release)
            | State::Installing(release, _)
            | State::Installed(release)
            | State::Failed(Some(release), _) => Some(&release.version),
            _ => None,
        }
    }

    fn check_if_due(&mut self, first: bool, cx: &mut Context<Self>) {
        let library = self.library.read(cx);
        let last = library.setting(CHECKED_AT).and_then(|at| at.parse().ok());
        // Önceki açılışta bulunan sürüm kurulmadıysa bir gün beklemeden yine gösterilsin.
        let waiting = first && library.setting(FOUND).is_some_and(is_newer);
        if enabled(library) && (waiting || is_due(last, now())) {
            self.check(false, cx);
        }
    }

    /// Kendiliğinden yapılan denetim sessizdir: yalnız yeni sürüm bulursa görünür.
    fn check(&mut self, asked: bool, cx: &mut Context<Self>) {
        if matches!(
            self.state,
            State::Checking | State::Installing(..) | State::Installed(_)
        ) {
            return;
        }
        if asked {
            self.state = State::Checking;
            cx.notify();
        }
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || tx.send_blocking(latest()));
        self._work = Some(cx.spawn(async move |this, cx| {
            let result = rx.recv().await.unwrap_or_else(|err| Err(err.into()));
            this.update(cx, |this, cx| this.checked(result, asked, cx))
                .ok();
        }));
    }

    fn checked(&mut self, result: Result<Release>, asked: bool, cx: &mut Context<Self>) {
        match result {
            Ok(release) => {
                self.library.update(cx, |library, _| {
                    library.set_setting(CHECKED_AT, now());
                    library.set_setting(FOUND, &release.version);
                });
                self.state = if is_newer(&release.version) {
                    State::Available(release)
                } else {
                    State::Latest
                };
            }
            Err(err) if asked => self.state = State::Failed(None, format!("{err:#}").into()),
            Err(err) => eprintln!("{}: {err:#}", tr!("update.check_failed")),
        }
        cx.notify();
    }

    fn install(&mut self, release: Release, cx: &mut Context<Self>) {
        let (Some(package), Some(program)) = (release.package.clone(), self.program.clone()) else {
            return;
        };
        self.state = State::Installing(release.clone(), 0);
        cx.notify();
        let version = release.version.clone();
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let result = install(&package, &version, &program, |percent| {
                let _ = tx.send_blocking(Step::Percent(percent));
            });
            let _ = tx.send_blocking(Step::Done(result));
        });
        self._work = Some(cx.spawn(async move |this, cx| {
            while let Ok(step) = rx.recv().await {
                let release = release.clone();
                let state = match step {
                    Step::Percent(percent) => State::Installing(release, percent),
                    Step::Done(Ok(())) => State::Installed(release),
                    Step::Done(Err(err)) => State::Failed(Some(release), format!("{err:#}").into()),
                };
                let shown = this.update(cx, |this, cx| {
                    this.state = state;
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
            }
        }));
    }

    fn installable(&self, release: &Release) -> bool {
        release.package.is_some() && self.program.as_deref().is_some_and(replaceable)
    }

    fn check_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("update-check")
            .outline()
            .small()
            .label(tr!("update.check"))
            .on_click(cx.listener(|this, _, _, cx| this.check(true, cx)))
    }

    /// Kurulabiliyorsa kurma, kurulamıyorsa indirme sayfası düğmesi.
    fn install_buttons(&self, release: &Release, cx: &mut Context<Self>) -> Div {
        let installable = self.installable(release);
        let page = release.page.clone();
        let wanted = release.clone();
        h_flex()
            .gap_2()
            .when(installable, |el| {
                el.child(
                    Button::new("update-install")
                        .primary()
                        .small()
                        .label(tr!("update.install"))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.install(wanted.clone(), cx)),
                        ),
                )
            })
            .child(
                Button::new("update-page")
                    .outline()
                    .small()
                    .icon(Lucide::ExternalLink)
                    .label(if installable {
                        tr!("update.notes")
                    } else {
                        tr!("update.download_page")
                    })
                    .on_click(move |_, _, cx| cx.open_url(&page)),
            )
    }
}

/// Hakkında penceresindeki güncelleme bölümü.
impl Render for Updater {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let section = v_flex().w_full().gap_2().items_center();
        match &self.state {
            State::Idle => section.child(self.check_button(cx)),
            State::Checking => section.child(self.check_button(cx).loading(true)),
            State::Latest => section
                .child(div().text_color(muted).child(tr!("update.latest")))
                .child(self.check_button(cx)),
            State::Available(release) => section
                .child(tr!("update.available", version = release.version))
                .child(self.install_buttons(release, cx)),
            State::Installing(_, 100) => section.child(tr!("update.installing")),
            State::Installing(_, percent) => {
                section.child(tr!("update.downloading", percent = percent))
            }
            State::Installed(release) => section
                .child(tr!("update.installed", version = release.version))
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr!("update.restart_hint")),
                )
                .child(
                    Button::new("update-restart")
                        .primary()
                        .small()
                        .label(tr!("update.restart"))
                        .on_click(|_, _, cx| cx.restart()),
                ),
            State::Failed(release, error) => {
                let title = match release {
                    Some(_) => tr!("update.install_failed"),
                    None => tr!("update.check_failed"),
                };
                section
                    .child(div().text_color(danger).child(title))
                    .child(div().text_xs().text_color(muted).child(error.clone()))
                    .child(match release {
                        Some(release) => self.install_buttons(release, cx).into_any_element(),
                        None => self.check_button(cx).into_any_element(),
                    })
            }
        }
    }
}

// ---- Karar ----

fn is_due(last: Option<i64>, now: i64) -> bool {
    // Saat geri alındıysa gelecekte kalan kayıt denetimi durdurmasın.
    last.is_none_or(|last| last > now || now - last >= EVERY)
}

/// `1.2.3` ya da `v1.2.3`; ön sürümler tanınmaz.
fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut next = || parts.next()?.parse().ok();
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

fn is_newer(version: &str) -> bool {
    parse_version(version) > parse_version(CURRENT)
}

/// Yalnız bir `bin` klasörüne kurulmuş ve yazılabilen program değiştirilir: derleme
/// çıktısı, açılmış paket ya da dağıtımın paketi (root'un dosyası) değiştirilmez.
fn replaceable(program: &Path) -> bool {
    let Some(dir) = program.parent().filter(|dir| dir.ends_with("bin")) else {
        return false;
    };
    let Ok(dir) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: `dir` geçerli, NUL ile biten bir dizgidir.
    unsafe { libc::access(dir.as_ptr(), libc::W_OK) == 0 }
}

// ---- GitHub ----

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(concat!("CmdNemo/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn latest_url() -> String {
    // Yayımlamadan deneyebilmek için; yayım derlemesinde yoktur.
    #[cfg(debug_assertions)]
    if let Ok(url) = env::var("CMDNEMO_UPDATE_URL") {
        return url;
    }
    format!(
        "{}/releases/latest",
        REPOSITORY.replace("https://github.com/", "https://api.github.com/repos/")
    )
}

/// Son yayım. Taslaklar ve ön sürümler buna girmez.
fn latest() -> Result<Release> {
    let text = agent(Duration::from_secs(60))
        .get(latest_url())
        .header("Accept", "application/vnd.github+json")
        .call()?
        .body_mut()
        .read_to_string()?;
    parse_release(&text)
}

fn parse_release(text: &str) -> Result<Release> {
    let json: serde_json::Value = serde_json::from_str(text)?;
    let tag = json["tag_name"].as_str().context("tag_name")?;
    parse_version(tag).with_context(|| format!("tag_name: {tag}"))?;
    let version = tag.strip_prefix('v').unwrap_or(tag).to_string();
    // Ad release.yml'de verilir.
    let name = format!("CmdNemo-{tag}-linux-{}.tar.gz", env::consts::ARCH);
    let package = json["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|asset| asset["name"] == name.as_str())
        .and_then(|asset| {
            Some(Package {
                url: asset["browser_download_url"].as_str()?.to_string(),
                sha256: asset["digest"].as_str()?.strip_prefix("sha256:")?.into(),
            })
        });
    Ok(Release {
        version,
        page: format!("{REPOSITORY}/releases/tag/{tag}"),
        package,
    })
}

// ---- Kurulum ----

fn install(
    package: &Package,
    version: &str,
    program: &Path,
    progress: impl FnMut(u8),
) -> Result<()> {
    let archive = download(package, progress)?;
    // /tmp'den program çalıştırmak yasak olabilir; önbellek klasörü kullanılır.
    let cache = dirs::cache_dir()
        .unwrap_or_else(env::temp_dir)
        .join("CmdNemo");
    fs::create_dir_all(&cache)?;
    let dir = tempfile::Builder::new()
        .prefix("update-")
        .tempdir_in(&cache)?;
    let file = dir.path().join("package.tar.gz");
    fs::write(&file, archive)?;
    run(Command::new("tar")
        .args(["--strip-components=1", "--no-same-owner", "-xzf"])
        .arg(&file)
        .arg("-C")
        .arg(dir.path()))?;
    // Bu bilgisayarda açılamayan (ör. eski glibc) program çalışanın yerine geçmesin.
    let shown = run(Command::new(dir.path().join("CmdNemo")).arg("--version"))?;
    ensure!(shown.trim() == format!("CmdNemo {version}"), "{shown}");
    run(Command::new("sh")
        .arg(dir.path().join("install.sh"))
        .env("CMDNEMO_BIN", program))?;
    Ok(())
}

fn download(package: &Package, mut progress: impl FnMut(u8)) -> Result<Vec<u8>> {
    let response = agent(Duration::from_secs(30 * 60))
        .get(&package.url)
        .call()?;
    let total = response.body().content_length().unwrap_or(0);
    let mut body = response.into_body().into_reader().take(MAX_PACKAGE);
    let mut archive = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut shown = 0;
    loop {
        let count = body.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        archive.extend_from_slice(&buffer[..count]);
        // 100, indirme bitip doğrulanınca bildirilir.
        let percent = (archive.len() as u64 * 100).checked_div(total).unwrap_or(0);
        let percent = percent.min(99) as u8;
        if percent != shown {
            shown = percent;
            progress(percent);
        }
    }
    verify(&archive, &package.sha256)?;
    progress(100);
    Ok(archive)
}

fn verify(archive: &[u8], sha256: &str) -> Result<()> {
    let actual: String = Sha256::digest(archive)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    ensure!(
        actual.eq_ignore_ascii_case(sha256),
        tr!("update.bad_checksum")
    );
    Ok(())
}

fn run(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .map_err(|err| anyhow!(err).context(name.clone()))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        bail!("{name}: {}", error.trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::Path};

    use super::{
        CURRENT, EVERY, is_due, is_newer, parse_release, parse_version, replaceable, verify,
    };

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(parse_version("v1.2.10"), Some((1, 2, 10)));
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
        for bad in ["", "v1.2", "1.2.3.4", "1.2.3-beta"] {
            assert_eq!(parse_version(bad), None);
            assert!(!is_newer(bad));
        }
        assert!(!is_newer(CURRENT));
        assert!(is_newer("v999.0.0"));
    }

    #[test]
    fn checks_once_a_day() {
        let now = 10 * EVERY;
        assert!(is_due(None, now));
        assert!(!is_due(Some(now - EVERY + 1), now));
        assert!(is_due(Some(now - EVERY), now));
        assert!(is_due(Some(now + 1), now));
    }

    #[test]
    fn release_needs_a_matching_package_with_a_checksum() {
        let name = format!("CmdNemo-v1.2.3-linux-{}.tar.gz", env::consts::ARCH);
        let release = |digest: &str| {
            let text = format!(
                r#"{{"tag_name":"v1.2.3","assets":[
                    {{"name":"{name}.sha256","browser_download_url":"b","digest":"sha256:00"}},
                    {{"name":"{name}","browser_download_url":"a","digest":{digest}}}]}}"#
            );
            parse_release(&text).unwrap()
        };
        let found = release(r#""sha256:ab""#);
        assert_eq!(found.version, "1.2.3");
        assert!(found.page.ends_with("/releases/tag/v1.2.3"));
        let package = found.package.unwrap();
        assert_eq!((&*package.url, &*package.sha256), ("a", "ab"));
        assert_eq!(release("null").package, None);
        assert!(parse_release(r#"{"message":"Not Found"}"#).is_err());
    }

    #[test]
    fn changed_package_is_rejected() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(verify(b"", empty).is_ok());
        assert!(verify(b"x", empty).is_err());
    }

    #[test]
    fn only_installed_programs_are_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        assert!(replaceable(&bin.join("CmdNemo")));
        assert!(!replaceable(&dir.path().join("CmdNemo")));
        assert!(!replaceable(Path::new("/nonexistent/bin/CmdNemo")));
    }
}
