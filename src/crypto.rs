//! Parolayla şifreleme: anahtar Argon2id ile türetilir, veri XChaCha20-Poly1305 ile
//! şifrelenir. Hem kasa hem parolalı yedek bunu kullanır.

use anyhow::{Result, anyhow};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    Key as CipherKey, KeyInit as _, XChaCha20Poly1305, XNonce,
    aead::{Aead as _, Payload},
};
use zeroize::Zeroizing;

pub const SALT: usize = 16;
const NONCE: usize = 24;

/// Türetme maliyeti (64 MiB, 3 geçiş). Değişirse eski kasalar ve yedekler açılmaz.
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;

/// Bırakılırken bellekten silinir.
pub type Key = Zeroizing<[u8; 32]>;

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|err| anyhow!("{err}"))?;
    Ok(bytes)
}

pub fn random_key() -> Result<Key> {
    Ok(Zeroizing::new(random()?))
}

/// Bilerek yavaştır; arayüz iş parçacığında çağrılmaz.
pub fn derive(password: &str, salt: &[u8]) -> Result<Key> {
    let params = Params::new(MEMORY_KIB, PASSES, 1, Some(32)).map_err(|err| anyhow!("{err}"))?;
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|err| anyhow!("{err}"))?;
    Ok(key)
}

/// Rastgele nonce ve ardından şifreli veri. `context` şifrelenmez ama değişirse açılmaz.
pub fn seal(key: &Key, context: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; NONCE] = random()?;
    let sealed = cipher(key)
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plain,
                aad: context,
            },
        )
        .map_err(|err| anyhow!("{err}"))?;
    Ok([&nonce[..], &sealed].concat())
}

/// Parola yanlışsa ya da veri değişmişse `None`.
pub fn open(key: &Key, context: &[u8], sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (nonce, sealed) = sealed.split_first_chunk::<NONCE>()?;
    cipher(key)
        .decrypt(
            &XNonce::from(*nonce),
            Payload {
                msg: sealed,
                aad: context,
            },
        )
        .ok()
        .map(Zeroizing::new)
}

fn cipher(key: &Key) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(&CipherKey::from(**key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_with_the_same_key_context_and_data() {
        let salt: [u8; SALT] = random().unwrap();
        let key = derive("parola", &salt).unwrap();
        assert!(*key == *derive("parola", &salt).unwrap());
        assert!(*key != *derive("Parola", &salt).unwrap());

        let sealed = seal(&key, b"a", b"gizli").unwrap();
        assert_eq!(open(&key, b"a", &sealed).unwrap().as_slice(), b"gizli");
        assert!(open(&key, b"b", &sealed).is_none());
        assert!(open(&random_key().unwrap(), b"a", &sealed).is_none());
        let mut broken = sealed.clone();
        *broken.last_mut().unwrap() ^= 1;
        assert!(open(&key, b"a", &broken).is_none());
        assert!(open(&key, b"a", b"kisa").is_none());
        assert!(seal(&key, b"a", b"gizli").unwrap() != sealed);
    }
}
