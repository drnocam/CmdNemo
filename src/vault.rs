//! Şifre kasası. Kayıtlar rastgele bir veri anahtarıyla, o anahtar da kullanıcının
//! parolasından türetilen anahtarla şifrelenir; parola hiçbir yerde saklanmaz.
//! Veritabanında ve yedekte yalnız şifreli hâli bulunur, adlar dahil.

use std::time::Duration;

use anyhow::{Context as _, Result};
use gpui_kit::{AppContext as _, Context, Entity, Task};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::{
    crypto::{self, Key},
    db::Op,
    i18n::tr,
    library::Library,
};

/// Bu süre kullanılmayan kasa kendiliğinden kilitlenir.
const LOCK_AFTER: Duration = Duration::from_secs(10 * 60);
/// Sürenin dolduğu bu aralıkla denetlenir; uykudan dönünce en geç bu kadarda kilitlenir.
const CHECK_EVERY: Duration = Duration::from_secs(5);
const LOCK_CONTEXT: &[u8] = b"cmdnemo-vault";

/// Kasanın parolayla şifrelenmiş veri anahtarı.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lock {
    #[serde(with = "serde_bytes")]
    pub salt: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub key: Vec<u8>,
}

/// Şifreli kayıt.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SecretRow {
    pub id: i64,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

/// Veritabanındaki kasa, olduğu gibi yedeğe de girer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sealed {
    pub lock: Lock,
    pub secrets: Vec<SecretRow>,
}

/// Çözülmüş kayıt. Bilerek `Debug` değildir: günlüğe düşmesin.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Secret {
    #[serde(skip)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub password: String,
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

struct Open {
    key: Key,
    secrets: Vec<Secret>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    /// Parola henüz belirlenmedi.
    Missing,
    Locked,
    Open,
}

pub struct Vault {
    library: Entity<Library>,
    sealed: Option<Sealed>,
    open: Option<Open>,
    /// Kasanın son kullanıldığı an (bkz. `uptime`).
    used: Duration,
    /// Kasa açıkken süreyi denetler.
    timer: Option<Task<()>>,
}

/// Bilgisayar açıldığından beri geçen süre, uyku dahil. `Instant` Linux'ta uykuyu saymaz.
#[cfg(target_os = "linux")]
fn uptime() -> Duration {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` geçerli ve yazılabilir bir timespec'tir.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

#[cfg(not(target_os = "linux"))]
fn uptime() -> Duration {
    static START: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed()
}

fn expired(used: Duration, now: Duration) -> bool {
    now.saturating_sub(used) >= LOCK_AFTER
}

fn lock_with(password: &str, key: &Key) -> Result<Lock> {
    let salt: [u8; crypto::SALT] = crypto::random()?;
    let outer = crypto::derive(password, &salt)?;
    Ok(Lock {
        salt: salt.to_vec(),
        key: crypto::seal(&outer, LOCK_CONTEXT, &key[..])?,
    })
}

/// Parola yanlışsa `None`.
fn unlock_with(password: &str, lock: &Lock) -> Result<Option<Key>> {
    let outer = crypto::derive(password, &lock.salt)?;
    let Some(plain) = crypto::open(&outer, LOCK_CONTEXT, &lock.key) else {
        return Ok(None);
    };
    let mut key = Key::default();
    if plain.len() != key.len() {
        return Ok(None);
    }
    key.copy_from_slice(&plain);
    Ok(Some(key))
}

/// Kayıt kendi kimliğine bağlanır; şifreli satırlar birbirinin yerine konamaz.
fn context_of(id: i64) -> Vec<u8> {
    [b"cmdnemo-secret".as_slice(), &id.to_le_bytes()].concat()
}

fn seal(key: &Key, secret: &Secret) -> Result<SecretRow> {
    let mut plain = zeroize::Zeroizing::new(Vec::new());
    ciborium::into_writer(secret, &mut *plain)?;
    Ok(SecretRow {
        id: secret.id,
        data: crypto::seal(key, &context_of(secret.id), &plain)?,
    })
}

fn unseal(key: &Key, row: &SecretRow) -> Option<Secret> {
    let plain = crypto::open(key, &context_of(row.id), &row.data)?;
    let mut secret: Secret = ciborium::from_reader(&plain[..]).ok()?;
    secret.id = row.id;
    Some(secret)
}

impl Vault {
    pub fn new(library: Entity<Library>, sealed: Option<Sealed>) -> Self {
        Self {
            library,
            sealed,
            open: None,
            used: Duration::ZERO,
            timer: None,
        }
    }

    pub fn status(&self) -> Status {
        match (&self.open, &self.sealed) {
            (Some(_), _) => Status::Open,
            (None, Some(_)) => Status::Locked,
            (None, None) => Status::Missing,
        }
    }

    /// Ada göre sıralı kayıtlar; kasa kilitliyken boş.
    pub fn secrets(&self) -> &[Secret] {
        self.open.as_ref().map_or(&[], |open| &open.secrets)
    }

    pub fn secret(&self, id: i64) -> Option<&Secret> {
        self.secrets().iter().find(|secret| secret.id == id)
    }

    /// Kilitlenme süresini baştan başlatır; süre zaten dolduysa kasayı kilitler.
    /// Uykudan yeni dönülmüş olabilir: kayıt okunmadan önce çağrılmalı.
    pub fn touch(&mut self, cx: &mut Context<Self>) {
        if self.open.is_none() {
            return;
        }
        let now = uptime();
        if expired(self.used, now) {
            self.lock(cx);
        } else {
            self.used = now;
        }
    }

    fn start_timer(&mut self, cx: &mut Context<Self>) {
        self.used = uptime();
        self.timer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CHECK_EVERY).await;
                let open = this.update(cx, |this, cx| {
                    if expired(this.used, uptime()) {
                        this.lock(cx);
                    }
                    this.open.is_some()
                });
                if !matches!(open, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub fn lock(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        self.timer = None;
        cx.notify();
    }

    /// Kasa yoksa bu parolayla kurar, varsa açar. Parola yanlışsa `false`.
    pub fn unlock(&mut self, password: String, cx: &mut Context<Self>) -> Task<Result<bool>> {
        let sealed = self.sealed.clone();
        let created = sealed.is_none();
        let work = cx.background_spawn(async move {
            let password = zeroize::Zeroizing::new(password);
            let (lock, key, rows) = match sealed {
                Some(sealed) => {
                    let Some(key) = unlock_with(&password, &sealed.lock)? else {
                        return Ok(None);
                    };
                    (sealed.lock, key, sealed.secrets)
                }
                None => {
                    let key = crypto::random_key()?;
                    (lock_with(&password, &key)?, key, Vec::new())
                }
            };
            let secrets = rows.iter().filter_map(|row| unseal(&key, row)).collect();
            anyhow::Ok(Some((lock, Open { key, secrets })))
        });
        cx.spawn(async move |this, cx| {
            let Some((lock, mut open)) = work.await? else {
                return Ok(false);
            };
            sort(&mut open.secrets);
            this.update(cx, |this, cx| {
                if created {
                    // Başka bir ekran bu arada kurduysa onunki geçerlidir.
                    if this.sealed.is_some() {
                        return false;
                    }
                    this.library.read(cx).write(Op::PutLock(lock.clone()));
                    this.sealed = Some(Sealed {
                        lock,
                        secrets: Vec::new(),
                    });
                } else if this.sealed.as_ref().map(|sealed| &sealed.lock) != Some(&lock) {
                    // Bu arada sıfırlandı ya da parolası değişti.
                    return false;
                }
                this.open = Some(open);
                this.start_timer(cx);
                cx.notify();
                true
            })
        })
    }

    /// Kayıtlar aynı kalır, yalnız veri anahtarı yeni parolayla şifrelenir.
    pub fn change_password(
        &mut self,
        password: String,
        cx: &mut Context<Self>,
    ) -> Task<Result<bool>> {
        let Some(key) = self.open.as_ref().map(|open| open.key.clone()) else {
            return Task::ready(Ok(false));
        };
        let work =
            cx.background_spawn(async move { lock_with(&zeroize::Zeroizing::new(password), &key) });
        cx.spawn(async move |this, cx| {
            let lock = work.await?;
            this.update(cx, |this, cx| {
                // Bu arada sıfırlanan ya da kilitlenen kasaya dokunulmaz.
                let (Some(sealed), Some(_)) = (&mut this.sealed, &this.open) else {
                    return false;
                };
                sealed.lock = lock.clone();
                this.library.read(cx).write(Op::PutLock(lock));
                this.touch(cx);
                true
            })
        })
    }

    /// Ekler (kimliği 0) ya da değiştirir; kimliği döner. Kasa açık olmalı.
    pub fn save(&mut self, mut secret: Secret, cx: &mut Context<Self>) -> Result<i64> {
        let (Some(open), Some(sealed)) = (&mut self.open, &mut self.sealed) else {
            anyhow::bail!(tr!("vault.locked"));
        };
        if secret.id == 0 {
            // Çözülemeyen kayıtların kimliği de yeniden kullanılmaz.
            secret.id = sealed.secrets.iter().map(|row| row.id).max().unwrap_or(0) + 1;
        }
        let id = secret.id;
        let row = seal(&open.key, &secret).context(tr!("vault.save_failed"))?;
        match sealed.secrets.iter_mut().find(|slot| slot.id == id) {
            Some(slot) => *slot = row.clone(),
            None => sealed.secrets.push(row.clone()),
        }
        open.secrets.retain(|slot| slot.id != id);
        open.secrets.push(secret);
        sort(&mut open.secrets);
        self.library.read(cx).write(Op::PutSecret(row));
        self.touch(cx);
        cx.notify();
        Ok(id)
    }

    pub fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(sealed) = &mut self.sealed {
            sealed.secrets.retain(|row| row.id != id);
        }
        if let Some(open) = &mut self.open {
            open.secrets.retain(|secret| secret.id != id);
        }
        self.library.read(cx).write(Op::DeleteSecret(id));
        self.touch(cx);
        cx.notify();
    }

    /// Parola unutulduğunda: bütün şifreler silinir, diğer kayıtlar kalır.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.sealed = None;
        self.library.read(cx).write(Op::ResetVault);
        self.lock(cx);
    }
}

fn sort(secrets: &mut [Secret]) {
    secrets.sort_by_cached_key(|secret| (crate::fuzzy::fold(&secret.name), secret.id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_expires_only_after_the_whole_idle_time() {
        let used = Duration::from_secs(1000);
        assert!(!expired(used, used));
        assert!(!expired(used, used + LOCK_AFTER - Duration::from_secs(1)));
        assert!(expired(used, used + LOCK_AFTER));
        assert!(uptime() <= uptime());
    }

    #[test]
    fn password_opens_the_key_and_rows_hide_everything() {
        let key = crypto::random_key().unwrap();
        let lock = lock_with("ana parola", &key).unwrap();
        assert!(unlock_with("yanlış", &lock).unwrap().is_none());
        let opened = unlock_with("ana parola", &lock).unwrap().unwrap();
        assert!(*opened == *key);

        let secret = Secret {
            id: 3,
            name: "sunucu".into(),
            user: "root".into(),
            password: "çok gizli".into(),
        };
        let row = seal(&key, &secret).unwrap();
        for hidden in ["sunucu", "root", "çok gizli"] {
            let hidden = hidden.as_bytes();
            assert!(!row.data.windows(hidden.len()).any(|part| part == hidden));
        }
        assert!(unseal(&opened, &row).unwrap() == secret);
        // Başka kaydın yerine konan satır açılmaz.
        assert!(unseal(&key, &SecretRow { id: 4, ..row }).is_none());
    }
}
