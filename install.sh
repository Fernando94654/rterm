#!/usr/bin/env bash
# Builds rterm and installs it for the current user (no sudo).
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
install -Dm755 target/release/rterm "$HOME/.local/bin/rterm"
install -Dm644 data/rterm.desktop "$HOME/.local/share/applications/dev.rterm.Rterm.desktop"
cfg="${XDG_CONFIG_HOME:-$HOME/.config}/rterm"
mkdir -p "$cfg/setups" && chmod 700 "$cfg" "$cfg/setups"
[ -e "$cfg/config.toml" ] || install -m600 examples/config.toml "$cfg/config.toml"
for f in examples/setups/*.toml; do
  [ -e "$cfg/setups/$(basename "$f")" ] || install -m600 "$f" "$cfg/setups/"
done
echo "Installed to ~/.local/bin/rterm; config in $cfg"
