#!/bin/sh
# Build the same drag-to-Applications disk image locally and in CI.
set -eu
cd "$(dirname "$0")/.."
arch=$(uname -m)
if [ "$(uname -s)" != Darwin ] || [ "$arch" != arm64 ]; then
    echo "Packaging requires an Apple Silicon Mac." >&2
    exit 1
fi

identity=-
profile=${QWAVE_NOTARY_PROFILE:-qwave}
case "$#:${1-}" in
    0:) ;;
    1:--notarize)
        # Match only valid Developer ID Application identities with private keys.
        identities=$(security find-identity -v -p codesigning |
            awk '/"Developer ID Application: / {print $2}')
        identity=${QWAVE_SIGNING_SHA1:-$identities}
        if [ "${#identity}" -ne 40 ] || ! printf '%s\n' "$identities" | grep -Fxq "$identity"; then
            echo "Select a valid Developer ID Application identity. See docs/releasing.md." >&2
            exit 1
        fi
        xcrun notarytool history --keychain-profile "$profile" >/dev/null
        ;;
    *) echo "Usage: $0 [--notarize]" >&2; exit 2 ;;
esac

sign_code() {
    if [ "$identity" = - ]; then
        codesign --force --sign - "$1"
    else
        codesign --force --sign "$identity" --options runtime --timestamp "$1"
    fi
}

if ! command -v dmgbuild >/dev/null; then
    echo "Install dmgbuild in an active venv: python3 -m pip install -r scripts/dmg/requirements.txt" >&2
    exit 1
fi

export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
scripts/build-app.sh
version=$(target/release/qwave --version | cut -d' ' -f2)
stage=$(mktemp -d "$PWD/target/package.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/QWave.app"
contents="$app/Contents"
# Only distribute the files built for this release.
mkdir -p "$contents/MacOS" "$contents/Resources"
cp "target/QWave-$version.app/Contents/Info.plist" "$contents/"
cp assets/QWave.icns LICENSE "$contents/Resources/"
cp assets/agents/LICENSE "$contents/Resources/LobeIcons-LICENSE.txt"
python3 scripts/notices.py > "$contents/Resources/Third-party notices.txt"
for bin in qwave qwave-app; do
    dest="$contents/MacOS/$bin"
    install -m 755 "target/release/$bin" "$dest"
    test "$(lipo -archs "$dest")" = "$arch"
    strip -x "$dest"
    sign_code "$dest"
done
plutil -lint "$contents/Info.plist"
sign_code "$app"
codesign --verify --deep --strict --verbose=2 "$app"
"$contents/MacOS/qwave" --version
"$contents/MacOS/qwave-app" --version
name="QWave-$version-macOS-$arch.dmg"
dmgbuild -s scripts/dmg/settings.py -D "app=$app" QWave "$stage/$name"
if [ "$identity" != - ]; then
    image="$stage/$name"
    codesign --force --timestamp --sign "$identity" "$image"
    xcrun notarytool submit "$image" --keychain-profile "$profile" \
        --output-format plist > "$stage/submission.plist"
    submission=$(plutil -extract id raw "$stage/submission.plist")
    echo "Apple notarization submission: $submission"
    xcrun notarytool wait "$submission" --keychain-profile "$profile" \
        --output-format plist > "$stage/result.plist"
    plutil -p "$stage/result.plist"
    if [ "$(plutil -extract status raw "$stage/result.plist")" != Accepted ]; then
        echo "Apple did not accept the image. See docs/releasing.md for the log command." >&2
        exit 1
    fi
    xcrun stapler staple "$image"
    xcrun stapler validate "$image"
    codesign --verify --strict "$image"
    spctl --assess --type open --context context:primary-signature --verbose=2 "$image"
fi
hdiutil verify -quiet "$stage/$name"
# Keep local test builds from replacing notarized release artifacts.
out=target/dist
if [ "$identity" != - ]; then out="$out/notarized"; fi
mkdir -p "$out"
mv "$stage/$name" "$out/"
cd "$out"
shasum -a 256 "$name" > "$name.sha256"
shasum -a 256 -c "$name.sha256"
