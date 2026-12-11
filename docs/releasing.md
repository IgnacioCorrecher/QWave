# Releasing QWave

Use a clean checkout on an Apple Silicon Mac with the Command Line Tools, Python 3 and stable Rust. Install the pinned disk image builder in a virtual environment before packaging:

```sh
python3 -m venv target/packaging
source target/packaging/bin/activate
python3 -m pip install -r scripts/dmg/requirements.txt
```

Keep the environment active for the following steps.

1. Update `Cargo.toml`, `Cargo.lock`, the README download links and the changelog. Run the [contributor checks](../CONTRIBUTING.md).
2. Run `scripts/package-release.sh`. It builds both release binaries, bundles the icon and licenses, applies an ad-hoc signature, checks the executables and creates a verified DMG and SHA-256 file in `target/dist/`.
3. Run `shasum -a 256 -c *.sha256` in the output directory. Mount the disk image, check that Finder shows two large icons with an arrow pointing to Applications, copy the app to a fresh folder, and verify it with `codesign --verify --deep --strict QWave.app`. Launch the copy, open a WAV, save a project and export a selection. Check the bundled CLI with `QWave.app/Contents/MacOS/qwave --version`.
4. Push the reviewed commit and annotated `vX.Y.Z` tag. The macOS workflow checks pushes and pull requests. Tags and manual runs also build a downloadable artifact; publication is explicit.
5. Create a draft GitHub release for the tag. Attach the matching DMG and checksum, include installation instructions and disclose the signing status. Check the filenames against the README before publishing.

The disk image contains `QWave.app` and a shortcut to Applications. Ad-hoc signing checks bundle integrity but does not authenticate the publisher to Apple. A notarized release needs a Developer ID Application certificate and Apple notarization credentials.
