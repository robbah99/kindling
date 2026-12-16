#!/bin/sh
# Build and install Kindling (editor for the Atomic AmpliFire) for the current user.
# The udev rule (USB access without root) needs sudo once; the script asks before using it.
set -e
cd "$(dirname "$0")/../.."
cargo build --release
bin="$HOME/.local/bin"
mkdir -p "$bin" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/scalable/apps"
install -m 755 target/release/kindling target/release/kindling-cli "$bin/"
# Full path in the menu entry: not every desktop has ~/.local/bin on its PATH.
sed "s|^Exec=.*|Exec=$bin/kindling|" packaging/linux/kindling.desktop >"$HOME/.local/share/applications/kindling.desktop"
install -m 644 packaging/linux/kindling.svg "$HOME/.local/share/icons/hicolor/scalable/apps/"
echo "Installed kindling and kindling-cli to $bin"
rule=/etc/udev/rules.d/70-kindling.rules
if [ ! -f "$rule" ]; then
  printf "Install the udev rule %s with sudo (needed for USB access)? [y/N] " "$rule"
  read -r a
  if [ "$a" = y ] || [ "$a" = Y ]; then
    sudo install -m 644 packaging/linux/70-kindling.rules "$rule"
    sudo udevadm control --reload && sudo udevadm trigger
    echo "udev rule installed; replug the pedal."
  fi
fi
