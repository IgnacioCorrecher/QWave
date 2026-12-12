#!/bin/sh
# Build a local macOS app with the matching agent-friendly CLI inside it.
set -eu

if [ "$(uname -s)" != Darwin ]; then
    echo "QWave: the app bundle requires macOS" >&2
    exit 1
fi

cd "$(dirname "$0")/.."
profile=release
flag=--release
case "${1-}" in
    "") ;;
    --debug) profile=debug; flag= ;;
    *) echo "Usage: $0 [--debug]" >&2; exit 2 ;;
esac
[ "$#" -le 1 ] || exit 2

# Keep bundle output under target even when Cargo is configured to build elsewhere.
cargo build --locked --bins ${flag:+$flag} --target-dir target
version=$("target/$profile/qwave" --version | cut -d" " -f2)
bundle="target/QWave-$version.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
install -m 755 "target/$profile/qwave-app" "$bundle/Contents/MacOS/qwave-app"
install -m 755 "target/$profile/qwave" "$bundle/Contents/MacOS/qwave"
install -m 644 "assets/QWave.icns" "$bundle/Contents/Resources/QWave.icns"
install -m 644 "assets/agents/LICENSE" "$bundle/Contents/Resources/LobeIcons-LICENSE.txt"
cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key>
    <string>qwave-app</string>
    <key>CFBundleIdentifier</key>
    <string>org.qwave.editor</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleName</key>
    <string>QWave</string>
    <key>CFBundleDisplayName</key>
    <string>QWave</string>
    <key>CFBundleIconFile</key>
    <string>QWave.icns</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST
printf '%s\n' "$PWD/$bundle"
