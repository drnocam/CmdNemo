#!/bin/sh
# CmdNemo'yu kurar ve uygulama menüsüne simgesiyle ekler (Linux).
# Hazır pakette yanındaki programı kopyalar, kaynak kodda derler.
set -eu
cd "$(dirname "$0")"
data="${XDG_DATA_HOME:-$HOME/.local/share}"

if [ -f Cargo.toml ]; then
    cargo install --locked --path .
    bin="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin/CmdNemo"
else
    bin="$HOME/.local/bin/CmdNemo"
    install -Dm755 CmdNemo "$bin"
fi

for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "assets/icon/$size.png" \
        "$data/icons/hicolor/${size}x$size/apps/CmdNemo.png"
done
install -Dm644 assets/icon/CmdNemo.svg \
    "$data/icons/hicolor/scalable/apps/CmdNemo.svg"

# Masaüstü ortamının PATH'inde programın klasörü olmayabilir: tam yol yazılır.
mkdir -p "$data/applications"
sed "s|^Exec=.*|Exec=\"$bin\"|" CmdNemo.desktop >"$data/applications/CmdNemo.desktop"

gtk-update-icon-cache -qtf "$data/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$data/applications" 2>/dev/null || true
echo "CmdNemo: $bin"
