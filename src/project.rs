use crate::{Audio, AudioError, AudioInfo};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{BufWriter, Read, Write},
    num::{NonZeroU16, NonZeroU32},
    ops::Range,
    path::Path,
    sync::Arc,
};

pub const PROJECT_MAGIC: &[u8; 8] = b"QWPROJ01";

#[derive(Clone)]
pub struct Lane {
    pub id: u64,
    pub name: String,
    pub audio: Arc<Audio>,
    pub selected: bool,
    pub collapsed: bool,
    pub muted: bool,
    pub solo: bool,
    /// Zero-based output channel. Mono lanes routed to a wider bus are centered.
    pub output_channel: u16,
    centered: bool,
    stereo_right: Option<u64>,
}
impl Lane {
    pub fn is_centered(&self) -> bool {
        self.centered
    }
}

#[derive(Clone)]
pub struct Project {
    sample_rate: u32,
    next_id: u64,
    bus_width: u16,
    tracks: Vec<Lane>,
}

#[derive(Serialize, Deserialize)]
struct Header {
    sample_rate: u32,
    next_id: u64,
    bus_width: u16,
    lanes: Vec<LaneHeader>,
}
#[derive(Serialize, Deserialize)]
struct LaneHeader {
    id: u64,
    name: String,
    selected: bool,
    collapsed: bool,
    #[serde(default)]
    muted: bool,
    #[serde(default)]
    solo: bool,
    frames: u64,
    output_channel: u16,
    centered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stereo_right: Option<u64>,
}

fn error(message: impl Into<String>) -> AudioError {
    AudioError::Project(message.into())
}

impl Project {
    pub fn new(rate: u32) -> Result<Self, AudioError> {
        if rate == 0 {
            return Err(error("sample rate must be nonzero"));
        }
        Ok(Self {
            sample_rate: rate,
            next_id: 1,
            bus_width: 1,
            tracks: Vec::new(),
        })
    }
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    pub fn output_channels(&self) -> u16 {
        self.bus_width
    }
    pub fn tracks(&self) -> &[Lane] {
        &self.tracks
    }

    pub fn is_stereo_start(&self, index: usize) -> bool {
        let Some([left, right, ..]) = self.tracks.get(index..) else {
            return false;
        };
        left.stereo_right == Some(right.id)
            && !left.centered
            && !right.centered
            && left.output_channel == 0
            && right.output_channel == 1
            && left.selected == right.selected
            && left.collapsed == right.collapsed
            && left.muted == right.muted
            && left.solo == right.solo
            && left.audio.info().frames == right.audio.info().frames
    }

    pub fn split_stereo(&mut self, index: usize) -> Result<(), AudioError> {
        if !self.is_stereo_start(index) {
            return Err(error("expected a stereo track"));
        }
        self.tracks[index].stereo_right = None;
        Ok(())
    }

    /// Add an empty mono lane centered on the current project bus.
    pub fn add_lane(&mut self, name: &str) -> Result<u64, AudioError> {
        let id = self.alloc_id()?;
        let audio = make_audio(Vec::new(), 1, self.sample_rate)?;
        self.tracks.push(Lane {
            id,
            name: name.to_owned(),
            audio: Arc::new(audio),
            selected: false,
            collapsed: false,
            muted: false,
            solo: false,
            output_channel: 0,
            centered: true,
            stereo_right: None,
        });
        Ok(id)
    }

    pub fn import(&mut self, name: &str, audio: &Audio) -> Result<Vec<u64>, AudioError> {
        let info = audio.info();
        let channels = usize::from(info.channels);
        let samples = &audio.samples;
        let input_frames = info.frames as usize;
        let output_frames = usize::try_from(
            (input_frames as u128 * u128::from(self.sample_rate)
                + u128::from(info.sample_rate) / 2)
                / u128::from(info.sample_rate),
        )
        .map_err(|_| AudioError::TooLarge)?;
        let mut staged = self.clone();
        staged.bus_width = staged.bus_width.max(info.channels);
        let mut added = Vec::with_capacity(channels);
        for ch in 0..channels {
            let mut mono = Vec::new();
            mono.try_reserve_exact(output_frames)
                .map_err(|_| AudioError::TooLarge)?;
            if self.sample_rate == info.sample_rate {
                for frame in 0..input_frames {
                    mono.push(samples[frame * channels + ch]);
                }
            } else {
                for i in 0..output_frames {
                    let position =
                        i as f64 * f64::from(info.sample_rate) / f64::from(self.sample_rate);
                    let left = position.floor() as usize;
                    let frac = (position - left as f64) as f32;
                    let a = samples.get(left * channels + ch).copied().unwrap_or(0.0);
                    let b = samples
                        .get((left + 1).min(input_frames.saturating_sub(1)) * channels + ch)
                        .copied()
                        .unwrap_or(a);
                    mono.push(a + (b - a) * frac);
                }
            }
            let mono_audio = make_audio(mono, 1, self.sample_rate)?;
            let id = staged.alloc_id()?;
            staged.tracks.push(Lane {
                id,
                name: if channels == 1 {
                    name.to_owned()
                } else {
                    format!("{name} {}", ch + 1)
                },
                audio: Arc::new(mono_audio),
                selected: false,
                collapsed: false,
                muted: false,
                solo: false,
                output_channel: ch as u16,
                centered: channels == 1,
                stereo_right: None,
            });
            added.push(id);
        }
        if let [_, right] = added.as_slice() {
            staged.tracks[self.tracks.len()].stereo_right = Some(*right);
        }
        *self = staged;
        Ok(added)
    }

    fn alloc_id(&mut self) -> Result<u64, AudioError> {
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| error("lane ID space exhausted"))?;
        Ok(id)
    }
    fn checked_indices(&self, ids: &[u64]) -> Result<Vec<usize>, AudioError> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let positions: std::collections::HashMap<_, _> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, l)| (l.id, i))
            .collect();
        for id in ids {
            if !seen.insert(*id) {
                continue;
            }
            out.push(
                *positions
                    .get(id)
                    .ok_or_else(|| error(format!("unknown lane ID {id}")))?,
            );
        }
        Ok(out)
    }
    pub fn remove(&mut self, ids: &[u64]) -> Result<(), AudioError> {
        let checked = self.checked_indices(ids)?;
        if checked.is_empty() {
            return Err(error("remove requires at least one target lane"));
        }
        let indices: HashSet<_> = checked.into_iter().collect();
        self.tracks = self
            .tracks
            .drain(..)
            .enumerate()
            .filter_map(|(i, t)| (!indices.contains(&i)).then_some(t))
            .collect();
        Ok(())
    }
    pub fn select(&mut self, ids: &[u64]) -> Result<(), AudioError> {
        self.checked_indices(ids)?;
        let selected: HashSet<_> = ids.iter().copied().collect();
        for lane in &mut self.tracks {
            lane.selected = selected.contains(&lane.id);
        }
        Ok(())
    }
    pub fn collapse(&mut self, ids: &[u64], value: bool) -> Result<(), AudioError> {
        for i in self.checked_indices(ids)? {
            self.tracks[i].collapsed = value;
        }
        Ok(())
    }
    pub fn set_monitor(
        &mut self,
        ids: &[u64],
        solo: bool,
        enabled: bool,
    ) -> Result<(), AudioError> {
        let indices = self.checked_indices(ids)?;
        if indices.is_empty() {
            return Err(error("choose at least one lane"));
        }
        for i in indices {
            let lane = &mut self.tracks[i];
            if solo {
                lane.solo = enabled;
            } else {
                lane.muted = enabled;
            }
        }
        Ok(())
    }

    pub fn edit(&mut self, ids: &[u64], op: &str, range: Range<u64>) -> Result<(), AudioError> {
        if !matches!(
            op,
            "trim"
                | "delete"
                | "silence"
                | "fade-in"
                | "fade-out"
                | "normalize"
                | "gain-up"
                | "gain-down"
        ) {
            return Err(error(format!("unknown edit operation: {op}")));
        }
        let indices = self.checked_indices(ids)?;
        if indices.is_empty() {
            return Err(error("edit requires at least one target lane"));
        }
        let timeline = self
            .tracks
            .iter()
            .map(|t| t.audio.info().frames)
            .max()
            .unwrap_or(0);
        if range.start >= range.end || range.end > timeline {
            return Err(AudioError::Range(timeline));
        }
        // Use one gain for the whole group to preserve stereo balance.
        let gain = match op {
            "gain-down" => 10f64.powf(-3. / 20.),
            "gain-up" => 10f64.powf(3. / 20.),
            "normalize" => {
                let peak = indices
                    .iter()
                    .flat_map(|&i| {
                        let samples = &self.tracks[i].audio.samples;
                        &samples[(range.start as usize).min(samples.len())
                            ..(range.end as usize).min(samples.len())]
                    })
                    .fold(0f32, |peak, s| peak.max(s.abs()));
                if peak == 0. {
                    return Ok(());
                }
                10f64.powf(-1. / 20.) / f64::from(peak)
            }
            _ => 1.,
        };
        let mut updated = Vec::new();
        updated
            .try_reserve_exact(indices.len())
            .map_err(|_| AudioError::TooLarge)?;
        for &i in &indices {
            let audio = &self.tracks[i].audio;
            let frames = audio.info().frames;
            let start = range.start.min(frames);
            let end = range.end.min(frames);
            let edited = match op {
                "trim" => {
                    if start < end {
                        Arc::new(audio.copy(start..end)?)
                    } else {
                        Arc::new(make_audio(
                            Vec::new(),
                            audio.info().channels,
                            audio.info().sample_rate,
                        )?)
                    }
                }
                "delete" => {
                    if start < end {
                        Arc::new(audio.delete(start..end)?)
                    } else {
                        Arc::clone(audio)
                    }
                }
                _ => {
                    if start < end {
                        let mut samples = audio.samples.as_ref().clone();
                        let span = (range.end - range.start - 1).max(1) as f64;
                        for (offset, sample) in
                            samples[start as usize..end as usize].iter_mut().enumerate()
                        {
                            let factor = match op {
                                "silence" => 0.,
                                "fade-in" => offset as f64 / span,
                                "fade-out" => 1. - offset as f64 / span,
                                _ => gain,
                            };
                            *sample = (f64::from(*sample) * factor) as f32;
                        }
                        Arc::new(make_audio(samples, 1, self.sample_rate)?)
                    } else {
                        Arc::clone(audio)
                    }
                }
            };
            updated.push(edited);
        }
        for (i, audio) in indices.into_iter().zip(updated) {
            self.tracks[i].audio = audio;
        }
        Ok(())
    }
    pub fn copy(&self, ids: &[u64], range: Range<u64>) -> Result<Project, AudioError> {
        let indices = self.checked_indices(ids)?;
        if indices.is_empty() {
            return Err(error("copy requires at least one target lane"));
        }
        let mut out = Project::new(self.sample_rate)?;
        out.bus_width = self.bus_width;
        let timeline = self
            .tracks
            .iter()
            .map(|t| t.audio.info().frames)
            .max()
            .unwrap_or(0);
        if range.start >= range.end || range.end > timeline {
            return Err(AudioError::Range(timeline));
        }
        for i in indices {
            let source = &self.tracks[i];
            let frames = source.audio.info().frames;
            let count =
                usize::try_from(range.end - range.start).map_err(|_| AudioError::TooLarge)?;
            let mut samples = Vec::new();
            samples
                .try_reserve_exact(count)
                .map_err(|_| AudioError::TooLarge)?;
            samples.resize(count, 0.0);
            let start = range.start.min(frames);
            let end = range.end.min(frames);
            if start < end {
                samples[(start - range.start) as usize..(end - range.start) as usize]
                    .copy_from_slice(&source.audio.samples[start as usize..end as usize]);
            }
            let id = out.alloc_id()?;
            out.tracks.push(Lane {
                id,
                name: source.name.clone(),
                audio: Arc::new(make_audio(samples, 1, self.sample_rate)?),
                selected: source.selected,
                collapsed: source.collapsed,
                muted: false,
                solo: false,
                output_channel: source.output_channel,
                centered: source.centered,
                stereo_right: None,
            });
        }
        Ok(out)
    }
    pub fn paste(
        &mut self,
        ids: &[u64],
        range: Range<u64>,
        clip: &Project,
    ) -> Result<(), AudioError> {
        let indices = self.checked_indices(ids)?;
        if range.start > range.end {
            return Err(error("invalid paste range"));
        }
        if indices.is_empty() {
            return Err(error("paste requires at least one target lane"));
        }
        let timeline = self
            .tracks
            .iter()
            .map(|t| t.audio.info().frames)
            .max()
            .unwrap_or(0);
        if range.end > timeline {
            return Err(AudioError::Range(timeline));
        }
        if indices.len() != clip.tracks.len() {
            return Err(error("paste requires one clip lane per target"));
        }
        if clip.sample_rate != self.sample_rate {
            return Err(AudioError::FormatMismatch);
        }
        let updated: Vec<_> = indices
            .iter()
            .zip(&clip.tracks)
            .map(|(&i, c)| {
                let lane = &self.tracks[i];
                if c.audio.info().sample_rate != lane.audio.info().sample_rate {
                    return Err(AudioError::FormatMismatch);
                }
                let old = &lane.audio.samples;
                let start = usize::try_from(range.start).map_err(|_| AudioError::TooLarge)?;
                let end = usize::try_from(range.end).map_err(|_| AudioError::TooLarge)?;
                let old_frames = lane.audio.info().frames as usize;
                let clip_samples = &c.audio.samples;
                let prefix = start.min(old_frames);
                let suffix = end.min(old_frames);
                let len = start
                    .checked_add(clip_samples.len())
                    .and_then(|v| v.checked_add(old_frames.saturating_sub(suffix)))
                    .ok_or(AudioError::TooLarge)?;
                let mut samples = Vec::new();
                samples
                    .try_reserve_exact(len)
                    .map_err(|_| AudioError::TooLarge)?;
                samples.extend_from_slice(&old[..prefix]);
                samples.resize(start, 0.0);
                samples.extend_from_slice(clip_samples);
                samples.extend_from_slice(&old[suffix..]);
                make_audio(
                    samples,
                    lane.audio.info().channels,
                    lane.audio.info().sample_rate,
                )
            })
            .collect::<Result<_, _>>()?;
        for (i, a) in indices.into_iter().zip(updated) {
            self.tracks[i].audio = Arc::new(a);
        }
        Ok(())
    }
    pub fn mix(&self) -> Result<Audio, AudioError> {
        let frames = self
            .tracks
            .iter()
            .map(|t| t.audio.info().frames)
            .max()
            .unwrap_or(0) as usize;
        let width = usize::from(self.bus_width);
        let count = frames.checked_mul(width).ok_or(AudioError::TooLarge)?;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(count)
            .map_err(|_| AudioError::TooLarge)?;
        samples.resize(count, 0.0f32);
        let solo = self.tracks.iter().any(|lane| lane.solo);
        for lane in self
            .tracks
            .iter()
            .filter(|lane| !lane.muted && (!solo || lane.solo))
        {
            let channels = usize::from(lane.audio.info.channels);
            for frame in 0..lane.audio.info.frames as usize {
                for ch in 0..channels {
                    let value = lane.audio.samples[frame * channels + ch];
                    let target = if lane.centered && channels == 1 && width > 1 {
                        0..width
                    } else {
                        let c = usize::from(lane.output_channel) + ch;
                        c..c + 1
                    };
                    for outch in target {
                        let contribution = if lane.centered && channels == 1 && width > 1 {
                            value / (width as f32).sqrt()
                        } else {
                            value
                        };
                        let slot = &mut samples[frame * width + outch];
                        *slot += contribution;
                        if !slot.is_finite() {
                            return Err(error("non-finite mixed sample"));
                        }
                    }
                }
            }
        }
        make_audio(samples, self.bus_width, self.sample_rate)
    }

    pub fn save_new(&self, path: &Path) -> Result<(), AudioError> {
        self.persist(path, true)
    }
    pub fn save(&self, path: &Path) -> Result<(), AudioError> {
        self.persist(path, false)
    }
    fn persist(&self, path: &Path, noclobber: bool) -> Result<(), AudioError> {
        if !noclobber && path.exists() {
            validate_existing(path)?;
        }
        let directory = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp =
            tempfile::NamedTempFile::new_in(directory).map_err(|e| error(e.to_string()))?;
        let mut lanes = Vec::new();
        let mut payloads = Vec::new();
        for lane in &self.tracks {
            let samples = lane.audio.samples.as_slice();
            lanes.push(LaneHeader {
                id: lane.id,
                name: lane.name.clone(),
                selected: lane.selected,
                collapsed: lane.collapsed,
                muted: lane.muted,
                solo: lane.solo,
                frames: samples.len() as u64,
                output_channel: lane.output_channel,
                centered: lane.centered,
                stereo_right: lane.stereo_right,
            });
            payloads.push(samples);
        }
        let header = serde_json::to_vec(&Header {
            sample_rate: self.sample_rate,
            next_id: self.next_id,
            bus_width: self.bus_width,
            lanes,
        })
        .map_err(|e| error(e.to_string()))?;
        temp.write_all(PROJECT_MAGIC)
            .and_then(|_| temp.write_all(&(header.len() as u64).to_le_bytes()))
            .and_then(|_| temp.write_all(&header))
            .map_err(|e| error(e.to_string()))?;
        let mut writer = BufWriter::new(temp.as_file_mut());
        let mut block = Vec::with_capacity(16 * 1024);
        for samples in payloads {
            for chunk in samples.chunks(4096) {
                block.clear();
                for sample in chunk {
                    block.extend_from_slice(&sample.to_le_bytes());
                }
                writer.write_all(&block).map_err(|e| error(e.to_string()))?;
            }
        }
        writer.flush().map_err(|e| error(e.to_string()))?;
        drop(writer);
        temp.as_file_mut()
            .sync_all()
            .map_err(|e| error(e.to_string()))?;
        if noclobber {
            temp.persist_noclobber(path).map_err(|e| {
                if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                    AudioError::DestinationExists
                } else {
                    error(e.error.to_string())
                }
            })?;
        } else {
            temp.persist(path).map_err(|e| error(e.error.to_string()))?;
        }
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self, AudioError> {
        let mut file = std::fs::File::open(path).map_err(|e| error(e.to_string()))?;
        let mut magic = [0; 8];
        file.read_exact(&mut magic)
            .map_err(|e| error(e.to_string()))?;
        if &magic != PROJECT_MAGIC {
            return Err(error("invalid project signature"));
        }
        let mut len = [0; 8];
        file.read_exact(&mut len)
            .map_err(|e| error(e.to_string()))?;
        let file_len = file.metadata().map_err(|e| error(e.to_string()))?.len();
        let declared = u64::from_le_bytes(len);
        if declared > file_len.saturating_sub(16) {
            return Err(error("truncated project header"));
        }
        let len = usize::try_from(declared).map_err(|_| error("project header too large"))?;
        let mut data = Vec::new();
        data.try_reserve_exact(len)
            .map_err(|_| error("project header too large"))?;
        data.resize(len, 0);
        file.read_exact(&mut data)
            .map_err(|e| error(e.to_string()))?;
        let header: Header = serde_json::from_slice(&data).map_err(|e| error(e.to_string()))?;
        if header.sample_rate == 0 || header.bus_width == 0 {
            return Err(error("sample rate must be nonzero"));
        }
        let declared_payload = header.lanes.iter().try_fold(0u64, |sum, lane| {
            let bytes = lane
                .frames
                .checked_mul(4)
                .ok_or_else(|| error("lane too large"))?;
            sum.checked_add(bytes)
                .ok_or_else(|| error("project payload too large"))
        })?;
        let actual_payload = file_len
            .checked_sub(16 + declared)
            .ok_or_else(|| error("invalid project length"))?;
        if declared_payload != actual_payload {
            return Err(error("project payload length mismatch"));
        }
        let mut expected = file_len
            .checked_sub(16 + declared)
            .ok_or_else(|| error("invalid project length"))?;
        let mut tracks = Vec::new();
        let mut ids = HashSet::new();
        for lane in header.lanes {
            if lane.id == 0 || !ids.insert(lane.id) {
                return Err(error("duplicate or invalid lane ID"));
            }
            let count_u64 = lane
                .frames
                .checked_mul(4)
                .ok_or_else(|| error("lane too large"))?;
            if count_u64 > expected {
                return Err(error("truncated lane payload"));
            }
            expected -= count_u64;
            let count = usize::try_from(count_u64).map_err(|_| error("lane too large"))?;
            let mut bytes = Vec::new();
            bytes
                .try_reserve_exact(count)
                .map_err(|_| error("lane too large"))?;
            bytes.resize(count, 0);
            file.read_exact(&mut bytes)
                .map_err(|e| error(e.to_string()))?;
            let (words, remainder) = bytes.as_chunks::<4>();
            if !remainder.is_empty() {
                return Err(error("unaligned lane payload"));
            }
            let samples: Vec<f32> = words.iter().map(|word| f32::from_le_bytes(*word)).collect();
            if samples.iter().any(|s| !s.is_finite()) {
                return Err(error("non-finite lane sample"));
            }
            if lane.output_channel >= header.bus_width {
                return Err(error("lane output channel outside bus"));
            }
            tracks.push(Lane {
                id: lane.id,
                name: lane.name,
                selected: lane.selected,
                collapsed: lane.collapsed,
                muted: lane.muted,
                solo: lane.solo,
                audio: Arc::new(make_audio(samples, 1, header.sample_rate)?),
                output_channel: lane.output_channel,
                centered: lane.centered,
                stereo_right: lane.stereo_right,
            });
        }
        if expected != 0 {
            return Err(error("trailing project data"));
        }
        let next_id = header
            .next_id
            .max(ids.iter().copied().max().unwrap_or(0).saturating_add(1));
        let mut project = Self {
            sample_rate: header.sample_rate,
            next_id,
            bus_width: header.bus_width,
            tracks,
        };
        // Channel-level CLI changes can leave a pair with independent controls.
        for i in 0..project.tracks.len() {
            if !project.is_stereo_start(i) {
                project.tracks[i].stereo_right = None;
            }
        }
        Ok(project)
    }
}

fn validate_existing(path: &Path) -> Result<(), AudioError> {
    let mut file = std::fs::File::open(path).map_err(|e| error(e.to_string()))?;
    let file_len = file.metadata().map_err(|e| error(e.to_string()))?.len();
    if file_len < 16 {
        return Err(error("invalid project length"));
    }
    let mut magic = [0; 8];
    file.read_exact(&mut magic)
        .map_err(|e| error(e.to_string()))?;
    if &magic != PROJECT_MAGIC {
        return Err(error("invalid project signature"));
    }
    let mut raw = [0; 8];
    file.read_exact(&mut raw)
        .map_err(|e| error(e.to_string()))?;
    let declared = u64::from_le_bytes(raw);
    if declared > file_len - 16 {
        return Err(error("truncated project header"));
    }
    let len = usize::try_from(declared).map_err(|_| error("project header too large"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| error("project header too large"))?;
    bytes.resize(len, 0);
    file.read_exact(&mut bytes)
        .map_err(|e| error(e.to_string()))?;
    let header: Header = serde_json::from_slice(&bytes).map_err(|e| error(e.to_string()))?;
    if header.sample_rate == 0 || header.bus_width == 0 {
        return Err(error("invalid project routing metadata"));
    }
    let payload = header.lanes.iter().try_fold(0u64, |sum, lane| {
        sum.checked_add(
            lane.frames
                .checked_mul(4)
                .ok_or_else(|| error("lane too large"))?,
        )
        .ok_or_else(|| error("project payload too large"))
    })?;
    if payload != file_len - 16 - declared {
        return Err(error("project payload length mismatch"));
    }
    Ok(())
}

fn make_audio(samples: Vec<f32>, channels: u16, rate: u32) -> Result<Audio, AudioError> {
    let channels = NonZeroU16::new(channels).ok_or_else(|| error("zero output channels"))?;
    let sample_rate = NonZeroU32::new(rate).ok_or_else(|| error("sample rate must be nonzero"))?;
    if !samples.len().is_multiple_of(usize::from(channels.get())) {
        return Err(error("unaligned audio samples"));
    }
    if samples.iter().any(|s| !s.is_finite()) {
        return Err(error("non-finite sample"));
    }
    let frames = (samples.len() / usize::from(channels.get())) as u64;
    Ok(Audio::from_samples(
        AudioInfo {
            channels: channels.get(),
            sample_rate: rate,
            bits_per_sample: 32,
            encoding: "pcm_float",
            frames,
            duration_seconds: frames as f64 / f64::from(rate),
        },
        channels,
        sample_rate,
        samples,
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn processing_keeps_shared_time_and_balance() {
        let mut project = Project::new(48000).unwrap();
        let ids = project
            .import(
                "pair",
                &make_audio(vec![1., 0.5, 1., 0.5, 1., 0.5, 1., 0.5], 2, 48000).unwrap(),
            )
            .unwrap();
        project.edit(&ids, "normalize", 1..4).unwrap();
        let peak = 10f32.powf(-0.05);
        assert!((project.tracks[0].audio.samples[1] - peak).abs() < 1e-6);
        assert!((project.tracks[1].audio.samples[1] - peak / 2.).abs() < 1e-6);
        project.edit(&ids[1..], "delete", 3..4).unwrap();
        project.edit(&ids, "fade-in", 1..4).unwrap();
        assert_eq!(project.tracks[0].audio.samples[0], 1.);
        assert_eq!(project.tracks[0].audio.samples[1], 0.);
        assert!((project.tracks[1].audio.samples[2] - peak / 4.).abs() < 1e-6);
        project.edit(&ids, "fade-out", 0..4).unwrap();
        assert_eq!(project.tracks[0].audio.samples[3], 0.);
    }
    #[test]
    fn monitor_state_round_trips_and_mute_wins() {
        let mut project = Project::new(48000).unwrap();
        let ids = project
            .import("pair", &make_audio(vec![1., 0.5], 2, 48000).unwrap())
            .unwrap();
        project.set_monitor(&ids[..1], true, true).unwrap();
        assert_eq!(&**project.mix().unwrap().samples, &[1., 0.]);
        project.set_monitor(&ids[..1], false, true).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.qwave");
        project.save_new(&path).unwrap();
        let mut loaded = Project::load(&path).unwrap();
        assert_eq!(&**loaded.mix().unwrap().samples, &[0., 0.]);
        loaded.set_monitor(&ids, true, false).unwrap();
        assert_eq!(&**loaded.mix().unwrap().samples, &[0., 0.5]);
    }
    fn stereo() -> Audio {
        let f = tempfile::NamedTempFile::new().unwrap();
        let mut w = hound::WavWriter::new(
            f.reopen().unwrap(),
            hound::WavSpec {
                channels: 2,
                sample_rate: 8_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for (a, b) in [(0.1, 0.2), (0.3, 0.4), (0.5, 0.6)] {
            w.write_sample(a).unwrap();
            w.write_sample(b).unwrap();
        }
        w.finalize().unwrap();
        Audio::open(f.path()).unwrap()
    }
    fn stereo_frames(frames: usize) -> Audio {
        let f = tempfile::NamedTempFile::new().unwrap();
        let mut w = hound::WavWriter::new(
            f.reopen().unwrap(),
            hound::WavSpec {
                channels: 2,
                sample_rate: 8_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for i in 0..frames {
            w.write_sample(i as f32 + 1.0).unwrap();
            w.write_sample(-(i as f32 + 1.0)).unwrap();
        }
        w.finalize().unwrap();
        Audio::open(f.path()).unwrap()
    }
    #[test]
    fn import_preserves_routes_and_lanes_are_independent() {
        let mut p = Project::new(8_000).unwrap();
        let ids = p.import("stereo", &stereo()).unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(p.tracks()[0].name, "stereo 1");
        assert_eq!(p.tracks()[1].name, "stereo 2");
        assert_eq!(p.tracks()[0].audio.waveform(0..3, 1).unwrap()[0].max, 0.5);
        p.edit(&[ids[0]], "silence", 1..2).unwrap();
        let edited = p.tracks()[0].audio.waveform(0..3, 1).unwrap()[0];
        assert_eq!(edited.min, 0.0);
        assert_eq!(edited.max, 0.5);
        assert_eq!(p.tracks()[1].audio.waveform(0..3, 1).unwrap()[0].min, 0.2);
    }
    #[test]
    fn stereo_mix_preserves_left_and_right_routing() {
        let mut p = Project::new(8_000).unwrap();
        p.import("first", &stereo()).unwrap();
        p.import("second", &stereo()).unwrap();
        let mix = p.mix().unwrap();
        assert_eq!(mix.info().channels, 2);
        assert_eq!(mix.samples.as_slice(), &[0.2, 0.4, 0.6, 0.8, 1.0, 1.2]);
        let single = {
            let mut q = Project::new(8_000).unwrap();
            q.import("one", &stereo()).unwrap();
            q.mix().unwrap()
        };
        assert_eq!(single.samples.as_slice(), &[0.1, 0.2, 0.3, 0.4, 0.5, 0.6]);
    }
    #[test]
    fn group_edits_and_validation() {
        let mut p = Project::new(8_000).unwrap();
        let ids = p.import("s", &stereo()).unwrap();
        p.edit(&ids, "delete", 1..2).unwrap();
        assert_eq!(p.tracks()[0].audio.info().frames, 2);
        assert!(p.edit(&[999], "trim", 0..1).is_err());
        assert!(p.edit(&ids, "wat", 0..1).is_err());
        assert!(p.edit(&[], "trim", 0..1).is_err());
        assert!(p.copy(&[], 0..1).is_err());
    }
    #[test]
    fn unequal_lane_groups_use_shared_timeline_for_edit_copy_and_paste() {
        let mut p = Project::new(8_000).unwrap();
        let long = p.import("long", &stereo_frames(10)).unwrap();
        let short = p.import("short", &stereo_frames(3)).unwrap();
        let group = [long[0], short[0]];
        p.edit(&group, "silence", 2..6).unwrap();
        assert_eq!(p.tracks()[0].audio.info().frames, 10);
        assert_eq!(p.tracks()[2].audio.info().frames, 3);
        assert_eq!(p.tracks()[2].audio.samples.as_slice(), &[1.0, 2.0, 0.0]);
        let copied = p.copy(&group, 2..6).unwrap();
        assert_eq!(copied.tracks()[0].audio.info().frames, 4);
        assert_eq!(
            copied.tracks()[1].audio.samples.as_slice(),
            &[0.0, 0.0, 0.0, 0.0]
        );
        let clip = p.copy(&[long[0]], 7..9).unwrap();
        p.paste(&[short[0]], 5..5, &clip).unwrap();
        assert_eq!(
            p.tracks()[2].audio.samples.as_slice(),
            &[1.0, 2.0, 0.0, 0.0, 0.0, 8.0, 9.0]
        );
        let before = p.tracks()[0].audio.info().frames;
        assert!(p.edit(&group, "delete", 0..11).is_err());
        assert_eq!(p.tracks()[0].audio.info().frames, before);
    }
    #[test]
    fn saves_loads_and_new_save_never_overwrites() {
        let mut p = Project::new(8_000).unwrap();
        let ids = p.import("s", &stereo()).unwrap();
        p.select(&ids[..1]).unwrap();
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("p.qwave");
        p.save_new(&path).unwrap();
        assert!(matches!(
            p.save_new(&path),
            Err(AudioError::DestinationExists)
        ));
        let loaded = Project::load(&path).unwrap();
        assert_eq!(loaded.tracks().len(), 2);
        assert!(loaded.tracks()[0].selected);
        assert_eq!(loaded.mix().unwrap().info().frames, 3);
    }
    #[test]
    fn handles_rate_conversion_and_invalid_projects() {
        let mut p = Project::new(4_000).unwrap();
        p.import("s", &stereo()).unwrap();
        assert_eq!(p.tracks()[0].audio.info().frames, 2);
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("bad");
        std::fs::write(&path, b"bad").unwrap();
        assert!(Project::load(&path).is_err());
    }
    #[test]
    fn add_lane_is_empty_centered_and_uses_project_rate() {
        let mut p = Project::new(44_100).unwrap();
        let id = p.add_lane("recording").unwrap();
        let lane = &p.tracks()[0];
        assert_eq!(lane.id, id);
        assert_eq!(lane.name, "recording");
        assert_eq!(lane.audio.info().sample_rate, 44_100);
        assert_eq!(lane.audio.info().channels, 1);
        assert_eq!(lane.audio.info().frames, 0);
        assert!(lane.is_centered());
        assert_eq!(p.output_channels(), 1);
    }
}
