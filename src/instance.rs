//! Programın tek kopya çalışmasını sağlar. İkinci kopya, çalışandan penceresini
//! öne getirmesini isteyip kapanır.

use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io,
    os::{
        linux::net::SocketAddrExt as _,
        unix::net::{SocketAddr, UnixListener, UnixStream},
    },
    path::Path,
};

use anyhow::{Context as _, Result};

use crate::i18n::tr;

/// Programın CmdNemo olmadan önceki adı.
pub const OLD_NAME: &str = "cmd-memory-term";

/// `None` dönerse program bu veritabanıyla zaten çalışıyor ve uyarıldı.
/// Kanal, başka bir kopya açılmak istendikçe ileti alır.
pub fn claim(database: &Path) -> Result<Option<async_channel::Receiver<()>>> {
    let address = address(database)?;
    let listener = match UnixListener::bind_addr(&address) {
        Ok(listener) => listener,
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => {
            UnixStream::connect_addr(&address).context(tr!("app.unreachable"))?;
            return Ok(None);
        }
        Err(err) => return Err(err).context(tr!("app.lock_failed")),
    };
    let (tx, rx) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("instance".into())
        .spawn(move || {
            for stream in listener.incoming() {
                if stream.is_ok() && tx.send_blocking(()).is_err() {
                    break;
                }
            }
        })?;
    Ok(Some(rx))
}

/// Kilidi süreç bitmeden bırakır: pencere kapandıktan sonra ekran kartı
/// sürücüsünün toparlanması saniyeler sürebilir, o arada program yeniden açılabilsin.
pub fn release(database: &Path, reopened: &async_channel::Receiver<()>) {
    reopened.close();
    // Dinleyen iş parçacığını uyandırır; kanal kapalı olduğundan döngüsü biter.
    let _ = address(database).and_then(|address| UnixStream::connect_addr(&address));
}

/// Programın eski adlı sürümü bu veritabanını kullanıyor mu?
pub fn old_version_running(database: &Path) -> bool {
    named_address(OLD_NAME, database)
        .and_then(|address| UnixStream::connect_addr(&address))
        .is_ok()
}

/// Soyut adresin dosyası yoktur: süreç çökse de kilit kendiliğinden kalkar.
fn address(database: &Path) -> io::Result<SocketAddr> {
    named_address("CmdNemo", database)
}

fn named_address(name: &str, database: &Path) -> io::Result<SocketAddr> {
    let mut hash = DefaultHasher::new();
    database.hash(&mut hash);
    SocketAddr::from_abstract_name(format!("{name}-{:016x}", hash.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_claim_notifies_the_first() {
        let path = format!("/test/{}", std::process::id());
        let first = claim(Path::new(&path)).unwrap().unwrap();
        assert!(first.is_empty());
        assert!(claim(Path::new(&path)).unwrap().is_none());
        first.recv_blocking().unwrap();
        // Başka veritabanı, başka kopya.
        assert!(claim(Path::new(&format!("{path}-2"))).unwrap().is_some());
    }

    #[test]
    fn released_lock_can_be_claimed_again() {
        let path = format!("/test/release-{}", std::process::id());
        let path = Path::new(&path);
        let first = claim(path).unwrap().unwrap();
        release(path, &first);
        let again = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            matches!(claim(path), Ok(Some(_)))
        });
        assert!(again);
    }
}
