#!/bin/sh
# Installs the release build for the current user only. No root.
# Undo: rm ~/.local/bin/ayuz-vivobook ~/.local/bin/ayuz-vivobook-background ~/.local/share/applications/io.github.coolbuster10.ayuz.desktop \
#          ~/.local/share/icons/hicolor/512x512/apps/io.github.coolbuster10.ayuz.png
set -eu
[ "$(id -u)" != 0 ] || { echo "Run it as your normal user."; exit 1; }
cd "$(dirname "$(readlink -f "$0")")/.."
id=io.github.coolbuster10.ayuz
data=${XDG_DATA_HOME:-$HOME/.local/share}
install -Dm755 target/release/ayuz "$HOME/.local/bin/ayuz-vivobook"
install -Dm755 target/release/ayuz-background "$HOME/.local/bin/ayuz-vivobook-background"
install -Dm644 assets/trayicon.png "$data/icons/hicolor/512x512/apps/$id.png"
mkdir -p "$data/applications"
cat > "$data/applications/$id.desktop" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=Ayuz (Vivobook)
Comment=Unofficial Control Center for Asus Laptops
Exec="$HOME/.local/bin/ayuz-vivobook"
Icon=$id
Terminal=false
StartupNotify=true
StartupWMClass=$id
Categories=Settings;HardwareSettings;System;
EOF
echo "Installed: Ayuz (Vivobook)"
