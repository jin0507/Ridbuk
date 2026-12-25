#!/bin/sh
# Build bản release và cài cho riêng người dùng hiện tại. Không đổi app mặc định.
set -eu
cd "$(dirname "$0")"
# rustup cài cargo vào ~/.cargo/bin; shell chưa nạp ~/.cargo/env thì không thấy.
command -v cargo >/dev/null || PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$bin" "$apps"
install -m 755 target/release/readbok "$bin/readbok"
# Ghi đường dẫn đầy đủ, vì ~/.local/bin có thể chưa nằm trong PATH của phiên đồ họa.
sed "s|^Exec=readbok|Exec=\"$bin/readbok\"|" data/io.github.readbok.Readbok.desktop \
    > "$apps/io.github.readbok.Readbok.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
echo "Đã cài vào $bin/readbok"
