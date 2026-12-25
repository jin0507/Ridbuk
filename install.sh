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
install -m 644 data/icons/io.github.ridbuk.Ridbuk.svg "$icons/scalable/apps/"
# Máy đã có bộ đệm icon thì phải làm mới, không thì icon mới không hiện.
if [ -f "$icons/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -f -t "$icons"
else
    touch "$icons"
fi
install -m 755 target/release/ridbuk "$bin/ridbuk"
# Ghi đường dẫn đầy đủ, vì ~/.local/bin có thể chưa nằm trong PATH của phiên đồ họa.
sed "s|^Exec=ridbuk|Exec=\"$bin/ridbuk\"|" data/io.github.ridbuk.Ridbuk.desktop \
    > "$apps/io.github.ridbuk.Ridbuk.desktop"
# App từng tên là Readbok: gỡ bản cũ đã cài, và chuyển các mặc định đang trỏ vào nó.
share="${XDG_DATA_HOME:-$HOME/.local/share}"
rm -f "$bin/readbok" "$apps/io.github.readbok.Readbok.desktop" \
    "$icons/scalable/apps/io.github.readbok.Readbok.svg"
for list in "${XDG_CONFIG_HOME:-$HOME/.config}/mimeapps.list" "$share/applications/mimeapps.list"; do
    if [ -f "$list" ]; then
        sed -i 's/io\.github\.readbok\.Readbok\.desktop/io.github.ridbuk.Ridbuk.desktop/g' "$list"
    fi
done
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
echo "Đã cài vào $bin/ridbuk"
