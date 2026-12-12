# QWave user guide

## Quick tour

When you first open QWave without a file, a three-step tour introduces importing, selecting audio, and exporting. Use **←** and **→** to navigate, or choose **Skip tour** (Esc) to start editing. QWave remembers when you skip or finish. Replay it from **Help → QWave Quick Tour**.

## Projects

Stereo files open as **one track** with the left waveform above the right. Edits and track controls affect both channels together. Click **Split Stereo Track** beside the mute and solo controls to edit the channels independently. Splitting preserves the stereo routing and can be undone with ⌘Z. The CLI addresses individual channel lanes. Multiple imports share one timeline. Select a single lane for a left-only edit, several for a grouped edit, or all to keep everything aligned. Collapsing a lane only changes its presentation; neither collapse nor selection mutes or solos it. By default, the final mix includes all lanes. Mute and solo affect playback and export and are saved with the project. Source channel 1 routes to output 1, channel 2 to output 2, and so on. Mono sources are centered (equal power across the bus). The bus retains the largest imported channel count, even if a lane is removed. Lanes start at frame zero; shorter lanes contribute silence after their end. Samples are summed without normalization: float outputs can exceed full scale, while playback or conversion to integer audio may clip.

Opening a recording starts a project at its native rate. Imports into an existing project use its sample rate; mismatched rates are converted with linear interpolation. This is not a mastering-grade, band-limited resampler.

Save the project as a `.qwave` file to retain audio and lane state without depending on the imported files. Export writes a separate audio file for delivery. There is no configured lane-count limit; memory, available storage, and the expense of mixing large projects are practical limits.

### In the app

Drag a recording or a .qwave project into the window to open it. Drop more audio into an existing project to add lanes. You can also use the macOS **File** menu.

1. **New Project** (⌘N) starts an empty 48 kHz session. **Import Audio…** (⌘I) adds one or more files. **File → Add Empty Lane** creates a mono lane for pasting; on the CLI use `qwave project add session.qwave --name Voice`. Alternatively, **Open Project or Audio…** (⌘O) opens an existing project or starts one from a recording at its own rate.
2. Click a lane name to target it; Shift-click or ⌘-click to toggle more. **All Lanes** (⌘⇧A) targets every lane. Minimize moves a lane to the independently scrollable tray above the transport. Restore returns it to its original position among expanded lanes. Both areas share the same timeline; × removes it. Undo (⌘Z) restores a removed lane.
3. Drag on the waveform to select time or click to set the cursor. Clicking an untargeted waveform targets that lane alone. Drag either selection edge to refine it, or Shift-click to move the nearer edge. Double-click to select all time. Click the ruler to place the cursor without changing lane targets. **Select All Time** (⌘A) is independent of lane selection. Pinch or use the zoom buttons; scroll sideways to pan. **⌘2** zooms to a selection; click the overview strip to recenter the view. **⌘0** fits the timeline. Cut, copy, paste, delete, silence or keep the selection on the targeted lanes.
4. **Save Project** (⌘S), then reopen the project with ⌘O. **Space** auditions the selection or plays from the cursor. **Export Mix…** (⌘⇧E) writes the complete project, regardless of selected time or lanes; type the desired extension in the save dialog. **Export Selection…** (⌥⌘E) renders the same mix over just the highlighted time range.

### Audition and process audio

- **M** mutes a lane. **S** solos it. Multiple solos play together; mute wins. Restore a minimized lane to adjust its mix controls.
- **⌘L** toggles looping of the playback range. Start playback with Space after choosing a range. **Esc** stops and clears the time selection. **Return** moves to the beginning.
- The **Audio** menu applies linear fades, ±3 dB gain or peak normalization to the selected time and lanes. Normalize uses a single gain for the group so the loudest sample reaches −1 dBFS without changing the balance between channels. The mix can still exceed full scale when lanes are summed.
- The peak meter shows the whole mix at rest and recent mix samples during playback. Red indicates a sample above full scale.

### CLI project walkthrough

```sh
qwave project create session.qwave --sample-rate 48000
qwave project import session.qwave interview.wav music.wav
qwave project inspect session.qwave       # ordered lanes, stable IDs, state, lengths
qwave project select session.qwave --track 1,2
qwave project waveform session.qwave --track 1 --buckets 256
qwave project copy session.qwave excerpt.qwave --end-frame 48000
qwave project edit session.qwave silence --track 2 --start-frame 12000 --end-frame 24000
qwave project collapse session.qwave --track 1
qwave project expand session.qwave --all
qwave project paste session.qwave excerpt.qwave --start-frame 96000
qwave project edit session.qwave fade-in --all --end-frame 4800
qwave project edit session.qwave normalize --all --end-frame 48000
qwave project monitor session.qwave solo --track 1
qwave project export session.qwave preview.wav --start-frame 4800 --end-frame 48000
qwave project monitor session.qwave unsolo --all
qwave project play session.qwave       # add --loop to repeat until interrupted
qwave project export session.qwave mix.wav
qwave project remove session.qwave --track 2
```

The project editor also accepts `fade-out`, `gain-up` and `gain-down`. Use `project monitor` with `mute`, `unmute`, `solo` or `unsolo`.

Use IDs returned by `import` or `inspect`. Without targeting flags, edit/copy/paste/remove/collapse/expand use the saved selection. Use repeated `--track` flags, comma-separated IDs, or `--all` to override it. Frame ranges are zero-based, inclusive at the start and exclusive at the end. Newly imported lanes are selected together. Use `project select FILE` with no flags to clear the selection. Project mutations save on success. Keep copies if you need version history across CLI invocations; run one writer per project at a time. Project creation, clip creation, and final exports refuse existing destinations.

## Formats and single-file commands

```sh
qwave formats
qwave inspect input.wav
qwave waveform input.wav --channels --start-frame 48000 --end-frame 96000 --buckets 256
qwave play input.wav --start-frame 48000 --end-frame 96000
qwave copy input.wav clip.wav --start-frame 48000 --end-frame 96000
qwave cut input.wav cut.wav --start-frame 48000 --end-frame 96000 --clip-output removed.wav
qwave paste cut.wav clip.wav restored.wav --start-frame 48000
qwave delete input.wav deleted.wav --start-frame 48000 --end-frame 96000
qwave trim input.wav trimmed.wav --start-frame 48000 --end-frame 96000
qwave export trimmed.wav delivery.wav
```

Native WAV handles 8-, 16-, 24-, and 32-bit integer PCM and 32-bit float; native exports are 32-bit float. Additional import/export capabilities depend on the machine. Run `qwave formats` for backend information. An extension is not a guarantee that every codec, stream layout, or sample rate in that container will work; an actual conversion error is reported rather than silently writing WAV under another name. On macOS, Core Audio conversion is available via the system's `afconvert`; optional `ffmpeg` is discovered on the application process's `PATH`. No codec binary is bundled. For example, when available, use `.flac` for integer lossless, `.alac` for Apple Lossless in an MPEG-4 audio container, and `.m4a` for AAC. To preserve processed float samples without integer quantization, use native float WAV. File metadata and original speaker-layout tags are not preserved. External conversion uses temporary local files, so leave disk space for decoded audio.

Single-file edit commands keep the channels together. Missing end means end of file, except on paste, where it means insert at the start offset. Giving paste both bounds replaces that range. Destinations are not overwritten. If a cut requests two destinations and the second write fails, the clip can remain.

Waveform requests accept 1–4096 buckets and return at most one bucket per frame. Given `n` returned buckets and `length = end_frame - start_frame`, bucket `i` covers frames `start_frame + floor(i * length / n)` through (but excluding) `start_frame + floor((i + 1) * length / n)`.

### Agent skill

Choose **QWave → Install Agent Skill** in a build from `main`. Select one or more agent icons, click **Continue**, review the paths and click **Install skill**. QWave checks the destinations, writes the files and verifies them. Click **Copy prompt** to try the skill in a new chat.

To select agents from the bundled CLI:

```sh
/Applications/QWave.app/Contents/MacOS/qwave skill install --agent codex,opencode,claude-code
```

QWave writes `SKILL.md` under `~/.agents/skills/qwave` for Codex, `~/.config/opencode/skills/qwave` for OpenCode and `~/.claude/skills/qwave` for Claude Code. OpenCode can also discover Codex and Claude Code skills. Without `--agent`, the CLI uses the shared Codex location and adds Claude Code if `~/.claude` exists. No changes to PATH, API keys or agent permissions are needed. Your agent needs access to the files and permission to run the CLI.

Open a new chat or reload skills, then ask for a specific edit. For example: “Use QWave to silence 01:10–01:12 on both channels of take.wav without shortening it. Save a new file.” Save any open project first: the CLI edits files, not unsaved changes in the window.

Repeat the command to refresh an unmodified installation. QWave refuses to overwrite a customized skill. To uninstall, delete only the installed `SKILL.md` files shown by the installer.

### Agent interface

Commands never prompt. Success writes one JSON object with `schema_version: 1` and an `operation` to stdout. Project mutations return the updated state; export returns the destination and mix properties. Single-file inspect returns decoded audio properties; waveform returns `peaks` or `channel_peaks`; play returns `status: "completed"` after playback. Single-file WAV writes retain the existing `audio` result; other formats report the input to the encoder as `render`, not an invented encoded bit depth.

Runtime failures write JSON on stderr with `error` and `message`. Exit codes: 0 success, 1 I/O/project/backend failure, 2 invalid CLI usage or invalid audio arguments, 3 playback device failure. Help, version, and syntax errors use standard text output.
