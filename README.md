<p align="center">
  <img src="assets/QWave.png" width="104" height="104" alt="QWave app icon">
</p>

<h1 align="center">QWave</h1>

<p align="center">
  A minimalist multitrack audio editor for macOS, built with Rust and GPUI.
</p>

<p align="center">
  <strong><a href="https://github.com/IgnacioCorrecher/qwave/releases/download/v0.3.2/QWave-0.3.2-macOS-arm64.dmg">Download for Apple Silicon</a></strong> ·
  <a href="https://github.com/IgnacioCorrecher/qwave/releases">Releases</a> ·
  <a href="docs/guide.md">User guide</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

![QWave editing a four-lane session with keys, drums, bass and room audio](docs/images/editor.png)

QWave lets you edit one side of a stereo recording, clean up several tracks together, or cut a short excerpt from a long session. Work visually in the app or automate the same edits with the bundled JSON command-line tool.

## Install

1. Download the [macOS disk image](https://github.com/IgnacioCorrecher/qwave/releases/download/v0.3.2/QWave-0.3.2-macOS-arm64.dmg) on an Apple Silicon Mac (M-series).
2. Quit any running copy of QWave. Open the disk image, drag **QWave** onto **Applications**, then eject the image.
3. Open QWave from Applications. Confirm the first launch if macOS asks.

The official disk image is signed with Developer ID and notarized by Apple. The [release page](https://github.com/IgnacioCorrecher/qwave/releases/tag/v0.3.2) includes a SHA-256 checksum. The editor and CLI are bundled together; no Rust installation is needed.

A short tour introduces the editor on first launch. Skip it at any time or replay it from **Help → QWave Quick Tour**.

## Make your first edit

<img align="right" src="docs/images/welcome.png" alt="QWave's welcome window with Open file and New project buttons" width="28%">

1. Drop a recording into the window. Stereo files open as one track with stacked left and right waveforms.
2. Drag across the waveform. Press **Space** to listen, **⌘L** to loop, or **⌘2** to zoom in.
3. Trim the selection, fade an edge, or normalize the selected lanes together. Use **M** and **S** to mute and solo.
4. Save a self-contained `.qwave` project with **⌘S**. Export the entire mix with **⇧⌘E** or just the excerpt with **⌥⌘E**.

<br clear="right">

WAV support is built in. Other formats depend on macOS Core Audio or an optional FFmpeg installation. See the [editing and format guide](docs/guide.md) for channel routing, shortcuts and export details.

## Edit with an agent

In builds from `main`, choose **QWave → Install Agent Skill**. Select the icons for Codex, OpenCode or Claude Code, review the destinations and click **Install skill**. Copy the example prompt into a new chat, or try:

> Use QWave to remove the first 2.5 seconds of interview.wav, fade in the next 250 ms, and save a new WAV. Check the duration.

The [skill](skills/qwave/SKILL.md) teaches the agent to find the bundled CLI, translate timestamps into frames, work on copies and verify output. It works on saved files. See [setup and removal](docs/guide.md#agent-skill).

## Automate edits

The included `qwave` command takes frame ranges and returns structured JSON. For example, fade in the first second of a 48 kHz project and export a new file:

```sh
qwave=/Applications/QWave.app/Contents/MacOS/qwave
"$qwave" project create session.qwave --sample-rate 48000
"$qwave" project import session.qwave recording.wav
"$qwave" project edit session.qwave fade-in --all --end-frame 48000
"$qwave" project export session.qwave mix.wav
```

See the [CLI walkthrough](docs/guide.md#cli-project-walkthrough) for individual lane edits, waveform data and scripting.

## Build from source

Requires macOS, Rust and Apple's Command Line Tools. GPUI compiles Metal shaders at runtime.

```sh
scripts/build-app.sh            # release app and matching CLI
open target/QWave-0.3.2.app
target/QWave-0.3.2.app/Contents/MacOS/qwave --help
```

The versioned bundle can coexist with older installations. Move it to Applications if desired. To open another instance without closing the current one, use `open -n target/QWave-0.3.2.app`. To run from source, use `cargo run --locked --bin qwave-app`. For a CLI-only build use `cargo build --locked --no-default-features --bin qwave`.

## Community

[Report a bug](https://github.com/IgnacioCorrecher/qwave/issues/new) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

QWave is [MIT licensed](LICENSE). Third-party licenses are included in the app’s Resources folder.
