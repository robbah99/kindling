#!/bin/sh
# Install the downloaded Kindling (editor for the Atomic AmpliFire) for the current user (no build needed).
#
#   ./install.sh              install the programs, menu entry and icon; offer the USB rule
#   ./install.sh --rule-only  only add the USB rule (lets your user talk to the pedal)
#
# The USB rule goes to /etc/udev/rules.d and needs sudo; the script asks first.
set -e
cd "$(dirname "$0")"

install_rule() {
    rule=/etc/udev/rules.d/70-kindling.rules
    if [ -f "$rule" ] && cmp -s 70-kindling.rules "$rule"; then
        echo "USB rule already installed."
        return
    fi
    printf "Install the USB rule %s with sudo? [y/N] " "$rule"
    read -r a
    case "$a" in
        y | Y)
            sudo install -m 644 70-kindling.rules "$rule"
            sudo udevadm control --reload
            sudo udevadm trigger
            echo "USB rule installed. Unplug the pedal and plug it in again."
            ;;
        *) echo "Skipped. Without it the editor cannot open the pedal (run ./install.sh --rule-only later)." ;;
    esac
}

if [ "$1" = "--rule-only" ]; then
    install_rule
    exit 0
fi

bin="$HOME/.local/bin"
apps="$HOME/.local/share/applications"
icons="$HOME/.local/share/icons/hicolor/scalable/apps"
mkdir -p "$bin" "$apps" "$icons"
install -m 755 kindling kindling-cli "$bin/"
# Full path in the menu entry: not every desktop has ~/.local/bin on its PATH.
sed "s|^Exec=.*|Exec=$bin/kindling|" kindling.desktop >"$apps/kindling.desktop"
install -m 644 kindling.svg "$icons/"
echo "Installed Kindling to $bin (find it in your app menu)."
install_rule
