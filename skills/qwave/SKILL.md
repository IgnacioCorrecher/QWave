---
name: qwave
description: Use QWave on macOS to inspect recordings, measure peaks, cut or trim audio, silence a range, apply fades or gain, normalize, combine tracks, edit .qwave projects and export mixes or clips. Use for local audio editing and batch conversion with the bundled CLI.
---

# QWave

Run the edits locally. Work on files, not a live editor window. Prefer the shortest workflow that preserves the user's source and timing.

## Find the CLI

In each fresh shell resolve `q` before using the examples. No shell configuration, GUI session or separate installation is required.

```sh
q=/Applications/QWave.app/Contents/MacOS/qwave
if [ ! -x "$q" ]; then q="$HOME/Applications/QWave.app/Contents/MacOS/qwave"; fi
if [ ! -x "$q" ]; then q=$(command -v qwave) || exit 1; fi
"$q" --version
```

If unavailable, locate the user's installed QWave.app and use its `Contents/MacOS/qwave`. Quote paths. Consult `"$q" project --help` or append `--help` to a subcommand if the installed version differs. Don't install packages to work around an unknown command.

## Plan from the actual input

- Audio: `"$q" inspect "$input"` → `audio.sample_rate`, `frames`, `channels`, `duration_seconds`. Projects: `"$q" project inspect "$project"` → `sample_rate`, `output_channels`, `tracks[]` with `id`, `name`, `frames`, routing, selection and monitor state. Timeline length is the largest track length.
- For a timestamp, use `round(seconds * sample_rate)`. Convert each absolute boundary independently. Start is inclusive, end exclusive, both in frames, not interleaved samples. Verify `0 <= start < end <= frames`. For “from 2s for 5s” use 2s to 7s. Use the project rate after import.
- Pick new output names. Projects save after every successful mutation. For an existing project, use a fresh working copy unless the user requested in-place changes. Never edit a project concurrently with the GUI or another process. Apply multiple ripple deletions from the end backwards. Don't retry a mutation blindly after an interruption.
- Inspect before guessing. Ask for clarification if the desired interval, target speaker/channel, or whether to close a gap is ambiguous. Peaks alone don't identify speech, music or words.

## Single recording, all channels together

Set `input`, `output`, `start` and `end` from the request. Pick one operation:

```sh
"$q" trim "$input" "$output" --start-frame "$start" --end-frame "$end"
"$q" delete "$input" "$output" --start-frame "$start" --end-frame "$end"
"$q" cut "$input" "$output" --start-frame "$start" --end-frame "$end" --clip-output "$removed"
"$q" paste "$input" "$clip" "$output" --start-frame "$start"
"$q" export "$input" "$output"
```

`trim` or `copy` keeps only the interval. `delete` closes the gap. `cut` can also save the removed interval. Paste inserts unless given `--end-frame` to replace. Match sample rates and channel counts. `formats` lists available codecs; prefer float WAV for intermediates. Exports choose format by extension and refuse existing destinations.

## Fade, normalize, mix or edit individual channels

Example: apply a 250 ms fade-in to a recording, then normalize the group to −1 dBFS. Substitute the measured `rate` and `frames` and use a new `project` and `output`. Run only requested operations. Stop on failure.

```sh
set -e
"$q" project create "$project" --sample-rate "$rate"
"$q" project import "$project" "$input"
"$q" project inspect "$project"
fade=$(( (rate + 2) / 4 ))
"$q" project edit "$project" fade-in --all --end-frame "$fade"
"$q" project edit "$project" normalize --all --end-frame "$frames"
"$q" project export "$project" "$output"
"$q" inspect "$output"
```

- Skip create/import for existing projects. Importing several files aligns them at frame zero, not end to end. Mismatched rates are resampled. For a fade-out use `[frames - fade, frames)`. Check the recording is long enough.
- Explicitly pass `--all` or `--track 1,2` using **actual IDs** from inspect, not list indexes. Stereo is displayed together but has two CLI lanes. Include both to preserve balance. Editing just one lane's length or monitor state can separate the pair in the editor.
- `project edit FILE OP` requires `--end-frame`. Operations: `silence` preserves timing, `trim` keeps only the range, `delete` closes it, `fade-in`, `fade-out`, `gain-up` (+3 dB), `gain-down` (−3 dB), `normalize` (one shared peak gain, not LUFS).
- `project copy FILE CLIP.qwave` and `project cut FILE CLIP.qwave` take target flags and frame bounds. `project paste FILE CLIP.qwave --start-frame N` inserts; add `--end-frame M` to replace. Match the rate and number of target lanes in order.
- `project monitor FILE mute|unmute|solo|unsolo --track ID` changes playback **and export**. Mute wins. Selection and collapse do not isolate audio. `project export FILE OUT` renders the audible mix; add frame bounds for an excerpt. For a single stem, isolate the requested lanes on a copy. Soloing preserves bus width. Only play audio on request; `project play` blocks and `--loop` runs until interrupted.

## Verify and report

Inspect the result, check expected length, channels and rate. `"$q" waveform "$output" --channels --buckets 1` gives exact channel extrema in `channel_peaks`. Peak amplitude is `max(abs(min), abs(max))`; dBFS is `20*log10(peak)` or −∞ for zero. Above 1 may clip. Normalizing lanes doesn't guarantee a safe summed mix. Use 128–512 buckets and narrower frame bounds to investigate quiet regions; never delete audio on a coarse peak estimate alone.

Success returns one JSON object (`schema_version: 1`, `operation`) on stdout. Read stderr and exit status on failure: 1 I/O/project/backend, 2 arguments, 3 playback. Help and parsing errors can be plain text. Check for partial outputs before retrying. Report output paths, exact edits and measured results. Don't claim to have listened based on waveform data.
