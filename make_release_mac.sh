#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
version=$(sed -nE 's/^version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' Cargo.toml | head -n 1)
[[ -n "$version" ]]
engine=$(sed -n 's/^const VERSION: &str = "\([^"]*\)";.*/\1/p' src/engine/mod.rs)

# https://download.ladybird.org/releases.json
case "$engine" in
    2026.53.0) sha256=cf4109ec1f93da976143209d164e365f4bf5ae0e3d16a27d79339ed33f553d30 ;;
    *) echo "Missing Ladybird macOS checksum for $engine." >&2; exit 1 ;;
esac

export MACOSX_DEPLOYMENT_TARGET=14.4
target=aarch64-apple-darwin
cargo build --release --target "$target"

work=$(mktemp -d)
mount="$work/dmg"
mounted=false
cleanup() {
    if [[ "$mounted" == true ]]; then
        hdiutil detach "$mount" || return 1
    fi

    rm -rf "$work"
}
trap cleanup EXIT

app="$work/Janua.app"
contents="$app/Contents"
mkdir -p "$contents"/{MacOS,Resources,Helpers}
exe="$contents/MacOS/janua"
install -m 755 "${CARGO_TARGET_DIR:-target}/$target/release/janua" "$exe"
lipo "$exe" -verify_arch arm64
if otool -L "$exe" | tail -n +2 | awk '{print $1}' | grep -Ev '^(/System/Library/|/usr/lib/)'; then
    echo "Janua links non-system libraries." >&2
    exit 1
fi

# Preserve the signed helpers, frameworks and resource paths.
image="ladybird-$engine-macOS-arm64.dmg"
curl -fL --retry 3 "https://download.ladybird.org/macos/$engine/$image" -o "$work/$image"
(cd "$work" && echo "$sha256  $image" | shasum -a 256 -c -)
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$work/$image"
mounted=true
runtime="$contents/Helpers/Ladybird.app"
ditto "$mount/Ladybird.app" "$runtime"
hdiutil detach "$mount"
mounted=false
hub="$runtime/Contents/MacOS/ladybird-hub"
lipo "$hub" -verify_arch arm64
[[ "$("$hub" --version)" == "Version $engine" ]]
[[ -f "$runtime/Contents/Resources/ladybird/WebCompat.json" ]]

icons="$work/Janua.iconset"
mkdir "$icons"
for side in 16 32 128 256 512; do
    sips -z "$side" "$side" resources/icon.png --out "$icons/icon_${side}x${side}.png" >/dev/null
    double=$((side * 2))
    sips -z "$double" "$double" resources/icon.png --out "$icons/icon_${side}x${side}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$contents/Resources/Janua.icns"
cp README.md LICENSE "$contents/Resources/"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Janua</string>
    <key>CFBundleIdentifier</key><string>org.janua.browser</string>
    <key>CFBundleExecutable</key><string>janua</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIconFile</key><string>Janua.icns</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSCameraUsageDescription</key><string>Share camera video with websites you allow.</string>
    <key>NSMicrophoneUsageDescription</key><string>Share microphone audio with websites you allow.</string>
</dict>
</plist>
PLIST
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

zip="janua_${version//./_}_mac_arm64.zip"
ditto -c -k --keepParent "$app" "$work/$zip"
mv "$work/$zip" "$zip"
if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
    echo "zip=$zip" >> "$GITHUB_OUTPUT"
fi
