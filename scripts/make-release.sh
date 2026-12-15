#!/bin/sh
# Builds the phone release tarball: CameraCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (cameractrl, icon, desktop entry, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release
R=target/release-pkg/CameraCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/cameractrl "$R/"
cp data/com.vknxworks.CameraCtrl.desktop data/com.vknxworks.CameraCtrl.metainfo.xml data/icons/com.vknxworks.CameraCtrl.png LICENSE "$R/"
cat > "$R/install.sh" <<'INST'
#!/bin/sh
# Installs CameraCtrl for the current user (no root). Run on the phone:  sh install.sh
# Needs GTK, libadwaita, libcamera, the keyring and GStreamer (with the phone's video encoder):
#   sudo apk add gtk4.0 libadwaita libcamera libcamera-ipa gnome-keyring gst-plugins-base gst-plugins-good gst-plugins-bad
set -eu
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 cameractrl ~/.local/bin/cameractrl.new && mv -f ~/.local/bin/cameractrl.new ~/.local/bin/cameractrl
sed "s#^Exec=cameractrl#Exec=$HOME/.local/bin/cameractrl#" com.vknxworks.CameraCtrl.desktop > ~/.local/share/applications/com.vknxworks.CameraCtrl.desktop
install -m 644 com.vknxworks.CameraCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
echo "CameraCtrl installed. Open it from the app grid."
INST
chmod +x "$R/install.sh"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
