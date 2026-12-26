#!/bin/bash
# Builds Alchemist as VST3 and CLAP plug-ins and an app of its own, for the system this runs on
# (Linux, macOS, Windows with Git Bash), into dist/Alchemist-<system>/ and a zip beside it.
#   tool/packaging/alchemist.sh          (CARGO_BUILD_TARGET=aarch64-apple-darwin for Apple silicon)
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION="$(grep -m1 '^version' crates/alchemist-plugin/Cargo.toml | cut -d'"' -f2)"
case "$(uname -s)" in
  Darwin) SYS=macos-apple-silicon TRIPLE=aarch64-apple-darwin ;;
  MINGW* | MSYS* | CYGWIN*) SYS=windows-x86_64 TRIPLE=x86_64-pc-windows-msvc ;;
  *) SYS=linux-x86_64 TRIPLE=x86_64-unknown-linux-gnu ;;
esac
cargo build --release -p alchemist-plugin
BIN="${CARGO_TARGET_DIR:-target}/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}release"
OUT="dist/Alchemist-$SYS"
rm -rf "$OUT" "$OUT.zip"
mkdir -p "$OUT"
cp LICENSE "$OUT/"
# (the licences of what's inside: the Rust libraries, the fonts and the icons)
mkdir -p "$OUT/licences"
"$(command -v python3 || command -v python)" tool/packaging/alchemist/licences.py "$TRIPLE" "$OUT/licences/rust-libraries.txt"
cp crates/lg-app/assets/fonts/sfera/OFL.txt "$OUT/licences/sfera-font.txt"
cp crates/lg-alchemy-ui/data/DejaVuSans-LICENSE.txt "$OUT/licences/dejavu-sans-font.txt"
cp crates/lg-app/data/icons/LICENSE-phosphor.txt "$OUT/licences/phosphor-icons.txt"
cp crates/lg-app/data/icons/LICENSE-tabler.txt "$OUT/licences/tabler-icons.txt"
cp tool/packaging/alchemist/README.txt "$OUT/README.txt"

# mac_bundle <folder> <executable> <package type>: Info.plist, PkgInfo and an ad hoc signature
mac_bundle() {
  local id="io.github.bramble-apps.Alchemist.${1##*.}"
  printf '%s????' "$3" > "$1/Contents/PkgInfo"
  cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Alchemist</string>
  <key>CFBundleDisplayName</key><string>Alchemist</string>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleExecutable</key><string>$2</string>
  <key>CFBundlePackageType</key><string>$3</string>
  <key>CFBundleSignature</key><string>????</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>${MACOSX_DEPLOYMENT_TARGET:-11.0}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
  codesign --force -s - "$1"
}

case "$SYS" in
  linux-*)
    mkdir -p "$OUT/Alchemist.vst3/Contents/x86_64-linux"
    install -m755 "$BIN/libalchemist.so" "$OUT/Alchemist.vst3/Contents/x86_64-linux/Alchemist.so"
    install -m755 "$BIN/libalchemist.so" "$OUT/Alchemist.clap"
    install -m755 "$BIN/alchemist" "$OUT/Alchemist"
    strip --strip-unneeded "$OUT/Alchemist.vst3/Contents/x86_64-linux/Alchemist.so" "$OUT/Alchemist.clap" "$OUT/Alchemist"
    (cd dist && zip -qry "Alchemist-$SYS.zip" "Alchemist-$SYS")
    ;;
  windows-*)
    mkdir -p "$OUT/Alchemist.vst3/Contents/x86_64-win"
    cp "$BIN/alchemist.dll" "$OUT/Alchemist.vst3/Contents/x86_64-win/Alchemist.vst3"
    cp "$BIN/alchemist.dll" "$OUT/Alchemist.clap"
    cp "$BIN/alchemist.exe" "$OUT/Alchemist.exe"
    (cd dist && 7z a -tzip -bso0 "Alchemist-$SYS.zip" "Alchemist-$SYS")
    ;;
  macos-*)
    for kind in vst3 clap; do
      mkdir -p "$OUT/Alchemist.$kind/Contents/MacOS"
      install -m755 "$BIN/libalchemist.dylib" "$OUT/Alchemist.$kind/Contents/MacOS/Alchemist"
      strip -x "$OUT/Alchemist.$kind/Contents/MacOS/Alchemist"
      mac_bundle "$OUT/Alchemist.$kind" Alchemist BNDL
    done
    mkdir -p "$OUT/Alchemist.app/Contents/MacOS"
    install -m755 "$BIN/alchemist" "$OUT/Alchemist.app/Contents/MacOS/Alchemist"
    strip "$OUT/Alchemist.app/Contents/MacOS/Alchemist"
    mac_bundle "$OUT/Alchemist.app" Alchemist APPL
    (cd dist && ditto -c -k --keepParent "Alchemist-$SYS" "Alchemist-$SYS.zip")
    ;;
esac
ls -l "$OUT" "$OUT.zip"
