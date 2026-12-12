# Contributing to QWave

QWave is a macOS audio editor. Keep common edits fast, preserve precise frame boundaries, and make processing available through both the app and CLI.

## Local development

Install the Apple Command Line Tools (`xcode-select --install`) and a stable Rust toolchain with rustfmt and Clippy. Clone the repository and run `cargo run --locked --bin qwave-app`. For the CLI, run `cargo run --locked --bin qwave -- --help`.

- `src/lib.rs` and `src/project.rs` implement sample processing, playback, mixing and persistence.
- `src/formats.rs` handles audio formats and optional converters.
- `src/bin/qwave-app.rs` and `src/bin/qwave_app/` contain UI state and rendering.
- `src/main.rs` and `src/project_cli.rs` expose the command-line interface.

Enable the repository's local format checks once per clone:

```sh
git config --local core.hooksPath .githooks
```

The hooks run `cargo fmt --check` on the staged snapshot before commit and each outgoing tip before push. Run `cargo fmt` and stage the reviewed changes to fix a failure. The hooks never rewrite files.

## Before opening a pull request

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo check --locked --no-default-features --bin qwave
```

Use generated fixtures for audio tests. For changes to the timeline or playback, try a long stereo recording, check selection and zoom while playing, and describe the result. `QWAVE_TIMING=1 cargo run --release --locked --bin qwave-app -- example.wav` logs time to first waveform draw.

Describe the problem, the change and how you tested it. Include a screenshot for visible changes. Keep personal recordings, projects and machine-specific settings out of commits.

For bugs, include the app version, macOS version, Mac chip, reproduction steps and expected result. Report security issues through [GitHub private vulnerability reporting](https://github.com/IgnacioCorrecher/qwave/security/advisories/new) rather than a public issue.

See [Releasing QWave](docs/releasing.md) for packaging.
