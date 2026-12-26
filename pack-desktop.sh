#!/bin/bash
# Build the native Mac app and sign both helpers with the same identity.
set -euo pipefail
cd "$(dirname "$0")"
if [[ "${1:-}" == "--development" ]]; then
  identity="-"
  output="dist/local"
else
  identity="${KOALA_SIGNING_IDENTITY:?Set the Apple development signing identity}"
  if [[ "$identity" == "-" ]]; then echo "Select a stable signing identity." >&2; exit 1; fi
  output="dist"
fi
target="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --manifest-path Cargo.toml --release --locked --bin koala
mkdir -p "$output"
stage=$(mktemp -d "$PWD/dist/.gpui.XXXXXXXX")
app="$stage/Koala.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$stage/GPUI.iconset"
/usr/bin/swift platform/render-icon.swift platform/koala.png "$stage/GPUI.png"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$stage/GPUI.png" --out "$stage/GPUI.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size*2))
  sips -z "$double" "$double" "$stage/GPUI.png" --out "$stage/GPUI.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$stage/GPUI.iconset" -o "$app/Contents/Resources/GPUI.icns"
cp node_modules/@highlightjs/cdn-assets/LICENSE "$app/Contents/Resources/Highlight-LICENSE.txt"
cp LICENSE NOTICE "$app/Contents/Resources/"
python3 scripts/notices.py "$app/Contents/Resources/ThirdPartyNotices.txt"
cp "$target/release/koala" "$app/Contents/MacOS/"
plist="$app/Contents/Info.plist"
cp Info.plist "$plist"
plutil -replace CFBundleIconFile -string GPUI "$plist"
plutil -replace CFBundleExecutable -string koala "$plist"
plutil -replace CFBundleIdentifier -string io.github.koala.desktop "$plist"
plutil -replace CFBundleName -string "Koala" "$plist"
plutil -replace CFBundleDisplayName -string "Koala" "$plist"
plutil -insert NSMicrophoneUsageDescription -string "Dictate text in Koala." "$plist"
plutil -insert NSSpeechRecognitionUsageDescription -string "Transcribe dictation on this Mac." "$plist"
helper="$app/Contents/MacOS/KoalaDocumentReader"
sdk=$(xcrun --sdk macosx --show-sdk-version)
reader_flags=(-O -target "$(uname -m)-apple-macos14.0")
if (( ${sdk%%.*} >= 26 )); then
  reader_flags+=(-D KOALA_VISION_TABLES)
fi
/usr/bin/swiftc "${reader_flags[@]}" platform/DocumentReader.swift -o "$helper"
codesign --force --options runtime --timestamp=none --sign "$identity" "$helper"
helper="$app/Contents/MacOS/KoalaComputerUse"
/usr/bin/swiftc -O -D KOALA_PACKAGED -target "$(uname -m)-apple-macos14.0" platform/ComputerUse.swift -o "$helper"
codesign --force --options runtime --timestamp=none --sign "$identity" "$helper"
codesign --force --options runtime --timestamp=none --entitlements platform/permissions.plist --sign "$identity" "$app"
codesign --verify --strict --deep "$app"
team=$(codesign -dv --verbose=4 "$app" 2>&1 | sed -n 's/^TeamIdentifier=//p')
if [[ "$identity" == "-" ]]; then
  [[ "$team" == "not set" ]]
else
  [[ -n "$team" && "$team" != "not set" ]]
fi
old="$output/Koala.app"
if [[ -e "$old" ]]; then
  codesign --verify --strict "$old"
  details=$(codesign -dv --verbose=4 "$old" 2>&1)
  grep -Fxq "TeamIdentifier=$team" <<< "$details"
  grep -Fxq 'Identifier=io.github.koala.desktop' <<< "$details"
  mv "$old" "$stage/previous.app"
fi
mv "$app" "$old"
echo "$PWD/$old"
