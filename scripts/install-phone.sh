#!/bin/sh
# Build CameraCtrl for the phone here, then install it into the phone user's ~/.local
# (no root needed): binary, app-grid entry and icon. A running CameraCtrl keeps going with
# the old binary until it's closed.
#   PHONE=user@172.16.42.1 scripts/install-phone.sh
set -eu
cd "$(dirname "$0")/.."
PHONE="${PHONE:-user@172.16.42.1}"
SSH_OPTS="${SSH_OPTS:-}"
PROFILE="${PROFILE:-release}"
sh scripts/build-phone.sh --profile "$PROFILE"
tar -cf - -C target/aarch64-unknown-linux-musl/"$PROFILE" cameractrl -C "$PWD/data" com.vknxworks.CameraCtrl.desktop -C "$PWD/data/icons" com.vknxworks.CameraCtrl.png |
ssh $SSH_OPTS "$PHONE" 'set -e
  d=$(mktemp -d); tar -xf - -C "$d"
  mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
  install -m 755 "$d/cameractrl" ~/.local/bin/cameractrl.new && mv -f ~/.local/bin/cameractrl.new ~/.local/bin/cameractrl
  sed "s#^Exec=cameractrl#Exec=$HOME/.local/bin/cameractrl#" "$d/com.vknxworks.CameraCtrl.desktop" > ~/.local/share/applications/com.vknxworks.CameraCtrl.desktop
  install -m 644 "$d/com.vknxworks.CameraCtrl.png" ~/.local/share/icons/hicolor/256x256/apps/
  rm -rf "$d"
  gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
  update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
  echo "installed: ~/.local/bin/cameractrl"'
