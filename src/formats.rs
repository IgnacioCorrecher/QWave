use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufRead, BufReader},
    path::Path,
    process::{Command, Output, Stdio},
    sync::OnceLock,
};

use serde_json::{Value, json};

use crate::{Audio, AudioError};

const AFCONVERT: &str = "/usr/bin/afconvert";
const FFMPEG: &str = "ffmpeg";

// File extensions, Core Audio file type, and the encoder we can actually use.
// afconvert -hf lists container/codec combinations, including read-only ones.
const AF_FORMATS: &[(&str, &str, Option<&str>)] = &[
    ("aac adts", "adts", Some("aac ")),
    ("ac3", "ac-3", None),
    ("aif aiff", "AIFF", Some("BEI24")),
    ("aifc", "AIFC", Some("BEF32")),
    ("alac", "m4af", Some("alac")),
    ("amr awb", "amrf", None),
    ("au snd", "NeXT", Some("BEI24")),
    ("caf caff", "caff", Some("LEF32")),
    ("ec3 eac3", "ec-3", None),
    ("flac", "flac", Some("flac")),
    ("m4a m4r", "m4af", Some("aac ")),
    ("m4b", "m4bf", Some("aac ")),
    ("mp1", "MPG1", None),
    ("mp2 mpa", "MPG2", None),
    ("mp3", "MPG3", None),
    ("mp4 mpg4", "mp4f", Some("aac ")),
    ("oga ogg opus", "Oggf", None),
    ("w64", "W64f", Some("LEF32")),
    ("wav wave", "WAVE", None),
    ("3gp 3gpp", "3gpp", Some("aac ")),
    ("3g2 3gp2", "3gp2", Some("aac ")),
];

// Extensions, demuxer name from -formats, and typical audio decoder. Container
// support does not imply support for every codec it can carry.
const FF_IMPORTS: &[(&str, &str, &str)] = &[
    ("aac adts", "aac", "aac"),
    ("ac3", "ac3", "ac3"),
    ("aif aifc aiff", "aiff", "pcm_s16be"),
    ("alac", "mov", "alac"),
    ("amr awb", "amr", "amrnb amrwb"),
    ("au snd", "au", "pcm_s16be"),
    ("caf caff", "caf", "pcm_f32le pcm_s16le pcm_s16be"),
    ("ec3 eac3", "eac3", "eac3"),
    ("flac", "flac", "flac"),
    (
        "m4a m4b m4r mov mp4 mpg4 3gp 3gpp 3g2 3gp2",
        "mov",
        "aac alac",
    ),
    ("mka mkv webm", "matroska", "aac flac opus vorbis"),
    ("mp1", "mp3", "mp1 mp1float"),
    ("mp2 mpa", "mp3", "mp2 mp2float"),
    ("mp3", "mp3", "mp3 mp3float"),
    ("oga ogg", "ogg", "vorbis libvorbis opus libopus flac"),
    ("opus", "ogg", "opus libopus"),
    ("ts m2ts", "mpegts", "aac ac3 mp2"),
    ("w64", "w64", "pcm_s16le pcm_f32le"),
    ("wav wave", "wav", "pcm_s16le pcm_f32le"),
    ("wma", "asf", "wmav1 wmav2 wmapro wmalossless"),
];

// Extensions, muxer, encoder.
const FF_EXPORTS: &[(&str, &str, &str)] = &[
    ("aac adts", "adts", "aac"),
    ("ac3", "ac3", "ac3"),
    ("aif aiff", "aiff", "pcm_s24be"),
    ("aifc", "aiff", "pcm_f32be"),
    ("alac", "ipod", "alac"),
    ("au snd", "au", "pcm_s24be"),
    ("caf caff", "caf", "pcm_f32le"),
    ("ec3 eac3", "eac3", "eac3"),
    ("flac", "flac", "flac"),
    ("m4a m4b m4r", "ipod", "aac"),
    ("mka mkv", "matroska", "flac"),
    ("mov", "mov", "aac"),
    ("mp2 mpa", "mp2", "mp2"),
    ("mp3", "mp3", "libmp3lame"),
    ("mp3", "mp3", "libshine"),
    ("mp4 mpg4", "mp4", "aac"),
    ("oga ogg", "ogg", "libvorbis"),
    ("opus", "opus", "libopus"),
    ("w64", "w64", "pcm_f32le"),
    ("webm", "webm", "libopus"),
    ("wma", "asf", "wmav2"),
    ("3gp 3gpp", "3gp", "aac"),
    ("3g2 3gp2", "3g2", "aac"),
];

struct Ffmpeg {
    demuxers: BTreeSet<String>,
    muxers: BTreeSet<String>,
    decoders: BTreeSet<String>,
    encoders: BTreeSet<String>,
}

impl Ffmpeg {
    fn discover() -> Option<Self> {
        let formats = ffmpeg_listing("-formats")?;
        let audio_codecs = |option| {
            Some(
                listing_rows(&ffmpeg_listing(option)?)
                    .filter(|(flags, _)| flags.len() == 6 && flags.starts_with('A'))
                    .map(|(_, codec)| codec.to_owned())
                    .collect(),
            )
        };
        let collect_formats = |direction| {
            listing_rows(&formats)
                .filter(|(flags, _)| {
                    matches!(*flags, "D" | "E" | "DE") && flags.contains(direction)
                })
                .flat_map(|(_, names)| names.split(',').map(str::to_owned))
                .collect()
        };
        let ffmpeg = Self {
            demuxers: collect_formats('D'),
            muxers: collect_formats('E'),
            decoders: audio_codecs("-decoders")?,
            encoders: audio_codecs("-encoders")?,
        };
        (!ffmpeg.demuxers.is_empty() || !ffmpeg.muxers.is_empty()).then_some(ffmpeg)
    }

    fn import_formats(&self) -> impl Iterator<Item = &(&'static str, &'static str, &'static str)> {
        FF_IMPORTS.iter().filter(|(_, demuxer, decoders)| {
            self.muxers.contains("wav")
                && self.encoders.contains("pcm_f32le")
                && self.demuxers.contains(*demuxer)
                && decoders
                    .split_whitespace()
                    .any(|name| self.decoders.contains(name))
        })
    }

    fn export_formats(&self) -> impl Iterator<Item = &(&'static str, &'static str, &'static str)> {
        FF_EXPORTS.iter().filter(|(_, muxer, encoder)| {
            self.demuxers.contains("wav")
                && self.decoders.contains("pcm_f32le")
                && self.muxers.contains(*muxer)
                && self.encoders.contains(*encoder)
        })
    }
}

fn ffmpeg_listing(option: &str) -> Option<String> {
    let output = Command::new(FFMPEG)
        .args(["-hide_banner", option])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    output.status.success().then(|| listing_text(&output))
}

fn listing_text(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn listing_rows(listing: &str) -> impl Iterator<Item = (&str, &str)> {
    listing.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let flags = words.next()?;
        let name = words.next()?;
        (name != "=").then_some((flags, name))
    })
}

fn af_types() -> &'static BTreeSet<String> {
    static TYPES: OnceLock<BTreeSet<String>> = OnceLock::new();
    TYPES.get_or_init(|| {
        if !cfg!(target_os = "macos") {
            return BTreeSet::new();
        }
        let Ok(output) = Command::new(AFCONVERT)
            .arg("-hf")
            .stdin(Stdio::null())
            .output()
        else {
            return BTreeSet::new();
        };
        // afconvert prints valid help with a nonzero exit status.
        listing_text(&output)
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix('\'')?.split_once("' = "))
            .map(|(name, _)| name.to_owned())
            .collect()
    })
}

fn ffmpeg() -> Option<&'static Ffmpeg> {
    static BACKEND: OnceLock<Option<Ffmpeg>> = OnceLock::new();
    BACKEND.get_or_init(Ffmpeg::discover).as_ref()
}

fn extension(path: &Path) -> Option<String> {
    path.extension()?.to_str().map(str::to_ascii_lowercase)
}

fn matches_extension(extensions: &str, extension: &str) -> bool {
    extensions.split_whitespace().any(|name| name == extension)
}

fn format_io(operation: &str, error: io::Error) -> AudioError {
    AudioError::Format(format!("{operation}: {error}"))
}

fn private_workspace(parent: &Path) -> io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.tempdir_in(std::path::absolute(parent)?)
}

fn check_converted_file(path: &Path) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| format!("read converter output: {error}"))?;
    if metadata.is_file() && metadata.len() > 0 {
        Ok(())
    } else {
        Err("converter did not produce an audio file".into())
    }
}

fn run_converter(backend: &str, command: &mut Command) -> Result<(), String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{backend}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let details = String::from_utf8_lossy(&output.stderr);
    let details = details.trim();
    if details.is_empty() {
        Err(format!("{backend}: {}", output.status))
    } else {
        Err(format!("{backend}: {details}"))
    }
}

fn afconvert(input: &Path, output: &Path, file_type: &str, codec: &str) -> Result<(), String> {
    run_converter(
        "afconvert",
        Command::new(AFCONVERT)
            .args(["-f", file_type, "-d", codec])
            .arg(input)
            .arg(output),
    )
}

fn af_writable_formats() -> &'static BTreeSet<(&'static str, &'static str)> {
    static WRITABLE: OnceLock<BTreeSet<(&str, &str)>> = OnceLock::new();
    WRITABLE.get_or_init(|| probe_af_encoders().unwrap_or_default())
}

fn probe_af_encoders() -> Result<BTreeSet<(&'static str, &'static str)>, hound::Error> {
    let types = af_types();
    if !types.contains("WAVE") {
        return Ok(BTreeSet::new());
    }
    let work = private_workspace(&std::env::temp_dir())?;
    let input = work.path().join("probe.wav");
    let mut wav = hound::WavWriter::create(
        &input,
        hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )?;
    for _ in 0..8192 {
        wav.write_sample(0.0_f32)?;
    }
    wav.finalize()?;

    let mut writable = BTreeSet::new();
    let mut tested = BTreeSet::new();
    for (index, &(extensions, file_type, codec)) in AF_FORMATS.iter().enumerate() {
        if let Some(codec) = codec
            && types.contains(file_type)
            && tested.insert((file_type, codec))
        {
            let ext = extensions.split_whitespace().next().unwrap();
            let output = work.path().join(format!("probe-{index}.{ext}"));
            if afconvert(&input, &output, file_type, codec)
                .and_then(|()| check_converted_file(&output))
                .is_ok()
            {
                writable.insert((file_type, codec));
            }
        }
    }
    Ok(writable)
}

fn ffmpeg_command() -> Command {
    let mut command = Command::new(FFMPEG);
    command.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-xerror",
        "-n",
    ]);
    command
}

fn ffmpeg_import(backend: &Ffmpeg, input: &Path, output: &Path) -> Result<(), String> {
    // Limit content probing to media containers. Do not interpret inputs as
    // playlists, capture devices, or references to remote media.
    let demuxers = backend
        .import_formats()
        .map(|(_, demuxer, _)| *demuxer)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(",");
    run_converter(
        FFMPEG,
        ffmpeg_command()
            .args([
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                &demuxers,
                "-i",
            ])
            .arg(input)
            .args(["-map", "0:a:0", "-c:a", "pcm_f32le", "-f", "wav"])
            .arg(output),
    )
}

fn ffmpeg_export(
    input: &Path,
    output: &Path,
    muxer: &str,
    encoder: &str,
    channels: u16,
) -> Result<(), String> {
    let mut command = ffmpeg_command();
    command.args(["-f", "wav"]);
    if channels == 1 {
        // Hound marks a single WAV channel as front-left. Relabel the
        // input as mono so FFmpeg doesn't upmix to satisfy the encoder.
        command.args(["-channel_layout", "mono"]);
    }
    command
        .arg("-i")
        .arg(input)
        .args(["-map", "0:a:0", "-c:a", encoder, "-f", muxer]);
    match encoder {
        "libmp3lame" => command.args(["-q:a", "2"]),
        "libvorbis" => command.args(["-q:a", "5"]),
        _ => &mut command,
    };
    run_converter(FFMPEG, command.arg(output))
}

fn open_transcoded_wave(path: &Path) -> Result<Audio, AudioError> {
    let size = fs::metadata(path)
        .map_err(|error| format_io("read converter output", error))?
        .len();
    if size > u64::from(u32::MAX) {
        return Err(AudioError::TooLarge);
    }
    Audio::open(path)
}

/// Open native PCM WAV or decode a local audio file using an available backend.
pub fn open(path: &Path) -> Result<Audio, AudioError> {
    let absolute = std::path::absolute(path).map_err(|error| format_io("resolve input", error))?;
    let read_error = |error| AudioError::Wav(hound::Error::IoError(error));
    if !fs::metadata(&absolute).map_err(read_error)?.is_file() {
        return Err(AudioError::Format("input must be a regular file".into()));
    }
    let mut reader = BufReader::new(File::open(&absolute).map_err(read_error)?);
    let header = reader.fill_buf().map_err(read_error)?;
    let wave = header.get(8..12) == Some(b"WAVE");
    let riff = wave && header.starts_with(b"RIFF");
    let alternate_wave = wave
        && [b"RF64", b"BW64", b"RIFX"]
            .iter()
            .any(|id| header.starts_with(*id));
    let extension = extension(path);
    let explicit_wav = matches!(extension.as_deref(), Some("wav" | "wave"));
    let legacy_extensionless = path.extension().is_none_or(|ext| ext.is_empty()) && !wave;
    let native_error = if riff || legacy_extensionless || (explicit_wav && !alternate_wave) {
        match hound::WavReader::new(reader)
            .map_err(AudioError::from)
            .and_then(Audio::decode)
        {
            Ok(audio) => return Ok(audio),
            Err(error) if legacy_extensionless => Some(error),
            // Compressed RIFF/WAVE variants can fail Hound's PCM-oriented
            // format checks before it identifies the codec as unsupported.
            Err(error @ AudioError::Wav(hound::Error::FormatError(_))) if riff => Some(error),
            Err(error @ AudioError::Wav(hound::Error::Unsupported))
            | Err(error @ AudioError::Invalid("unsupported sample format")) => Some(error),
            Err(error) => return Err(error),
        }
    } else {
        None
    };

    let work = private_workspace(&std::env::temp_dir())
        .map_err(|error| format_io("create decode workspace", error))?;
    let mut failures = native_error
        .iter()
        .map(|error| format!("native: {error}"))
        .collect::<Vec<_>>();
    let mut attempt = |backend: &str, output: &Path, converted: Result<(), String>| match converted
        .and_then(|()| open_transcoded_wave(output).map_err(|error| format!("{backend}: {error}")))
    {
        Ok(audio) => Some(audio),
        Err(error) => {
            failures.push(error);
            None
        }
    };
    if af_types().contains("WAVE") {
        let output = work.path().join("core-audio.wav");
        if let Some(audio) = attempt(
            "afconvert",
            &output,
            afconvert(&absolute, &output, "WAVE", "LEF32"),
        ) {
            return Ok(audio);
        }
    }
    if let Some(backend) = ffmpeg().filter(|backend| backend.import_formats().next().is_some()) {
        let output = work.path().join("ffmpeg.wav");
        if let Some(audio) = attempt(FFMPEG, &output, ffmpeg_import(backend, &absolute, &output)) {
            return Ok(audio);
        }
    }

    if let Some(error) = native_error
        && (legacy_extensionless || matches!(error, AudioError::Wav(hound::Error::FormatError(_))))
    {
        // Preserve the original malformed-WAV error when no converter accepts it.
        return Err(error);
    }
    let detail = failures.join("; ");
    Err(AudioError::Format(if detail.is_empty() {
        format!(
            "cannot decode {}: no conversion backend available; install FFmpeg",
            path.display()
        )
    } else {
        format!("cannot decode {}: {detail}", path.display())
    }))
}

/// Export to the extension selected by the destination. An extensionless
/// destination retains the original WAV behavior.
pub fn export(audio: &Audio, path: &Path) -> Result<(), AudioError> {
    let absolute =
        std::path::absolute(path).map_err(|error| format_io("resolve destination", error))?;
    match fs::symlink_metadata(&absolute) {
        Ok(_) => return Err(AudioError::DestinationExists),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format_io("check destination", error)),
    }

    let ext = extension(path);
    let ext = match ext.as_deref() {
        Some("" | "wav" | "wave") => return audio.export_wav(path),
        Some(ext) => ext,
        None if path.extension().is_none() => return audio.export_wav(path),
        None => {
            return Err(AudioError::Format(
                "destination extension is not UTF-8".into(),
            ));
        }
    };
    let af_format = AF_FORMATS
        .iter()
        .find_map(|&(extensions, file_type, codec)| {
            (matches_extension(extensions, ext) && af_types().contains(file_type))
                .then_some(codec.map(|codec| (file_type, codec)))
                .flatten()
        });
    let parent = absolute.parent().unwrap_or(Path::new("."));
    let mut failures = Vec::new();
    let mut attempt =
        |convert: &mut dyn FnMut(&Path, &Path) -> Result<(), String>| -> Result<bool, AudioError> {
            let work = private_workspace(parent)
                .map_err(|error| format_io("create export workspace", error))?;
            let input = work.path().join("source.wav");
            let output = work.path().join(format!("output.{ext}"));
            audio.export_wav(&input)?;
            match convert(&input, &output).and_then(|()| check_converted_file(&output)) {
                Ok(()) => {
                    let staged = tempfile::TempPath::try_from_path(output)
                        .map_err(|error| format_io("prepare converted output", error))?;
                    staged.persist_noclobber(&absolute).map_err(|err| {
                        if err.error.kind() == io::ErrorKind::AlreadyExists {
                            AudioError::DestinationExists
                        } else {
                            format_io("publish converted output", err.error)
                        }
                    })?;
                    Ok(true)
                }
                Err(error) => {
                    failures.push(error);
                    Ok(false)
                }
            }
        };
    if let Some((file_type, codec)) = af_format
        && attempt(&mut |input, output| afconvert(input, output, file_type, codec))?
    {
        return Ok(());
    }
    if let Some(backend) = ffmpeg() {
        for &(_, muxer, encoder) in backend
            .export_formats()
            .filter(|(extensions, _, _)| matches_extension(extensions, ext))
        {
            if attempt(&mut |input, output| {
                ffmpeg_export(input, output, muxer, encoder, audio.info().channels)
            })? {
                return Ok(());
            }
        }
    }
    Err(AudioError::Format(if failures.is_empty() {
        let known_to_ffmpeg = FF_EXPORTS
            .iter()
            .any(|(extensions, _, _)| matches_extension(extensions, ext));
        if known_to_ffmpeg {
            format!("cannot export .{ext}: requires FFmpeg with a compatible muxer and encoder")
        } else {
            format!("unsupported export extension .{ext}; see qwave formats")
        }
    } else {
        format!("cannot export .{ext}: {}", failures.join("; "))
    }))
}

/// Discover available backends and their supported filename extensions.
pub fn capabilities() -> Value {
    let af_types = af_types();
    let af_formats = AF_FORMATS
        .iter()
        .filter(|(_, file_type, _)| af_types.contains(*file_type));
    let af_imports: BTreeSet<_> = af_formats
        .clone()
        .flat_map(|(exts, _, _)| exts.split_whitespace())
        .collect();
    let af_writable = af_writable_formats();
    let af_exports: BTreeSet<_> = af_formats
        .filter(|(_, file_type, codec)| {
            codec.is_some_and(|codec| af_writable.contains(&(*file_type, codec)))
        })
        .flat_map(|(exts, _, _)| exts.split_whitespace())
        .collect();
    let ffmpeg = ffmpeg();
    let ff_imports: BTreeSet<_> = ffmpeg
        .into_iter()
        .flat_map(Ffmpeg::import_formats)
        .flat_map(|(exts, _, _)| exts.split_whitespace())
        .collect();
    let ff_exports: BTreeSet<_> = ffmpeg
        .into_iter()
        .flat_map(Ffmpeg::export_formats)
        .flat_map(|(exts, _, _)| exts.split_whitespace())
        .collect();
    let combined = |af: &BTreeSet<&str>, ff: &BTreeSet<&str>| {
        let mut extensions: BTreeSet<_> = af.union(ff).copied().collect();
        extensions.extend(["wav", "wave"]);
        json!(extensions)
    };
    json!({
        "backends": {
            "native": {"available": true, "import": ["wav", "wave"], "export": ["wav", "wave"]},
            "afconvert": {"available": af_types.contains("WAVE"), "import": af_imports, "export": af_exports},
            "ffmpeg": {"available": ffmpeg.is_some(), "import": ff_imports, "export": ff_exports},
        },
        "import": combined(&af_imports, &ff_imports),
        "export": combined(&af_exports, &ff_exports),
        "qualification": "Lists filename extensions, not every codec in each container. Core Audio exports are verified with a short 48 kHz stereo encode; FFmpeg entries are derived from the installed muxers, demuxers, encoders, and decoders. Individual files and audio parameters can still be unsupported.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{f32::consts::TAU, path::PathBuf};

    fn fixture(directory: &Path, channels: u16, rate: u32) -> (PathBuf, Audio) {
        let path = directory.join("fixture without extension");
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for frame in 0..rate / 4 {
            for channel in 0..channels {
                let wave = if channel == 0 { 393.0 } else { 809.0 };
                let amplitude = if channel == 0 { 18_000.0 } else { 7600.0 };
                let phase = frame as f32 * TAU * wave / rate as f32;
                writer
                    .write_sample((amplitude * phase.sin()) as i16)
                    .unwrap();
            }
        }
        writer.finalize().unwrap();
        let audio = open(&path).unwrap();
        (path, audio)
    }

    fn assert_roundtrip(source: &Audio, decoded: &Audio, label: &str, exact: bool) {
        let input = source.info();
        let output = decoded.info();
        assert_eq!(output.channels, input.channels, "{label}");
        assert_eq!(output.sample_rate, input.sample_rate, "{label}");
        if exact {
            assert_eq!(output.frames, input.frames, "{label}");
            assert_eq!(decoded.samples, source.samples, "{label}");
            return;
        }
        assert!(
            input.frames.abs_diff(output.frames) <= 4608,
            "{label}: {output:?}"
        );
        let middle = 4000..8000;
        let peaks = decoded.waveform_channels(middle, 1).unwrap();
        assert!(
            (0.31..0.74).contains(&peaks[0][0].max),
            "{label}: {peaks:?}"
        );
        if output.channels == 2 {
            assert!(
                (0.12..0.30).contains(&peaks[1][0].max),
                "{label}: {peaks:?}"
            );
        }
    }

    #[test]
    fn native_wav_and_invalid_wav_keep_existing_behavior() {
        let work = tempfile::tempdir().unwrap();
        let (_, source) = fixture(work.path(), 1, 44_100);
        assert_eq!(source.info().bits_per_sample, 16);
        let path = work.path().join("no extension");
        export(&source, &path).unwrap();
        assert_roundtrip(&source, &open(&path).unwrap(), "WAV", true);
        let bad = work.path().join("malformed.wav");
        fs::write(&bad, b"not a wav file").unwrap();
        assert_eq!(open(&bad).err().unwrap().code(), "invalid_wav");
        let extensionless = work.path().join("malformed");
        fs::rename(bad, &extensionless).unwrap();
        assert_eq!(open(&extensionless).err().unwrap().code(), "invalid_wav");
    }

    #[test]
    fn available_exports_reopen_with_the_correct_format_and_channels() {
        let work = tempfile::tempdir().unwrap();
        let (_, source) = fixture(work.path(), 2, 48_000);
        let caps = capabilities();
        let exports = caps["export"].as_array().unwrap();
        // One extension per distinct container/codec combination.
        let aliases = [
            "adts", "aif", "caff", "ec3", "m4b", "m4r", "mkv", "mpa", "mpg4", "ogg", "snd", "wave",
            "3gp2", "3gpp",
        ];
        for ext in exports.iter().map(|value| value.as_str().unwrap()) {
            if aliases.contains(&ext) {
                continue;
            }
            let path = work.path().join(format!("-audio '$(literal)'.{ext}"));
            export(&source, &path).unwrap_or_else(|error| panic!("{ext}: {error}"));
            let decoded = open(&path).unwrap_or_else(|error| panic!("{ext}: {error}"));
            println!("round-trip: {ext}");
            let exact = matches!(
                ext,
                "aifc" | "aiff" | "alac" | "au" | "caf" | "flac" | "mka" | "w64" | "wav"
            );
            assert_roundtrip(&source, &decoded, ext, exact);
        }

        let mono = tempfile::tempdir().unwrap();
        let (_, source) = fixture(mono.path(), 1, 44_100);
        for ext in ["wav", "flac", "m4a", "mp3"] {
            if exports.iter().any(|value| value == ext) {
                let path = mono.path().join(format!("mono.{ext}"));
                export(&source, &path).unwrap();
                assert_roundtrip(
                    &source,
                    &open(&path).unwrap(),
                    ext,
                    matches!(ext, "wav" | "flac"),
                );
            }
        }
    }

    #[test]
    fn optional_ffmpeg_decodes_its_own_outputs() {
        let Some(backend) = ffmpeg() else {
            return;
        };
        let work = tempfile::tempdir().unwrap();
        let (_, source) = fixture(work.path(), 2, 48_000);
        let input = work.path().join("source.wav");
        let output = work.path().join("decoded.wav");
        source.export_wav(&input).unwrap();
        let mut checked = BTreeSet::new();
        for &(extensions, muxer, encoder) in backend.export_formats() {
            if !checked.insert(extensions) {
                continue;
            }
            let ext = extensions.split_whitespace().next().unwrap();
            let converted = work.path().join(format!("converted.{ext}"));
            ffmpeg_export(&input, &converted, muxer, encoder, source.info().channels)
                .unwrap_or_else(|error| panic!("{ext}: {error}"));
            ffmpeg_import(backend, &converted, &output)
                .unwrap_or_else(|error| panic!("{ext}: {error}"));
            println!("FFmpeg round-trip: {ext}");
            assert_roundtrip(&source, &Audio::open(&output).unwrap(), ext, false);
            fs::remove_file(&output).unwrap();
            if matches!(ext, "mp3" | "oga" | "opus")
                && af_types().contains(if ext == "mp3" { "MPG3" } else { "Oggf" })
            {
                afconvert(&converted, &output, "WAVE", "LEF32").unwrap();
                assert_roundtrip(&source, &Audio::open(&output).unwrap(), ext, false);
                fs::remove_file(&output).unwrap();
            }
        }
        if backend.encoders.contains("adpcm_ms") && backend.decoders.contains("adpcm_ms") {
            let compressed = work.path().join("compressed.wav");
            ffmpeg_export(
                &input,
                &compressed,
                "wav",
                "adpcm_ms",
                source.info().channels,
            )
            .unwrap();
            assert_roundtrip(&source, &open(&compressed).unwrap(), "ADPCM WAV", false);
        }
    }

    #[test]
    fn exports_never_replace_a_destination_or_leave_partial_files() {
        let work = tempfile::tempdir().unwrap();
        let (_, source) = fixture(work.path(), 2, 48_000);
        let path = work.path().join("existing.FLAC");
        fs::write(&path, b"existing contents").unwrap();
        assert!(matches!(
            export(&source, &path),
            Err(AudioError::DestinationExists)
        ));
        assert_eq!(fs::read(path).unwrap(), b"existing contents");

        let output = work.path().join("output.unsupported");
        assert!(matches!(
            export(&source, &output),
            Err(AudioError::Format(_))
        ));
        assert!(!output.exists());
        assert_eq!(fs::read_dir(work.path()).unwrap().count(), 2);

        if capabilities()["export"]
            .as_array()
            .unwrap()
            .iter()
            .any(|ext| ext == "flac")
        {
            let work = tempfile::tempdir().unwrap();
            let (_, source) = fixture(work.path(), 12, 48_000);
            let output = work.path().join("too-many-channels.flac");
            assert!(matches!(
                export(&source, &output),
                Err(AudioError::Format(_))
            ));
            assert_eq!(fs::read_dir(work.path()).unwrap().count(), 1);
        }
    }
}
