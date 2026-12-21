#!/bin/sh
set -eu
umask 022
cd "$(dirname "$0")/../.."
cargo build --locked --workspace --release
target=${CARGO_TARGET_DIR:-target}
bin=$target/release/lenseye
version=$("$bin" --version | awk '{print $2}')
arch=$(dpkg --print-architecture)
stage=$(mktemp -d "$target/lenseye-package.XXXXXX")
trap 'rm -rf "$stage"' EXIT
chmod 755 "$stage"
mkdir -p "$target/debian" "$stage/DEBIAN"
install -Dm755 "$bin" "$stage/usr/bin/lenseye"
strip --strip-unneeded "$stage/usr/bin/lenseye"
install -Dm644 packaging/desktop/io.github.lenseye.Lenseye.desktop \
    "$stage/usr/share/applications/io.github.lenseye.Lenseye.desktop"
install -Dm644 packaging/desktop/lenseye.svg \
    "$stage/usr/share/icons/hicolor/scalable/apps/io.github.lenseye.Lenseye.svg"
install -Dm644 packaging/desktop/lenseye.service "$stage/usr/lib/systemd/user/lenseye.service"
install -Dm644 LICENSE "$stage/usr/share/doc/lenseye/copyright"
mkdir -p "$stage/usr/share/bash-completion/completions" "$stage/usr/share/zsh/site-functions" "$stage/usr/share/man/man1"
"$bin" completions bash > "$stage/usr/share/bash-completion/completions/lenseye"
"$bin" completions zsh > "$stage/usr/share/zsh/site-functions/_lenseye"
gzip -n -9 -c packaging/lenseye.1 > "$stage/usr/share/man/man1/lenseye.1.gz"
sed -e "s/@VERSION@/$version/" -e "s/@ARCH@/$arch/" packaging/debian/control.in > "$stage/DEBIAN/control"
dpkg-deb --build --root-owner-group "$stage" "$target/debian/lenseye_${version}_${arch}.deb"
