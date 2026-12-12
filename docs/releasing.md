# Releasing QWave

Use a clean checkout on an Apple Silicon Mac with the Command Line Tools, Python 3 and stable Rust. Install the pinned disk image builder in a virtual environment before packaging:

```sh
python3 -m venv target/packaging
source target/packaging/bin/activate
python3 -m pip install -r scripts/dmg/requirements.txt
```

## One-time Apple setup

Use **Developer ID Application** for distribution outside the Mac App Store. If you have an existing identity on another Mac, import its certificate and private key from a password-protected .p12 into your login keychain. Otherwise use Keychain Access → Certificate Assistant → Request a Certificate From a Certificate Authority → Saved to disk. Upload the request in [Apple Developer Certificates](https://developer.apple.com/account/resources/certificates/add), choose Developer ID Application, and install the downloaded certificate on the Mac that created the request.

Check `security find-identity -v -p codesigning`. With multiple valid Developer ID Application identities, set `QWAVE_SIGNING_SHA1` to the desired fingerprint from that list.

In Terminal, store a notarization profile once. Enter your Apple Account email, [Team ID](https://developer.apple.com/account#MembershipDetailsCard), and an [app-specific password](https://account.apple.com/) when prompted. Keep credentials in Keychain.

```sh
xcrun notarytool store-credentials qwave
```

## CI and manual builds

Pushes to main and pull requests run checks only. To test packaging, choose **Actions → macOS → Run workflow**, select a ref and check **Build a test DMG**. The resulting ad-hoc DMG is a workflow artifact, not a release. Tags do not trigger builds. The workflow has read-only repository permissions and no signing credentials.

## Publish a release

Keep the packaging environment active.

1. Update `Cargo.toml`, `Cargo.lock`, the README download links and the changelog. Run the [contributor checks](../CONTRIBUTING.md).
2. Run `scripts/package-release.sh --notarize`. The script signs both binaries and the bundle with the hardened runtime and secure timestamps, signs the DMG, submits it to Apple, staples the accepted ticket, and verifies Gatekeeper acceptance. Only use artifacts from `target/dist/notarized/`. If rejected, run `xcrun notarytool log SUBMISSION_ID --keychain-profile qwave` to diagnose.
3. Run `shasum -a 256 -c *.sha256` in the output directory. Mount the disk image, check that Finder shows two large icons with an arrow pointing to Applications, copy the app to a fresh folder, and verify it with `codesign --verify --deep --strict QWave.app`. Run `spctl --assess --type execute --verbose=2 QWave.app`. Launch the copy, open a WAV, save a project and export a selection. Check the bundled CLI with `QWave.app/Contents/MacOS/qwave --version`.
4. Push the reviewed commit and annotated `vX.Y.Z` tag.
5. Create a draft GitHub release for the tag. Attach the matching DMG and checksum, include installation instructions and disclose the signing status. Check the filenames against the README before publishing.

For local testing, `scripts/package-release.sh` without flags and the CI workflow build ad-hoc signed images in `target/dist/`. These do not carry an Apple notarization ticket.
