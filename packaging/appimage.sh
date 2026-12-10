#!/usr/bin/env bash
# Make the AppImage from target/release/europium, in target/appimage.
set -euo pipefail
cd "$(dirname "$0")/.."

TOOL=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
TOOL_SHA=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
RUNTIME=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
RUNTIME_SHA=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/appimage
dir=$out/AppDir
doc=$dir/usr/share/doc/europium
icons=$dir/usr/share/icons/hicolor/256x256/apps
rm -rf "$dir"
mkdir -p "$dir/usr/bin" "$dir/usr/share/applications" "$icons" "$doc"

install -m755 target/release/europium "$dir/usr/bin/europium"
install -m644 packaging/europium.desktop "$dir/usr/share/applications/europium.desktop"
install -m644 assets/icon.png "$icons/europium.png"
install -m644 LICENSE THIRD-PARTY.md "$doc/"
install -Dm644 assets/emoji/LICENSE "$doc/assets/emoji/LICENSE"
install -Dm644 assets/dict/LICENSE-en_US "$doc/assets/dict/LICENSE-en_US"
python3 packaging/licenses.py > "$doc/RUST-LICENSES.txt"
ln -s usr/bin/europium "$dir/AppRun"
ln -s usr/share/applications/europium.desktop "$dir/europium.desktop"
ln -s usr/share/icons/hicolor/256x256/apps/europium.png "$dir/europium.png"

# Only ever the same files.
fetch() {
    curl -fsSL --retry 3 -o "$out/$3" "$1"
    echo "$2  $out/$3" | sha256sum -c --quiet
}
fetch "$TOOL" "$TOOL_SHA" appimagetool
fetch "$RUNTIME" "$RUNTIME_SHA" runtime
chmod +x "$out/appimagetool"

file=$out/Europium-$version-x86_64.AppImage
ARCH=x86_64 "$out/appimagetool" --appimage-extract-and-run --no-appstream --runtime-file "$out/runtime" "$dir" "$file"
(cd "$out" && sha256sum "$(basename "$file")" > "$(basename "$file").sha256")
echo "$file"
