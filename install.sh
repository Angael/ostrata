#!/bin/sh
set -eu
cd "$(dirname "$0")"
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
case "${1:-}" in
  --cli) cargo build --locked --release --no-default-features ;;
  "") cargo build --locked --release ;;
  *) echo 'Usage: ./install.sh [--cli]' >&2; exit 2 ;;
esac
mkdir -p "$bin"
install -m 755 target/release/ostrata "$bin/.ostrata-next"
mv -f "$bin/.ostrata-next" "$bin/ostrata"
if [ "$(uname -s)" = Linux ] && [ -z "${1:-}" ]; then
  mkdir -p "$data/applications" "$data/icons/hicolor/scalable/apps"
  install -m 644 assets/ostrata.svg "$data/icons/hicolor/scalable/apps/ostrata.svg"
  cat > "$data/applications/ostrata.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Ostrata
Comment=Edit and sync agent skills and instructions
Exec="$bin/ostrata" ui
Icon=ostrata
StartupWMClass=ostrata
Terminal=false
Categories=Development;
Keywords=Skills;Prompts;Codex;Claude;Agents;
DESKTOP
  if command -v update-desktop-database >/dev/null; then update-desktop-database "$data/applications"; fi
  if command -v gtk-update-icon-cache >/dev/null; then gtk-update-icon-cache -qtf "$data/icons/hicolor"; fi
  if command -v kbuildsycoca6 >/dev/null; then kbuildsycoca6 --noincremental >/dev/null; fi
fi
printf 'Installed %s/ostrata\n' "$bin"
