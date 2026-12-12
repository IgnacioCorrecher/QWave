use std::{
    num::{NonZeroU16, NonZeroU32},
    ops::Range,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use hound::{SampleFormat, WavReader};
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use serde::Serialize;

pub mod formats;
pub mod project;
pub mod skill;

pub const MAX_BUCKETS: usize = 4096;
const BLOCK_FRAMES: usize = 256;

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("QWave skill installation failed: {0}")]
    Skill(#[source] std::io::Error),
    #[error("project: {0}")]
    Project(String),
    #[error("audio format: {0}")]
    Format(String),
    #[error("could not read WAV: {0}")]
    Wav(#[from] hound::Error),
    #[error("unsupported or invalid WAV: {0}")]
    Invalid(&'static str),
    #[error("frame range must satisfy 0 <= start < end <= {0}")]
    Range(u64),
    #[error("bucket count must be between 1 and {MAX_BUCKETS}")]
    Buckets,
    #[error("paste requires matching sample rates and channel counts")]
    FormatMismatch,
    #[error("the edit is too large to fit in memory or a WAV file")]
    TooLarge,
    #[error("could not export WAV: {0}")]
    Export(#[source] hound::Error),
    #[error("export destination already exists; choose a different path")]
    DestinationExists,
    #[error("could not open an audio output device: {0}")]
    Output(#[from] rodio::DeviceSinkError),
    #[error("audio stream failed: {0}")]
    Stream(String),
}

impl AudioError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Skill(_) => "skill_install",
            Self::Project(_) => "project_error",
            Self::Format(_) => "format_error",
            Self::Wav(hound::Error::IoError(_)) => "io",
            Self::Wav(_) | Self::Invalid(_) => "invalid_wav",
            Self::Range(_) | Self::Buckets | Self::FormatMismatch | Self::TooLarge => {
                "invalid_argument"
            }
            Self::Export(_) => "io",
            Self::DestinationExists => "destination_exists",
            Self::Output(_) | Self::Stream(_) => "audio_output",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct AudioInfo {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub encoding: &'static str,
    pub frames: u64,
    pub duration_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
}

impl Peak {
    const EMPTY: Self = Self {
        min: f32::INFINITY,
        max: f32::NEG_INFINITY,
    };

    fn merge(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    fn from_samples(samples: impl IntoIterator<Item = f32>) -> Self {
        samples.into_iter().fold(Self::EMPTY, |peak, sample| {
            peak.merge(Self {
                min: sample,
                max: sample,
            })
        })
    }
}

/// Decoded interleaved audio and an index for exact min/max queries.
pub struct Audio {
    info: AudioInfo,
    samples: Arc<Vec<f32>>,
    // Each level contains consecutive channel peaks, plus a combined peak per node.
    levels: Vec<Vec<Peak>>,
    channels: NonZeroU16,
    sample_rate: NonZeroU32,
}

impl Audio {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AudioError> {
        Self::decode(WavReader::open(path)?)
    }

    fn decode(reader: WavReader<impl std::io::Read>) -> Result<Self, AudioError> {
        let spec = reader.spec();
        let channels =
            NonZeroU16::new(spec.channels).ok_or(AudioError::Invalid("zero channels"))?;
        let sample_rate =
            NonZeroU32::new(spec.sample_rate).ok_or(AudioError::Invalid("zero sample rate"))?;

        // Grow from actual decoded samples rather than trusting the header's data size.
        let mut samples = Vec::new();
        let mut reader = reader;
        let encoding = match spec.sample_format {
            SampleFormat::Int if matches!(spec.bits_per_sample, 8 | 16 | 24 | 32) => {
                let scale = (1_u64 << (spec.bits_per_sample - 1)) as f32;
                for sample in reader.samples::<i32>() {
                    samples.push(sample? as f32 / scale);
                }
                "pcm_integer"
            }
            SampleFormat::Float if spec.bits_per_sample == 32 => {
                for sample in reader.samples::<f32>() {
                    let sample = sample?;
                    if !sample.is_finite() {
                        return Err(AudioError::Invalid("non-finite sample"));
                    }
                    samples.push(sample);
                }
                "pcm_float"
            }
            _ => return Err(AudioError::Invalid("unsupported sample format")),
        };

        let frames = (samples.len() / usize::from(channels.get())) as u64;
        Ok(Self::from_samples(
            AudioInfo {
                channels: channels.get(),
                sample_rate: sample_rate.get(),
                bits_per_sample: spec.bits_per_sample,
                encoding,
                frames,
                duration_seconds: frames as f64 / f64::from(sample_rate.get()),
            },
            channels,
            sample_rate,
            samples,
        ))
    }

    fn from_samples(
        info: AudioInfo,
        channels: NonZeroU16,
        sample_rate: NonZeroU32,
        samples: Vec<f32>,
    ) -> Self {
        let count = usize::from(channels.get());
        let stride = count + 1;
        let mut base = Vec::with_capacity(samples.len().div_ceil(BLOCK_FRAMES * count) * stride);
        for block in samples.chunks(BLOCK_FRAMES * count) {
            let at = base.len();
            base.resize(at + stride, Peak::EMPTY);
            for frame in block.chunks_exact(count) {
                for (peak, &sample) in base[at..at + count].iter_mut().zip(frame) {
                    peak.min = peak.min.min(sample);
                    peak.max = peak.max.max(sample);
                }
            }
            base[at + count] = base[at..at + count]
                .iter()
                .copied()
                .fold(Peak::EMPTY, Peak::merge);
        }
        let mut levels = vec![base];
        while levels.last().is_some_and(|level| level.len() > stride) {
            let previous = &levels[levels.len() - 1];
            let mut next = Vec::with_capacity(previous.len().div_ceil(stride * 2) * stride);
            for pair in previous.chunks(stride * 2) {
                next.extend((0..stride).map(|i| {
                    pair.get(i + stride)
                        .map_or(pair[i], |&peak| pair[i].merge(peak))
                }));
            }
            levels.push(next);
        }
        Self {
            info,
            samples: Arc::new(samples),
            levels,
            channels,
            sample_rate,
        }
    }

    /// Approximate heap footprint, useful for bounding snapshot history.
    pub fn memory_bytes(&self) -> usize {
        self.samples.capacity() * size_of::<f32>()
            + self
                .levels
                .iter()
                .map(|l| l.capacity() * size_of::<Peak>())
                .sum::<usize>()
    }

    pub fn info(&self) -> AudioInfo {
        self.info
    }

    pub fn frame_range(&self, start: u64, end: Option<u64>) -> Result<Range<u64>, AudioError> {
        let end = end.unwrap_or(self.info.frames);
        if start >= end || end > self.info.frames {
            return Err(AudioError::Range(self.info.frames));
        }
        Ok(start..end)
    }

    /// Equal-width, nonempty frame buckets; each peak combines all channels.
    pub fn waveform(&self, range: Range<u64>, buckets: usize) -> Result<Vec<Peak>, AudioError> {
        self.buckets(range, buckets, usize::from(self.channels.get()))
    }

    /// Exact min/max buckets in file channel order, without mixing channels.
    pub fn waveform_channels(
        &self,
        range: Range<u64>,
        buckets: usize,
    ) -> Result<Vec<Vec<Peak>>, AudioError> {
        (0..usize::from(self.channels.get()))
            .map(|channel| self.buckets(range.clone(), buckets, channel))
            .collect()
    }

    fn buckets(
        &self,
        range: Range<u64>,
        buckets: usize,
        channel: usize,
    ) -> Result<Vec<Peak>, AudioError> {
        if !(1..=MAX_BUCKETS).contains(&buckets) {
            return Err(AudioError::Buckets);
        }
        let range = self.frame_range(range.start, Some(range.end))?;
        let frames = range.end - range.start;
        let buckets = (buckets as u64).min(frames);
        Ok((0..buckets)
            .map(|bucket| {
                let start = range.start + bucket * frames / buckets;
                let end = range.start + (bucket + 1) * frames / buckets;
                self.peak(start as usize, end as usize, channel)
            })
            .collect())
    }

    fn peak(&self, start: usize, end: usize, channel: usize) -> Peak {
        let channels = usize::from(self.channels.get());
        let stride = channels + 1;
        let edge = |from: usize, to: usize| {
            let samples = &self.samples[from * channels..to * channels];
            if channel == channels {
                Peak::from_samples(samples.iter().copied())
            } else {
                Peak::from_samples(samples.iter().skip(channel).step_by(channels).copied())
            }
        };
        let next_boundary = (start.div_ceil(BLOCK_FRAMES) * BLOCK_FRAMES).min(end);
        let mut peak = edge(start, next_boundary);
        if next_boundary == end {
            return peak;
        }

        let mut first_block = next_boundary / BLOCK_FRAMES;
        let last_block = end / BLOCK_FRAMES;
        while first_block < last_block {
            let remaining = last_block - first_block;
            let level = first_block.trailing_zeros().min(remaining.ilog2()) as usize;
            peak = peak.merge(self.levels[level][(first_block >> level) * stride + channel]);
            first_block += 1 << level;
        }
        peak.merge(edge(last_block * BLOCK_FRAMES, end))
    }

    /// Copy an aligned slice of frames, retaining all original channel samples.
    pub fn copy(&self, range: Range<u64>) -> Result<Self, AudioError> {
        let range = self.frame_range(range.start, Some(range.end))?;
        self.edited(&[self.slice(range)])
    }

    pub fn cut(&self, range: Range<u64>) -> Result<(Self, Self), AudioError> {
        Ok((self.delete(range.clone())?, self.copy(range)?))
    }

    pub fn trim(&self, range: Range<u64>) -> Result<Self, AudioError> {
        self.copy(range)
    }

    pub fn delete(&self, range: Range<u64>) -> Result<Self, AudioError> {
        let range = self.frame_range(range.start, Some(range.end))?;
        self.edited(&[
            self.slice(0..range.start),
            self.slice(range.end..self.info.frames),
        ])
    }

    /// Replace a selection, or insert at a cursor (an empty range).
    pub fn paste(&self, range: Range<u64>, clip: &Self) -> Result<Self, AudioError> {
        if range.start > range.end || range.end > self.info.frames {
            return Err(AudioError::Range(self.info.frames));
        }
        if self.channels != clip.channels || self.sample_rate != clip.sample_rate {
            return Err(AudioError::FormatMismatch);
        }
        self.edited(&[
            self.slice(0..range.start),
            &clip.samples,
            self.slice(range.end..self.info.frames),
        ])
    }

    fn slice(&self, range: Range<u64>) -> &[f32] {
        let count = usize::from(self.channels.get());
        &self.samples[range.start as usize * count..range.end as usize * count]
    }

    fn edited(&self, parts: &[&[f32]]) -> Result<Self, AudioError> {
        let len = parts
            .iter()
            .try_fold(0usize, |len, part| len.checked_add(part.len()))
            .ok_or(AudioError::TooLarge)?;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(len)
            .map_err(|_| AudioError::TooLarge)?;
        for part in parts {
            samples.extend_from_slice(part);
        }
        let frames = (len / usize::from(self.channels.get())) as u64;
        let info = AudioInfo {
            bits_per_sample: 32,
            encoding: "pcm_float",
            frames,
            duration_seconds: frames as f64 / f64::from(self.sample_rate.get()),
            ..self.info
        };
        Ok(Self::from_samples(
            info,
            self.channels,
            self.sample_rate,
            samples,
        ))
    }

    /// Write 32-bit float WAV without changing channel order or overwriting an existing file.
    pub fn export_wav(&self, path: impl AsRef<Path>) -> Result<(), AudioError> {
        let path = path.as_ref();
        if self.samples.len() > (u32::MAX as usize - 128) / size_of::<f32>() {
            return Err(AudioError::TooLarge);
        }
        let frame_bytes = self
            .info
            .channels
            .checked_mul(4)
            .ok_or(AudioError::TooLarge)?;
        self.info
            .sample_rate
            .checked_mul(u32::from(frame_bytes))
            .ok_or(AudioError::TooLarge)?;
        let directory = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(directory)
            .map_err(|err| AudioError::Export(err.into()))?;
        {
            let mut writer = hound::WavWriter::new(
                std::io::BufWriter::new(file.as_file_mut()),
                hound::WavSpec {
                    channels: self.info.channels,
                    sample_rate: self.info.sample_rate,
                    bits_per_sample: 32,
                    sample_format: SampleFormat::Float,
                },
            )
            .map_err(AudioError::Export)?;
            for &sample in self.samples.iter() {
                writer.write_sample(sample).map_err(AudioError::Export)?;
            }
            writer.finalize().map_err(AudioError::Export)?;
        }
        file.persist_noclobber(path).map_err(|err| {
            if err.error.kind() == std::io::ErrorKind::AlreadyExists {
                AudioError::DestinationExists
            } else {
                AudioError::Export(err.error.into())
            }
        })?;
        Ok(())
    }

    pub fn play(&self, range: Range<u64>) -> Result<Playback, AudioError> {
        self.play_with_loop(range, Arc::new(AtomicBool::new(false)))
    }

    /// The audio source checks the loop switch at each range boundary.
    pub fn play_with_loop(
        &self,
        range: Range<u64>,
        repeat: Arc<AtomicBool>,
    ) -> Result<Playback, AudioError> {
        let range = self.frame_range(range.start, Some(range.end))?;
        let channels = usize::from(self.channels.get());
        let error = Arc::new(Mutex::new(None));
        let stream_error = Arc::clone(&error);
        let mut device = DeviceSinkBuilder::from_default_device()?
            .with_error_callback(move |err| {
                *stream_error.lock().expect("audio error lock poisoned") = Some(err.to_string());
            })
            .open_stream()?;
        device.log_on_drop(false);
        let player = Player::connect_new(device.mixer());
        let output_channels = self.channels.min(device.config().channel_count());
        player.append(AudioSource {
            samples: Arc::clone(&self.samples),
            repeat,
            start: range.start as usize * usize::from(output_channels.get()),
            position: range.start as usize * usize::from(output_channels.get()),
            end: range.end as usize * usize::from(output_channels.get()),
            input_channels: channels,
            channels: output_channels,
            sample_rate: self.sample_rate,
            duration: Duration::from_secs_f64(
                (range.end - range.start) as f64 / f64::from(self.sample_rate.get()),
            ),
        });
        Ok(Playback {
            player,
            _device: device,
            error,
            drained_at: None,
        })
    }
}

struct AudioSource {
    samples: Arc<Vec<f32>>,
    repeat: Arc<AtomicBool>,
    start: usize,
    position: usize,
    end: usize,
    input_channels: usize,
    channels: NonZeroU16,
    sample_rate: NonZeroU32,
    duration: Duration,
}

impl Iterator for AudioSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.position == self.end {
            if !self.repeat.load(Ordering::Relaxed) {
                return None;
            }
            self.position = self.start;
        }
        let output_channels = usize::from(self.channels.get());
        let frame_start = self.position / output_channels * self.input_channels;
        let output_channel = self.position % output_channels;
        // Keep every channel audible when the device has fewer outputs. This
        // folds numbered lanes evenly, without assuming WAV speaker metadata.
        let mut sum = 0.0;
        let mut count = 0;
        for channel in (output_channel..self.input_channels).step_by(output_channels) {
            sum += self.samples[frame_start + channel].clamp(-1.0, 1.0);
            count += 1;
        }
        self.position += 1;
        Some(sum / count as f32)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.end - self.position;
        (remaining, None)
    }
}

impl Source for AudioSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> rodio::ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        (!self.repeat.load(Ordering::Relaxed)).then_some(self.duration)
    }
}

/// Owns the audio stream. Dropping this handle stops playback.
pub struct Playback {
    player: Player,
    _device: MixerDeviceSink,
    error: Arc<Mutex<Option<String>>>,
    drained_at: Option<Instant>,
}

impl Playback {
    pub fn position(&self) -> Duration {
        self.player.get_pos()
    }

    pub fn is_draining(&self) -> bool {
        self.drained_at.is_some()
    }

    pub fn is_finished(&mut self) -> Result<bool, AudioError> {
        if let Some(error) = self.error.lock().expect("audio error lock poisoned").take() {
            return Err(AudioError::Stream(error));
        }
        // The source is exhausted before the device has played the final output buffer.
        // Keep the stream alive briefly so the last buffer isn't cut off.
        Ok(self.player.empty()
            && self.drained_at.get_or_insert_with(Instant::now).elapsed()
                >= Duration::from_millis(100))
    }

    pub fn wait(&mut self) -> Result<(), AudioError> {
        while !self.is_finished()? {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn wav(
        spec: hound::WavSpec,
        write: impl FnOnce(&mut hound::WavWriter<&mut Cursor<Vec<u8>>>),
    ) -> Result<Audio, AudioError> {
        let mut bytes = Cursor::new(Vec::new());
        let mut writer = hound::WavWriter::new(&mut bytes, spec).unwrap();
        write(&mut writer);
        writer.finalize().unwrap();
        bytes.set_position(0);
        Audio::decode(WavReader::new(bytes)?)
    }

    fn stereo(frames: usize) -> Audio {
        wav(
            hound::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
            |writer| {
                for index in 0..frames {
                    writer.write_sample((index as i16).wrapping_neg()).unwrap();
                    writer.write_sample(index as i16).unwrap();
                }
            },
        )
        .unwrap()
    }

    #[test]
    fn inspects_stereo_and_combines_channels() {
        let audio = stereo(5);
        let info = audio.info();
        assert_eq!(info.channels, 2);
        assert_eq!(info.frames, 5);
        assert_eq!(info.encoding, "pcm_integer");
        assert_eq!(info.duration_seconds, 5.0 / 48_000.0);
        let peaks = audio.waveform(0..5, 2).unwrap();
        assert_eq!(peaks[0].min, -1.0 / 32768.0);
        assert_eq!(peaks[1].max, 4.0 / 32768.0);
        assert_eq!(audio.waveform(3..5, 10).unwrap().len(), 2);
    }

    #[test]
    fn indexed_peaks_match_direct_reduction_across_boundaries() {
        let audio = stereo(2913);
        for (start, end) in [(0, 2913), (0, 256), (256, 512), (67, 2700), (259, 281)] {
            let direct = Peak::from_samples(audio.samples[start * 2..end * 2].iter().copied());
            assert_eq!(audio.peak(start, end, 2), direct);
        }
    }

    #[test]
    fn indexed_per_channel_peaks_and_monitoring_keep_all_lanes() {
        let audio = wav(
            hound::WavSpec {
                channels: 4,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
            |writer| {
                for frame in 0..1_999 {
                    for channel in 0..4 {
                        writer
                            .write_sample(channel as f32 * 0.25 + frame as f32 * 0.0001)
                            .unwrap();
                    }
                }
            },
        )
        .unwrap();
        let channels = audio.waveform_channels(33..1925, 3).unwrap();
        assert_eq!(channels.len(), 4);
        for (channel, peaks) in channels.iter().enumerate() {
            for (bucket, peak) in peaks.iter().enumerate() {
                let start = 33 + bucket * 1892 / 3;
                let end = 33 + (bucket + 1) * 1892 / 3;
                let actual = Peak::from_samples(
                    audio.samples[start * 4 + channel..end * 4]
                        .iter()
                        .step_by(4)
                        .copied(),
                );
                assert_eq!(*peak, actual);
            }
        }
        let source = AudioSource {
            samples: Arc::clone(&audio.samples),
            repeat: Arc::new(AtomicBool::new(false)),
            start: 0,
            position: 0,
            end: 2,
            input_channels: 4,
            channels: NonZeroU16::new(2).unwrap(),
            sample_rate: audio.sample_rate,
            duration: Duration::ZERO,
        };
        assert_eq!(source.collect::<Vec<_>>(), [0.25, 0.50]);
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("quad.wav");
        audio.export_wav(&out).unwrap();
        let result = Audio::open(&out).unwrap();
        assert_eq!(result.samples, audio.samples);
    }

    #[test]
    fn loop_repeats_only_the_selected_frames_and_stops_at_boundary() {
        let audio = stereo(5);
        let repeat = Arc::new(AtomicBool::new(true));
        let mut source = AudioSource {
            samples: audio.samples.clone(),
            repeat: repeat.clone(),
            start: 2,
            position: 2,
            end: 6,
            input_channels: 2,
            channels: audio.channels,
            sample_rate: audio.sample_rate,
            duration: Duration::ZERO,
        };
        assert_eq!(
            source.by_ref().take(6).collect::<Vec<_>>(),
            [&audio.samples[2..6], &audio.samples[2..4]].concat()
        );
        repeat.store(false, Ordering::Relaxed);
        assert_eq!(source.collect::<Vec<_>>(), audio.samples[4..6]);
    }
    #[test]
    fn rejects_pasting_incompatible_channels_and_bounds() {
        let audio = stereo(5);
        let mono = wav(
            hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
            |writer| writer.write_sample(0_i16).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            audio.paste(0..0, &mono),
            Err(AudioError::FormatMismatch)
        ));
        assert!(matches!(
            audio.paste(6..6, &audio),
            Err(AudioError::Range(5))
        ));
        assert_eq!(audio.waveform_channels(0..1, 1).unwrap().len(), 2);
        assert_eq!(mono.waveform_channels(0..1, 1).unwrap().len(), 1);
    }
    #[test]
    fn rejects_invalid_bounds() {
        let audio = stereo(5);
        assert!(matches!(
            audio.frame_range(6, None),
            Err(AudioError::Range(5))
        ));
        assert!(matches!(audio.waveform(0..6, 2), Err(AudioError::Range(5))));
        assert!(matches!(audio.waveform(0..5, 0), Err(AudioError::Buckets)));
    }

    #[test]
    fn normalizes_supported_pcm_depths() {
        for bits in [8, 16, 24, 32] {
            let audio = wav(
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 8_000,
                    bits_per_sample: bits,
                    sample_format: SampleFormat::Int,
                },
                |writer| {
                    writer.write_sample(-(1 << (bits - 2))).unwrap();
                    writer.write_sample(1 << (bits - 2)).unwrap();
                },
            )
            .unwrap();
            assert_eq!(audio.info().bits_per_sample, bits);
            assert_eq!(
                audio.waveform(0..2, 1).unwrap(),
                [Peak {
                    min: -0.5,
                    max: 0.5
                }]
            );
        }
    }

    #[test]
    fn preserves_finite_float_peaks_and_rejects_non_finite_samples() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        };
        let audio = wav(spec, |writer| {
            writer.write_sample(-1.25_f32).unwrap();
            writer.write_sample(0.75_f32).unwrap();
        })
        .unwrap();
        assert_eq!(audio.info().encoding, "pcm_float");
        assert_eq!(
            audio.waveform(0..2, 1).unwrap(),
            [Peak {
                min: -1.25,
                max: 0.75
            }]
        );
        let invalid = wav(spec, |writer| writer.write_sample(f32::NAN).unwrap());
        assert!(matches!(
            invalid,
            Err(AudioError::Invalid("non-finite sample"))
        ));
    }
}
