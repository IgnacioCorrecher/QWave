use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

mod project_cli;
use clap::{Args, Parser, Subcommand};
use qwave::formats;
use qwave::{Audio, AudioError};
use serde::Serialize;

#[derive(Parser)]
#[command(version, display_name = "QWave", about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Install or refresh the QWave Agent Skill for this user.
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
    },
    /// Manage persistent multitrack projects.
    Project {
        #[command(subcommand)]
        command: project_cli::ProjectCommand,
    },
    /// List audio backends and format capabilities on this machine.
    Formats,
    /// Decode audio and print its audio properties.
    Inspect { path: PathBuf },
    /// Print min/max waveform buckets for the requested frame range.
    Waveform {
        path: PathBuf,
        #[arg(long, default_value_t = 512)]
        buckets: usize,
        /// Return a separate array of peaks for each channel (in source order).
        #[arg(long)]
        channels: bool,
        #[command(flatten)]
        range: Frames,
    },
    /// Play through the default output and wait for completion. Ctrl+C stops playback.
    Play {
        path: PathBuf,
        #[command(flatten)]
        range: Frames,
    },
    /// Write the current audio to a new file (format from extension).
    Export { path: PathBuf, output: PathBuf },
    /// Write just the selected frames to an audio clip (a persistent clipboard).
    Copy(EditRange),
    /// Remove selected frames and write the remaining audio; optionally save the cut clip.
    Cut {
        #[command(flatten)]
        edit: EditRange,
        #[arg(long, value_name = "AUDIO")]
        clip_output: Option<PathBuf>,
    },
    /// Remove selected frames and write the remaining audio.
    Delete(EditRange),
    /// Keep only selected frames and write the result.
    Trim(EditRange),
    /// Insert a clip at --start-frame, or replace through --end-frame (exclusive).
    Paste {
        path: PathBuf,
        clip: PathBuf,
        output: PathBuf,
        #[command(flatten)]
        range: Frames,
    },
}

#[derive(Subcommand)]
enum SkillCommand {
    /// Install for Codex, OpenCode and existing Claude Code profiles.
    Install {
        /// Select agents explicitly. Repeat or separate with commas.
        #[arg(long = "agent", value_enum, value_delimiter = ',')]
        agents: Vec<qwave::skill::Agent>,
    },
}

#[derive(Args)]
struct Frames {
    /// First frame, inclusive (zero-based).
    #[arg(long, default_value_t = 0)]
    start_frame: u64,
    /// Last frame, exclusive (defaults to the end of the audio).
    #[arg(long)]
    end_frame: Option<u64>,
}

#[derive(Args)]
struct EditRange {
    path: PathBuf,
    output: PathBuf,
    #[command(flatten)]
    range: Frames,
}

#[derive(Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum ResultData {
    Inspect {
        audio: qwave::AudioInfo,
    },
    Waveform {
        start_frame: u64,
        end_frame: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        peaks: Option<Vec<qwave::Peak>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        channel_peaks: Option<Vec<Vec<qwave::Peak>>>,
    },
    Play {
        start_frame: u64,
        end_frame: u64,
        status: &'static str,
    },
}

#[derive(Serialize)]
#[serde(untagged)]
enum Output {
    Project(serde_json::Value),
    Read(ResultData),
    Write(Written),
}

#[derive(Serialize)]
struct Written {
    operation: &'static str,
    output: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio: Option<qwave::AudioInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    render: Option<qwave::AudioInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clip_output: Option<PathBuf>,
}

fn write(
    audio: &Audio,
    output: PathBuf,
    operation: &'static str,
    clip_output: Option<PathBuf>,
) -> Result<Output, AudioError> {
    formats::export(audio, &output)?;
    let wave = output
        .extension()
        .and_then(|e| e.to_str())
        .is_none_or(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("wave"));
    Ok(Output::Write(Written {
        operation,
        output,
        audio: wave.then_some(qwave::AudioInfo {
            bits_per_sample: 32,
            encoding: "pcm_float",
            ..audio.info()
        }),
        render: (!wave).then_some(audio.info()),
        clip_output,
    }))
}

#[derive(Serialize)]
struct Success {
    schema_version: u32,
    #[serde(flatten)]
    data: Output,
}

#[derive(Serialize)]
struct Failure {
    schema_version: u32,
    error: &'static str,
    message: String,
}

fn run(command: Command) -> Result<Output, AudioError> {
    Ok(Output::Read(match command {
        Command::Skill {
            command: SkillCommand::Install { agents },
        } => {
            let paths = if agents.is_empty() {
                qwave::skill::install()
            } else {
                qwave::skill::install_for(&agents)
            }
            .map_err(AudioError::Skill)?;
            return Ok(Output::Project(
                serde_json::json!({"operation":"skill_install","paths":paths}),
            ));
        }
        Command::Formats => {
            return Ok(Output::Project(
                serde_json::json!({"operation":"formats","capabilities":formats::capabilities()}),
            ));
        }
        Command::Project { command } => return Ok(Output::Project(project_cli::run(command)?)),
        Command::Inspect { path } => ResultData::Inspect {
            audio: formats::open(&path)?.info(),
        },
        Command::Waveform {
            path,
            buckets,
            channels,
            range,
        } => {
            let audio = formats::open(&path)?;
            let frames = audio.frame_range(range.start_frame, range.end_frame)?;
            let (peaks, channel_peaks) = if channels {
                (
                    None,
                    Some(audio.waveform_channels(frames.clone(), buckets)?),
                )
            } else {
                (Some(audio.waveform(frames.clone(), buckets)?), None)
            };
            ResultData::Waveform {
                start_frame: frames.start,
                end_frame: frames.end,
                peaks,
                channel_peaks,
            }
        }
        Command::Play { path, range } => {
            let audio = formats::open(&path)?;
            let frames = audio.frame_range(range.start_frame, range.end_frame)?;
            audio.play(frames.clone())?.wait()?;
            ResultData::Play {
                start_frame: frames.start,
                end_frame: frames.end,
                status: "completed",
            }
        }
        Command::Export { path, output } => {
            return write(&formats::open(&path)?, output, "export", None);
        }
        Command::Copy(edit) => return edit_file(edit, "copy", Audio::copy),
        Command::Delete(edit) => return edit_file(edit, "delete", Audio::delete),
        Command::Trim(edit) => return edit_file(edit, "trim", Audio::trim),
        Command::Cut { edit, clip_output } => {
            let audio = formats::open(&edit.path)?;
            let frames = audio.frame_range(edit.range.start_frame, edit.range.end_frame)?;
            if let Some(clip_path) = &clip_output {
                if edit.output == *clip_path || edit.output.symlink_metadata().is_ok() {
                    return Err(AudioError::DestinationExists);
                }
                let (remaining, clip) = audio.cut(frames)?;
                formats::export(&clip, clip_path)?;
                return write(&remaining, edit.output, "cut", clip_output);
            }
            return write(&audio.delete(frames)?, edit.output, "cut", None);
        }
        Command::Paste {
            path,
            clip,
            output,
            range,
        } => {
            let audio = formats::open(&path)?;
            let clip = formats::open(&clip)?;
            let end = range.end_frame.unwrap_or(range.start_frame);
            let audio = audio.paste(range.start_frame..end, &clip)?;
            return write(&audio, output, "paste", None);
        }
    }))
}

fn edit_file(
    edit: EditRange,
    operation: &'static str,
    change: fn(&Audio, std::ops::Range<u64>) -> Result<Audio, AudioError>,
) -> Result<Output, AudioError> {
    let source = formats::open(&edit.path)?;
    let frames = source.frame_range(edit.range.start_frame, edit.range.end_frame)?;
    write(&change(&source, frames)?, edit.output, operation, None)
}

fn json_line(mut out: impl Write, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut out, value)?;
    out.write_all(b"\n")?;
    out.flush()
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(data) => match json_line(
            io::stdout().lock(),
            &Success {
                schema_version: 1,
                data,
            },
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                if error.kind() != io::ErrorKind::BrokenPipe {
                    let _ = writeln!(io::stderr(), "QWave: {error}");
                }
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            let code = error.code();
            let exit = match code {
                "invalid_argument" => 2,
                "audio_output" => 3,
                _ => 1,
            };
            let _ = json_line(
                io::stderr().lock(),
                &Failure {
                    schema_version: 1,
                    error: code,
                    message: error.to_string(),
                },
            );
            ExitCode::from(exit)
        }
    }
}
