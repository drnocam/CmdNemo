//! Masaüstü bildirimine eşlik eden kısa ses. Sistemin kendi ses dosyası,
//! kurulu olan ilk oynatıcıyla çalınır; hiçbiri yoksa sessiz kalınır.

use std::process::{Command, Stdio};

const NAME: &str = "message-new-instant";
const FILE: &str = "/usr/share/sounds/freedesktop/stereo/message-new-instant.oga";

/// Oynatıcılar, denenme sırasıyla. İlki masaüstünün ses temasını kullanır.
const PLAYERS: [(&str, &[&str]); 3] = [
    ("canberra-gtk-play", &["-i", NAME]),
    ("pw-play", &[FILE]),
    ("paplay", &[FILE]),
];

/// Sesi arka planda çalar; arayüzü bekletmez.
pub fn play() {
    let _ = std::thread::Builder::new()
        .name("notification-sound".to_string())
        .spawn(|| {
            PLAYERS.iter().any(|(program, args)| {
                Command::new(program)
                    .args(*args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success())
            })
        });
}
