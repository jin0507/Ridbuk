#!/bin/sh
# Build bản release và cài cho riêng người dùng hiện tại. Không đổi app mặc định.
set -eu
cd "$(dirname "$0")"
# rustup cài cargo vào ~/.cargo/bin; shell chưa nạp ~/.cargo/env thì không thấy.
command -v cargo >/dev/null || PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"
mkdir -p "$bin" "$apps" "$icons/scalable/apps"
install -m 644 data/icons/io.github.readbok.Readbok.svg "$icons/scalable/apps/"
# Máy đã có bộ đệm icon thì phải làm mới, không thì icon mới không hiện.
if [ -f "$icons/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -f -t "$icons"
else
    touch "$icons"
fi
install -m 755 target/release/readbok "$bin/readbok"
# Ghi đường dẫn đầy đủ, vì ~/.local/bin có thể chưa nằm trong PATH của phiên đồ họa.
sed "s|^Exec=readbok|Exec=\"$bin/readbok\"|" data/io.github.readbok.Readbok.desktop \
    > "$apps/io.github.readbok.Readbok.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
echo "Đã cài vào $bin/readbok"
