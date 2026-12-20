#!/bin/sh
set -eu
umask 022
cd "$(dirname "$0")/../.."
cargo build --locked --workspace --release
target=${CARGO_TARGET_DIR:-target}
bin=$target/release/textlens
version=$("$bin" --version | awk '{print $2}')
arch=$(dpkg --print-architecture)
stage=$(mktemp -d "$target/textlens-package.XXXXXX")
trap 'rm -rf "$stage"' EXIT
chmod 755 "$stage"
mkdir -p "$target/debian" "$stage/DEBIAN"
install -Dm755 "$bin" "$stage/usr/bin/textlens"
strip --strip-unneeded "$stage/usr/bin/textlens"
install -Dm644 packaging/desktop/io.github.textlens.TextLens.desktop \
    "$stage/usr/share/applications/io.github.textlens.TextLens.desktop"
install -Dm644 packaging/desktop/textlens.svg \
    "$stage/usr/share/icons/hicolor/scalable/apps/io.github.textlens.TextLens.svg"
install -Dm644 packaging/desktop/textlens.service "$stage/usr/lib/systemd/user/textlens.service"
mkdir -p "$stage/usr/share/bash-completion/completions" "$stage/usr/share/zsh/site-functions" "$stage/usr/share/man/man1"
"$bin" completions bash > "$stage/usr/share/bash-completion/completions/textlens"
"$bin" completions zsh > "$stage/usr/share/zsh/site-functions/_textlens"
gzip -n -9 -c packaging/textlens.1 > "$stage/usr/share/man/man1/textlens.1.gz"
sed -e "s/@VERSION@/$version/" -e "s/@ARCH@/$arch/" packaging/debian/control.in > "$stage/DEBIAN/control"
dpkg-deb --build --root-owner-group "$stage" "$target/debian/textlens_${version}_${arch}.deb"
