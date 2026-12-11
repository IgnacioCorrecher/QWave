#!/bin/sh
# Build the same drag-to-Applications disk image locally and in CI.
set -eu
cd "$(dirname "$0")/.."
arch=$(uname -m)
if [ "$(uname -s)" != Darwin ] || [ "$arch" != arm64 ]; then
    echo "Packaging requires an Apple Silicon Mac." >&2
    exit 1
fi

if ! command -v dmgbuild >/dev/null; then
    echo "Install dmgbuild in an active venv: python3 -m pip install -r scripts/dmg/requirements.txt" >&2
    exit 1
fi

export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
scripts/build-app.sh
version=$(target/release/qwave --version | cut -d' ' -f2)
stage=$(mktemp -d "$PWD/target/package.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir -p target/dist
app="$stage/QWave.app"
contents="$app/Contents"
# Only distribute the files built for this release.
mkdir -p "$contents/MacOS" "$contents/Resources"
cp "target/qwave-$version.app/Contents/Info.plist" "$contents/"
cp assets/QWave.icns LICENSE "$contents/Resources/"
python3 scripts/notices.py > "$contents/Resources/Third-party notices.txt"
for bin in qwave qwave-app; do
    dest="$contents/MacOS/$bin"
    install -m 755 "target/release/$bin" "$dest"
    test "$(lipo -archs "$dest")" = "$arch"
    strip -x "$dest"
    codesign --force --sign - "$dest"
done
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict --verbose=2 "$app"
"$contents/MacOS/qwave" --version
"$contents/MacOS/qwave-app" --version
name="QWave-$version-macOS-$arch.dmg"
dmgbuild -s scripts/dmg/settings.py -D "app=$app" QWave "$stage/$name"
hdiutil verify -quiet "$stage/$name"
mv "$stage/$name" target/dist/
cd target/dist
shasum -a 256 "$name" > "$name.sha256"
shasum -a 256 -c "$name.sha256"
