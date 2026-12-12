use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    io::Read,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    App, AppContext, Bounds, Context, FocusHandle, KeyBinding, ListAlignment, ListState, Menu,
    MenuItem, PathPromptOptions, Pixels, PromptLevel, Task, TitlebarOptions, Window,
    WindowAppearance, WindowBounds, WindowOptions, actions, px, size,
};
use qwave::{Audio, Peak, formats, project::Project};

const BUCKETS: usize = 1_536;
const HISTORY_LIMIT: usize = 24;
#[path = "qwave_app/view.rs"]
mod view;

actions!(
    qwave,
    [
        ShowTour,
        InstallAgentSkill,
        OpenWav,
        ImportAudio,
        SaveProject,
        NewProject,
        AddLane,
        SelectAllLanes,
        SilenceSelection,
        ExportWav,
        ExportSelection,
        FocusSelection,
        FitTimeline,
        Rewind,
        ClearSelection,
        FadeIn,
        FadeOut,
        Normalize,
        GainDown,
        GainUp,
        TogglePlayback,
        ToggleLoop,
        CloseWindow,
        Quit,
        Cut,
        Copy,
        Paste,
        DeleteSelection,
        TrimSelection,
        SelectAll,
        Undo,
        Redo
    ]
);

struct Waveform {
    range: Range<u64>,
    peaks: Vec<Vec<Peak>>,
}

fn project_peaks(project: &Project, range: Range<u64>) -> Result<Waveform, qwave::AudioError> {
    let mut peaks = Vec::with_capacity(project.tracks().len());
    let span = range.end.saturating_sub(range.start);
    for lane in project.tracks() {
        let end = range.end.min(lane.audio.info().frames);
        if range.start >= end || span == 0 {
            peaks.push(Vec::new());
            continue;
        }
        let total_buckets = BUCKETS.min(span as usize);
        let count = ((total_buckets as u128 * u128::from(end - range.start) / u128::from(span))
            as usize)
            .max(1);
        let mut lane_peaks = lane
            .audio
            .waveform_channels(range.start..end, count)?
            .remove(0);
        if end < range.end {
            lane_peaks.resize(total_buckets, Peak { min: 0., max: 0. });
        }
        peaks.push(lane_peaks);
    }
    Ok(Waveform { range, peaks })
}

struct Snapshot {
    audio: Arc<Audio>,
    visible: Rc<Waveform>,
    overview: Rc<Vec<Peak>>,
    selection: Option<Range<u64>>,
    cursor: u64,
}

struct Track {
    path: PathBuf,
    name: String,
    requested: Range<u64>,
    state: Snapshot,
}

impl std::ops::Deref for Track {
    type Target = Snapshot;

    fn deref(&self) -> &Snapshot {
        &self.state
    }
}

impl std::ops::DerefMut for Track {
    fn deref_mut(&mut self) -> &mut Snapshot {
        &mut self.state
    }
}

#[derive(Clone, Copy)]
enum Change {
    Cut,
    Copy,
    Paste,
    Delete,
    Trim,
    Silence,
    Effect(&'static str),
}

// View indices only: waveform peaks, edits and the mixer use project order.
struct LaneList {
    indices: Vec<usize>,
    state: ListState,
}

impl LaneList {
    fn new() -> Self {
        Self {
            indices: Vec::new(),
            state: ListState::new(0, ListAlignment::Top, px(100.)),
        }
    }

    fn reset(&mut self, project: &Project, minimized: bool) {
        self.indices = project
            .tracks()
            .iter()
            .enumerate()
            .filter_map(|(i, lane)| {
                (lane.collapsed == minimized && (i == 0 || !project.is_stereo_start(i - 1)))
                    .then_some(i)
            })
            .collect();
        self.state
            .reset_with_uniform_height(self.indices.len(), px(view::row_height(minimized)));
    }

    fn move_to(&mut self, dest: &mut Self, track_index: usize) {
        let from = self
            .indices
            .binary_search(&track_index)
            .expect("lane in source list");
        self.indices.remove(from);
        self.state.splice(from..from + 1, 0);
        let to = dest.indices.partition_point(|i| *i < track_index);
        dest.indices.insert(to, track_index);
        dest.state.splice(to..to, 1);
        // The destination may be offscreen or have no previous layout yet.
        dest.state.scroll_to(gpui::ListOffset {
            item_ix: to,
            offset_in_item: px(0.),
        });
    }
}

struct Editor {
    tour: Option<view::TourStep>,
    focus: FocusHandle,
    timing: Rc<Cell<Option<Instant>>>,
    timing_rows: Rc<Cell<usize>>,
    project: Option<Project>,
    expanded: LaneList,
    lane_height: f32,
    minimized: LaneList,
    project_path: Option<PathBuf>,
    source_path: Option<PathBuf>,
    project_dirty: bool,
    project_undo: Vec<Project>,
    project_redo: Vec<Project>,
    project_clipboard: Option<Project>,
    track: Option<Track>,
    chart_bounds: Rc<Cell<Bounds<Pixels>>>,
    wave_cache: RefCell<HashMap<u64, Rc<RefCell<view::WaveCache>>>>,
    drag_anchor: Option<u64>,
    position: Option<u64>,
    loading: bool,
    editing: bool,
    exporting: bool,
    confirming: bool,
    notice: Option<String>,
    playing: bool,
    repeat: Arc<std::sync::atomic::AtomicBool>,
    error: Option<String>,
    load_task: Option<Task<()>>,
    edit_task: Option<Task<()>>,
    peaks_task: Option<Task<()>>,
    play_task: Option<Task<()>>,
}

impl Editor {
    fn new(focus: FocusHandle) -> Self {
        Self {
            tour: None,
            focus,
            timing: Rc::new(Cell::new(None)),
            timing_rows: Rc::new(Cell::new(0)),
            project: None,
            expanded: LaneList::new(),
            lane_height: view::row_height(false),
            minimized: LaneList::new(),
            project_path: None,
            source_path: None,
            project_dirty: false,
            project_undo: Vec::new(),
            project_redo: Vec::new(),
            project_clipboard: None,
            track: None,
            chart_bounds: Rc::default(),
            wave_cache: RefCell::default(),
            drag_anchor: None,
            position: None,
            loading: false,
            editing: false,
            exporting: false,
            confirming: false,
            notice: None,
            playing: false,
            repeat: Arc::default(),
            error: None,
            load_task: None,
            edit_task: None,
            peaks_task: None,
            play_task: None,
        }
    }

    fn is_busy(&self) -> bool {
        self.loading || self.editing || self.exporting || self.confirming
    }

    fn install_agent_skill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.confirming = true;
        let job = cx
            .background_executor()
            .spawn(async { qwave::skill::install() });
        cx.spawn_in(window, async move |editor, cx| {
            let result = job.await;
            let _ = editor.update_in(cx, |editor, window, cx| {
                editor.confirming = false;
                let (level, title, detail) = match result {
                    Ok(paths) => {
                        let locations = paths.iter().map(|p| p.display().to_string())
                            .collect::<Vec<_>>().join("\n");
                        let message = format!(
                            "Start a new chat with your agent and try:\n\n\
                             “Use QWave to fade in the first second of my recording and save a new WAV.”\n\n\
                             Installed in:\n{locations}"
                        );
                        (PromptLevel::Info, "QWave agent skill installed", message)
                    }
                    Err(err) => (PromptLevel::Warning, "Couldn’t install the QWave agent skill", err.to_string()),
                };
                drop(window.prompt(level, title, Some(&detail), &["OK"], cx));
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn file_actions(&self, root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::prelude::*;

        if self.is_busy() {
            return root;
        }
        root.on_action(
            cx.listener(|editor, _: &NewProject, window, cx| editor.new_project(window, cx)),
        )
        .on_action(cx.listener(|editor, _: &OpenWav, window, cx| editor.choose_file(window, cx)))
        .on_action(cx.listener(|editor, _: &ImportAudio, _, cx| editor.import_audio(cx)))
        .on_action(cx.listener(|editor, _: &AddLane, _, cx| editor.add_lane(cx)))
        .on_action(cx.listener(|editor, _: &CloseWindow, window, cx| editor.close(window, cx)))
        .when(self.project.is_some(), |root| {
            root.on_action(cx.listener(|editor, _: &SaveProject, _, cx| editor.save_project(cx)))
        })
        .when(self.track.is_some(), |root| {
            root.on_action(cx.listener(|editor, _: &ExportWav, _, cx| editor.export(false, cx)))
        })
    }

    fn is_modified(&self) -> bool {
        self.project_dirty
    }

    fn selected_count(&self) -> usize {
        self.project.as_ref().map_or(0, |project| {
            self.expanded
                .indices
                .iter()
                .chain(&self.minimized.indices)
                .filter(|&&i| project.tracks()[i].selected)
                .count()
        })
    }

    fn can_paste(&self) -> bool {
        let selected = self.project.as_ref().map_or(0, |p| {
            p.tracks().iter().filter(|lane| lane.selected).count()
        });
        selected > 0
            && self.project_clipboard.as_ref().is_some_and(|clip| {
                clip.tracks().len() == selected
                    && self
                        .project
                        .as_ref()
                        .is_some_and(|project| project.sample_rate() == clip.sample_rate())
            })
    }

    fn can_undo(&self) -> bool {
        !self.project_undo.is_empty()
    }
    fn can_redo(&self) -> bool {
        !self.project_redo.is_empty()
    }

    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(window, cx, |editor, _, cx| {
            match Project::new(48_000) {
                Ok(project) => {
                    editor.stop();
                    editor.track = None;
                    editor.project_path = None;
                    editor.source_path = None;
                    editor.project_dirty = false;
                    editor.project_undo.clear();
                    editor.project_redo.clear();
                    editor.error = None;
                    editor.notice = Some("New project · 48 kHz".into());
                    editor.install_project(project, cx);
                }
                Err(err) => editor.error = Some(err.to_string()),
            }
            cx.notify();
        });
    }

    fn add_lane(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let result = (|| {
            let mut project = match &self.project {
                Some(p) => p.clone(),
                None => Project::new(48000)?,
            };
            let id = project.add_lane("Audio lane")?;
            project.select(&[id])?;
            Ok::<_, qwave::AudioError>(project)
        })();
        match result {
            Ok(project) => {
                self.remember_project();
                self.project_dirty = true;
                self.install_project(project, cx);
            }
            Err(err) => self.error = Some(err.to_string()),
        }
        cx.notify();
    }

    fn select_all_lanes(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(mut project) = self.project.clone() else {
            return;
        };
        let ids: Vec<_> = project.tracks().iter().map(|lane| lane.id).collect();
        if ids.is_empty() {
            return;
        }
        match project.select(&ids) {
            Ok(()) => {
                self.remember_project();
                self.project_dirty = true;
                self.project = Some(project);
            }
            Err(err) => self.error = Some(err.to_string()),
        }
        cx.notify();
    }

    fn confirm_discard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        proceed: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.is_busy() {
            return;
        }
        if !self.is_modified() {
            proceed(self, window, cx);
            return;
        }
        self.confirming = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard unsaved project changes?",
            Some("Save the project first to keep these edits."),
            &["Cancel", "Discard Changes"],
            cx,
        );
        cx.spawn_in(window, async move |editor, cx| {
            let yes = answer.await == Ok(1);
            let _ = editor.update_in(cx, |editor, window, cx| {
                editor.confirming = false;
                if yes {
                    proceed(editor, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(window, cx, |editor, _, cx| editor.pick_file(cx));
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(window, cx, |_, window, _| window.remove_window());
    }

    fn pick_file(&mut self, cx: &mut Context<Self>) {
        self.confirming = true;
        cx.notify();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open a project or audio file".into()),
        });
        cx.spawn(async move |editor, cx| {
            let result = prompt.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.confirming = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            editor.open(path, cx);
                        }
                    }
                    Ok(Err(err)) => {
                        editor.error = Some(format!("Could not open the file picker: {err}"))
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.start_timing();
        self.stop();
        self.loading = true;
        self.error = None;
        let job = cx.background_executor().spawn(async move {
            let is_project = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("qwave"))
                || (path.is_file() && {
                    let mut prefix = [0; 8];
                    std::fs::File::open(&path)
                        .and_then(|mut file| file.read_exact(&mut prefix))
                        .is_ok()
                        && &prefix == qwave::project::PROJECT_MAGIC
                });
            let project = if is_project {
                Project::load(&path)?
            } else {
                let audio = formats::open(&path)?;
                let mut project = Project::new(audio.info().sample_rate)?;
                let ids = project.import(
                    &path.file_stem().unwrap_or_default().to_string_lossy(),
                    &audio,
                )?;
                project.select(&ids)?;
                project
            };
            Ok::<_, qwave::AudioError>((project, is_project, path))
        });
        self.load_task = Some(cx.spawn(async move |editor, cx| {
            let result = job.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.loading = false;
                match result {
                    Ok((project, is_project, path)) => {
                        editor.notice = None;
                        editor.project_dirty = !is_project;
                        editor.source_path = (!is_project).then(|| path.clone());
                        editor.project_path = is_project.then_some(path);
                        editor.project_undo.clear();
                        editor.project_redo.clear();
                        editor.track = None;
                        editor.install_project(project, cx);
                    }
                    Err(err) => {
                        editor.timing.set(None);
                        editor.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn install_project(&mut self, project: Project, cx: &mut Context<Self>) {
        self.stop();
        self.peaks_task = None;
        let previous = self.track.as_ref().map(|track| {
            (
                track.requested.clone(),
                track.audio.info().frames,
                track.cursor,
                track.selection.clone(),
            )
        });
        let layout_changed = self.project.as_ref().is_none_or(|old| {
            old.tracks().len() != project.tracks().len()
                || old
                    .tracks()
                    .iter()
                    .zip(project.tracks())
                    .enumerate()
                    .any(|(i, (a, b))| {
                        a.id != b.id
                            || a.collapsed != b.collapsed
                            || old.is_stereo_start(i) != project.is_stereo_start(i)
                    })
        });
        if layout_changed || self.track.is_none() {
            self.expanded.reset(&project, false);
            self.minimized.reset(&project, true);
        }
        let lane_ids: HashSet<_> = project.tracks().iter().map(|lane| lane.id).collect();
        self.wave_cache
            .borrow_mut()
            .retain(|id, _| lane_ids.contains(id));
        self.project = Some(project.clone());
        if project.tracks().is_empty() {
            self.timing.set(None);
            self.track = None;
            cx.notify();
            return;
        }
        self.loading = true;
        let path = self
            .project_path
            .clone()
            .or_else(|| self.source_path.clone())
            .unwrap_or_else(|| PathBuf::from("Untitled.qwave"));
        let job = cx.background_executor().spawn(async move {
            let audio = project.mix()?;
            let frames = audio.info().frames;
            let (range, cursor, selection) =
                if let Some((old, old_frames, cursor, selection)) = previous {
                    let cursor = cursor.min(frames);
                    let len = (old.end - old.start).min(frames);
                    let start = old.start.min(frames.saturating_sub(len));
                    let range = if old == (0..old_frames) {
                        0..frames
                    } else {
                        start..start + len
                    };
                    let selection = selection.and_then(|s| {
                        let s = s.start.min(frames)..s.end.min(frames);
                        (!s.is_empty()).then_some(s)
                    });
                    (range, cursor, selection)
                } else {
                    (0..frames, 0, None)
                };
            let visible = project_peaks(&project, range)?;
            let overview = if frames > 0 {
                audio.waveform(0..frames, 512)?
            } else {
                vec![]
            };
            Ok::<_, qwave::AudioError>((audio, visible, cursor, selection, overview))
        });
        self.load_task = Some(cx.spawn(async move |editor, cx| {
            let result = job.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.loading = false;
                match result {
                    Ok((audio, visible, cursor, selection, overview)) => {
                        if visible.peaks.iter().all(Vec::is_empty) {
                            editor.timing.set(None);
                        }
                        let name = path
                            .file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy()
                            .into_owned();
                        editor.track = Some(Track {
                            path,
                            name,
                            requested: visible.range.clone(),
                            state: Snapshot {
                                audio: Arc::new(audio),
                                visible: Rc::new(visible),
                                overview: Rc::new(overview),
                                selection,
                                cursor,
                            },
                        });
                    }
                    Err(err) => {
                        editor.timing.set(None);
                        editor.track = None;
                        editor.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn import_audio(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.confirming = true;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import audio".into()),
        });
        cx.spawn(async move |editor, cx| {
            let result = prompt.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.confirming = false;
                match result {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        editor.import_paths(paths, cx);
                    }
                    Ok(Err(err)) => editor.error = Some(err.to_string()),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn import_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.is_busy() || paths.is_empty() {
            return;
        }
        self.error = None;
        self.notice = None;
        self.start_timing();
        self.loading = true;
        let old = self.project.clone();
        let job = cx.background_executor().spawn(async move {
            let mut project = old;
            let mut imported = Vec::new();
            for path in paths {
                let audio = formats::open(&path)?;
                if project.is_none() {
                    project = Some(Project::new(audio.info().sample_rate)?);
                }
                imported.extend(project.as_mut().unwrap().import(
                    &path.file_stem().unwrap_or_default().to_string_lossy(),
                    &audio,
                )?);
            }
            let mut project = project.unwrap();
            project.select(&imported)?;
            Ok::<_, qwave::AudioError>(project)
        });
        self.load_task = Some(cx.spawn(async move |editor, cx| {
            let result = job.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.loading = false;
                match result {
                    Ok(project) => {
                        editor.remember_project();
                        editor.project_dirty = true;
                        editor.install_project(project, cx);
                    }
                    Err(err) => {
                        editor.timing.set(None);
                        editor.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));

        cx.notify();
    }
    fn start_timing(&self) {
        self.timing_rows.set(0);
        self.timing.set(
            (std::env::var_os("QWAVE_TIMING").as_deref() == Some(std::ffi::OsStr::new("1")))
                .then(Instant::now),
        );
    }

    fn remember_project(&mut self) {
        if let Some(project) = &self.project {
            self.project_undo.push(project.clone());
            if self.project_undo.len() > HISTORY_LIMIT {
                self.project_undo.remove(0);
            }
        }
        self.project_redo.clear();
    }

    fn save_project(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() || self.project.is_none() {
            return;
        }
        if let Some(path) = self.project_path.clone() {
            self.save_project_to(path, cx);
            return;
        }
        self.confirming = true;
        cx.notify();
        let prompt = cx.prompt_for_new_path(Path::new("."), Some("Untitled.qwave"));
        cx.spawn(async move |editor, cx| {
            let result = prompt.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.confirming = false;
                match result {
                    Ok(Ok(Some(mut path))) => {
                        if path.extension().is_none() {
                            path.set_extension("qwave");
                        }
                        editor.save_project_to(path, cx);
                    }
                    Ok(Err(err)) => editor.error = Some(err.to_string()),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_project_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        self.exporting = true;
        let existing = self.project_path.is_some();
        let job = cx.background_executor().spawn(async move {
            if existing {
                project.save(&path)
            } else {
                project.save_new(&path)
            }
            .map(|()| path)
        });
        cx.spawn(async move |editor, cx| {
            let result = job.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.exporting = false;
                match result {
                    Ok(path) => {
                        if let Some(track) = &mut editor.track {
                            track.path = path.clone();
                            track.name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                        }
                        editor.project_path = Some(path);
                        editor.project_dirty = false;
                        editor.notice = Some("Project saved".into());
                    }
                    Err(err) => editor.error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn lane_action(&mut self, id: u64, action: &str, additive: bool, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(mut project) = self.project.clone() else {
            return;
        };
        let Some(index) = project.tracks().iter().position(|lane| lane.id == id) else {
            return;
        };
        let lane = &project.tracks()[index];
        let count = if project.is_stereo_start(index) { 2 } else { 1 };
        let targets: Vec<_> = project.tracks()[index..index + count]
            .iter()
            .map(|l| l.id)
            .collect();
        let result = match action {
            "select" => {
                let mut ids: Vec<_> = if additive {
                    project
                        .tracks()
                        .iter()
                        .filter(|l| l.selected && !targets.contains(&l.id))
                        .map(|l| l.id)
                        .collect()
                } else {
                    Vec::new()
                };
                if !additive || !lane.selected {
                    ids.extend_from_slice(&targets);
                }
                project.select(&ids)
            }
            "collapse" => project.collapse(&targets, !lane.collapsed),
            "mute" => project.set_monitor(&targets, false, !lane.muted),
            "solo" => project.set_monitor(&targets, true, !lane.solo),
            "remove" => project.remove(&targets),
            "split" => project.split_stereo(index),
            _ => return,
        };
        match result {
            Ok(()) => {
                if action == "collapse" {
                    if project.tracks()[index].collapsed {
                        self.expanded.move_to(&mut self.minimized, index);
                    } else {
                        self.minimized.move_to(&mut self.expanded, index);
                    }
                }
                self.remember_project();
                self.project_dirty = true;
                if action == "select" || action == "collapse" {
                    self.project = Some(project);
                } else {
                    self.install_project(project, cx);
                }
            }
            Err(err) => self.error = Some(err.to_string()),
        }
        cx.notify();
    }

    fn export(&mut self, selected: bool, cx: &mut Context<Self>) {
        let Some(track) = self.track.as_ref().filter(|_| !self.is_busy()) else {
            return;
        };
        let directory = track
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let stem = track.path.file_stem().unwrap_or_default().to_string_lossy();
        let range = if selected {
            let Some(range) = track.selection.clone() else {
                return;
            };
            Some(range)
        } else {
            None
        };
        let name = if selected {
            format!("{stem} - selection.wav")
        } else {
            format!("{stem} - mix.wav")
        };
        let prompt = cx.prompt_for_new_path(directory, Some(&name));
        self.exporting = true;
        self.error = None;
        self.notice = None;
        cx.spawn(async move |editor, cx| {
            let result = prompt.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.exporting = false;
                match result {
                    Ok(Ok(Some(mut path))) => {
                        if path.extension().is_none() {
                            path.set_extension("wav");
                        }
                        editor.export_to(path, range, cx);
                    }
                    Ok(Err(err)) => editor.error = Some(err.to_string()),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn export_to(&mut self, path: PathBuf, range: Option<Range<u64>>, cx: &mut Context<Self>) {
        let Some(track) = self.track.as_ref().filter(|_| !self.is_busy()) else {
            return;
        };
        let audio = Arc::clone(&track.audio);
        let job = cx.background_executor().spawn(async move {
            if let Some(range) = range {
                formats::export(&audio.copy(range)?, &path)?;
            } else {
                formats::export(&audio, &path)?;
            }
            Ok::<_, qwave::AudioError>(path)
        });
        self.exporting = true;
        cx.spawn(async move |editor, cx| {
            let result = job.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.exporting = false;
                match result {
                    Ok(path) => {
                        editor.notice = Some(format!(
                            "Exported {}",
                            path.file_name()
                                .unwrap_or(path.as_os_str())
                                .to_string_lossy()
                        ));
                    }
                    Err(err) => editor.error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        self.project_change(change, cx);
    }

    fn project_change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let (Some(mut project), Some(track)) = (self.project.clone(), self.track.as_ref()) else {
            return;
        };
        let ids: Vec<_> = project
            .tracks()
            .iter()
            .filter(|l| l.selected)
            .map(|l| l.id)
            .collect();
        if ids.is_empty() || (matches!(change, Change::Paste) && !self.can_paste()) {
            return;
        }
        let Some(range) = track
            .selection
            .clone()
            .or_else(|| matches!(change, Change::Paste).then(|| track.cursor..track.cursor))
        else {
            return;
        };
        let clipboard = self.project_clipboard.clone();
        let start = range.start;
        self.error = None;
        self.notice = None;
        self.editing = true;
        self.stop();
        let job = cx.background_executor().spawn(async move {
            let clip = match change {
                Change::Copy | Change::Cut => Some(project.copy(&ids, range.clone())?),
                _ => None,
            };
            match change {
                Change::Cut | Change::Delete => project.edit(&ids, "delete", range)?,
                Change::Trim => project.edit(&ids, "trim", range)?,
                Change::Effect(op) => project.edit(&ids, op, range)?,
                Change::Silence => project.edit(&ids, "silence", range)?,
                Change::Paste => {
                    let clip = clipboard
                        .ok_or_else(|| qwave::AudioError::Project("Clipboard is empty".into()))?;
                    project.paste(&ids, range, &clip)?;
                }
                Change::Copy => {}
            }
            Ok::<_, qwave::AudioError>((project, clip))
        });
        self.edit_task = Some(cx.spawn(async move |editor, cx| {
            let result = job.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.editing = false;
                match result {
                    Ok((project, clip)) => {
                        if let Some(clip) = clip {
                            editor.project_clipboard = Some(clip);
                        }
                        if !matches!(change, Change::Copy) {
                            editor.remember_project();
                            editor.project_dirty = true;
                            if let Some(track) = &mut editor.track {
                                match change {
                                    Change::Delete | Change::Cut => {
                                        track.selection = None;
                                        track.cursor = start;
                                    }
                                    Change::Trim => {
                                        track.selection = None;
                                        track.cursor = 0;
                                        track.requested = 0..track.audio.info().frames;
                                    }
                                    Change::Paste => {
                                        let length = editor
                                            .project_clipboard
                                            .as_ref()
                                            .and_then(|clip| {
                                                clip.tracks()
                                                    .iter()
                                                    .map(|lane| lane.audio.info().frames)
                                                    .max()
                                            })
                                            .unwrap_or_default();
                                        track.selection =
                                            (length > 0).then_some(start..start + length);
                                    }
                                    _ => {}
                                }
                            }
                            editor.install_project(project, cx);
                        } else {
                            editor.notice = Some("Copied selection".into());
                        }
                    }
                    Err(err) => editor.error = Some(err.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn history(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let state = if redo {
            self.project_redo.pop()
        } else {
            self.project_undo.pop()
        };
        if let Some(state) = state {
            if let Some(current) = self.project.clone() {
                if redo {
                    self.project_undo.push(current);
                } else {
                    self.project_redo.push(current);
                }
            }
            self.project_dirty = true;
            self.install_project(state, cx);
        }
    }

    fn navigate(&mut self, rewind: bool, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.stop();
        self.notice = None;
        self.drag_anchor = None;
        if let Some(track) = &mut self.track {
            track.selection = None;
            if rewind {
                track.cursor = 0;
                let width = track.requested.end - track.requested.start;
                self.view(0..width, cx);
            }
        }
        cx.notify();
    }
    fn select_all(&mut self, cx: &mut Context<Self>) {
        if !self.is_busy()
            && let Some(track) = &mut self.track
        {
            let frames = track.audio.info().frames;
            self.notice = None;
            track.cursor = 0;
            track.selection = (frames > 0).then_some(0..frames);
            cx.notify();
        }
    }

    fn stop(&mut self) {
        self.play_task = None;
        self.playing = false;
        self.position = None;
    }

    fn toggle_loop(&mut self, cx: &mut Context<Self>) {
        self.repeat
            .fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        if self.playing {
            self.stop();
            cx.notify();
            return;
        }
        let Some(track) = self
            .track
            .as_ref()
            .filter(|track| !self.is_busy() && track.audio.info().frames > 0)
        else {
            return;
        };
        let audio = Arc::clone(&track.audio);
        let frames = audio.info().frames;
        let range = track.selection.clone().unwrap_or(if track.cursor < frames {
            track.cursor..frames
        } else {
            0..frames
        });
        let start = range.start;
        let end = range.end;
        let sample_rate = f64::from(audio.info().sample_rate);
        let repeat = self.repeat.clone();
        let start_playing = cx
            .background_executor()
            .spawn(async move { audio.play_with_loop(range, repeat) });
        let executor = cx.background_executor().clone();
        self.error = None;
        self.playing = true;
        self.play_task = Some(cx.spawn(async move |editor, cx| {
            let result = async {
                let mut playback = start_playing.await?;
                while !playback.is_finished()? {
                    let elapsed = (playback.position().as_secs_f64() * sample_rate) as u64;
                    let frame = start
                        + if elapsed >= end - start && !playback.is_draining() {
                            elapsed % (end - start)
                        } else {
                            elapsed
                        };
                    if editor
                        .update(cx, |editor, cx| {
                            editor.position = Some(frame.min(end));
                            cx.notify();
                        })
                        .is_err()
                    {
                        return Ok(());
                    }
                    executor.timer(Duration::from_millis(32)).await;
                }
                Ok::<_, qwave::AudioError>(())
            }
            .await;
            let _ = editor.update(cx, |editor, cx| {
                editor.playing = false;
                editor.position = None;
                if let Err(err) = result {
                    editor.error = Some(err.to_string());
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn chart_fraction(&self, x: Pixels) -> f64 {
        let bounds = self.chart_bounds.get();
        let width = f32::from(bounds.size.width).max(1.0);
        f64::from((f32::from(x - bounds.origin.x) / width).clamp(0.0, 1.0))
    }

    fn frame_at(&self, x: Pixels) -> Option<u64> {
        let view = &self.track.as_ref()?.visible.range;
        Some(view.start + ((view.end - view.start) as f64 * self.chart_fraction(x)).round() as u64)
    }

    fn select_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        if let (Some(anchor), Some(frame), Some(track)) =
            (self.drag_anchor, self.frame_at(x), self.track.as_mut())
        {
            track.cursor = anchor.min(frame);
            track.selection = (anchor != frame).then(|| anchor.min(frame)..anchor.max(frame));
            self.notice = None;
            cx.notify();
        }
    }

    fn zoom(&mut self, multiplier: f64, fraction: f64, cx: &mut Context<Self>) {
        let Some(track) = &self.track else {
            return;
        };
        let total = track.audio.info().frames;
        if total == 0 {
            return;
        }
        let range = &track.requested;
        let length = (range.end - range.start) as f64;
        let next = (length / multiplier).round().clamp(1.0, total as f64);
        let start = (range.start as f64 + (length - next) * fraction)
            .round()
            .clamp(0.0, total as f64 - next) as u64;
        self.view(start..start + next as u64, cx);
    }

    fn pan(&mut self, pixels: Pixels, cx: &mut Context<Self>) -> bool {
        let Some(track) = &self.track else {
            return false;
        };
        let span = track.requested.end - track.requested.start;
        let total = track.audio.info().frames;
        if total <= span || self.is_busy() {
            return false;
        }
        let width = f32::from(self.chart_bounds.get().size.width).max(1.0);
        let offset = (-f32::from(pixels) * span as f32 / width).round() as i64;
        let start = track
            .requested
            .start
            .saturating_add_signed(offset)
            .min(total - span);
        self.view(start..start + span, cx);
        true
    }

    fn view(&mut self, range: Range<u64>, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(track) = &mut self.track else {
            return;
        };
        if range == track.requested {
            return;
        }
        track.requested = range.clone();
        let Some(project) = self.project.clone() else {
            return;
        };
        let generate = cx
            .background_executor()
            .spawn(async move { project_peaks(&project, range) });
        self.peaks_task = Some(cx.spawn(async move |editor, cx| {
            if let Ok(visible) = generate.await {
                let _ = editor.update(cx, |editor, cx| {
                    if let Some(track) = &mut editor.track {
                        track.visible = Rc::new(visible);
                        cx.notify();
                    }
                });
            }
        }));
    }
}

// Direct launches (including cargo run) have no bundle icon for the Dock.
#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let mtm = MainThreadMarker::new().expect("GPUI must launch on the main thread");
    let data = NSData::with_bytes(include_bytes!("../../assets/QWave.png"));
    if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(mtm);
        // SAFETY: AppKit requires a non-null image, supplied by Some.
        unsafe { app.setApplicationIconImage(Some(&icon)) };
    }
}

fn main() {
    use clap::Parser;

    #[derive(Parser)]
    #[command(
        version,
        name = "QWave",
        about = "Open and edit QWave projects and audio"
    )]
    struct Options {
        /// Project or audio file to open on launch.
        path: Option<PathBuf>,
    }

    let path = Options::parse().path;
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        set_dock_icon();

        cx.set_window_appearance(Some(WindowAppearance::Dark));
        cx.bind_keys([
            KeyBinding::new("cmd-alt-e", ExportSelection, None),
            KeyBinding::new("cmd-0", FitTimeline, None),
            KeyBinding::new("cmd-2", FocusSelection, None),
            KeyBinding::new("enter", Rewind, None),
            KeyBinding::new("escape", ClearSelection, None),
            KeyBinding::new("cmd-o", OpenWav, None),
            KeyBinding::new("cmd-n", NewProject, None),
            KeyBinding::new("cmd-shift-a", SelectAllLanes, None),
            KeyBinding::new("cmd-i", ImportAudio, None),
            KeyBinding::new("cmd-s", SaveProject, None),
            KeyBinding::new("cmd-l", ToggleLoop, None),
            KeyBinding::new("space", TogglePlayback, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-shift-e", ExportWav, None),
            KeyBinding::new("cmd-x", Cut, None),
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("cmd-v", Paste, None),
            KeyBinding::new("backspace", DeleteSelection, None),
            KeyBinding::new("delete", DeleteSelection, None),
            KeyBinding::new("cmd-t", TrimSelection, None),
            KeyBinding::new("cmd-a", SelectAll, None),
            KeyBinding::new("cmd-z", Undo, None),
            KeyBinding::new("cmd-shift-z", Redo, None),
        ]);
        cx.on_action(|_: &Quit, cx| {
            if let Some(window) = cx
                .windows()
                .into_iter()
                .find_map(|window| window.downcast::<Editor>())
            {
                let _ = window.update(cx, |editor, window, cx| editor.close(window, cx));
            } else {
                cx.quit();
            }
        });
        cx.set_menus([
            Menu::new("QWave").items([
                MenuItem::action("Install Agent Skill", InstallAgentSkill),
                MenuItem::separator(),
                MenuItem::action("Quit QWave", Quit),
            ]),
            Menu::new("File").items([
                MenuItem::action("New Project", NewProject),
                MenuItem::action("Open Project or Audio…", OpenWav),
                MenuItem::separator(),
                MenuItem::action("Save Project", SaveProject),
                MenuItem::separator(),
                MenuItem::action("Add Empty Lane", AddLane),
                MenuItem::action("Import Audio…", ImportAudio),
                MenuItem::action("Export Mix…", ExportWav),
                MenuItem::action("Export Selection…", ExportSelection),
                MenuItem::separator(),
                MenuItem::action("Close Window", CloseWindow),
            ]),
            Menu::new("Audio").items([
                MenuItem::action("Fade In", FadeIn),
                MenuItem::action("Fade Out", FadeOut),
                MenuItem::action("Normalize to −1 dBFS", Normalize),
                MenuItem::action("Gain −3 dB", GainDown),
                MenuItem::action("Gain +3 dB", GainUp),
            ]),
            Menu::new("Timeline").items([
                MenuItem::action("Play / Stop", TogglePlayback),
                MenuItem::action("Loop Playback", ToggleLoop),
                MenuItem::action("Return to Start", Rewind),
                MenuItem::action("Clear Selection", ClearSelection),
                MenuItem::separator(),
                MenuItem::action("Zoom to Selection", FocusSelection),
                MenuItem::action("Fit Timeline", FitTimeline),
            ]),
            Menu::new("Edit").items([
                MenuItem::action("Undo", Undo),
                MenuItem::action("Redo", Redo),
                MenuItem::separator(),
                MenuItem::action("Cut", Cut),
                MenuItem::action("Copy", Copy),
                MenuItem::action("Paste", Paste),
                MenuItem::action("Delete Selection", DeleteSelection),
                MenuItem::action("Trim to Selection", TrimSelection),
                MenuItem::action("Silence Selection", SilenceSelection),
                MenuItem::action("Select All Lanes", SelectAllLanes),
                MenuItem::separator(),
                MenuItem::action("Select All Time", SelectAll),
            ]),
            Menu::new("Help").items([MenuItem::action("QWave Quick Tour", ShowTour)]),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1040.), px(650.)), cx);
        let open = cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("QWave".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(gpui::point(px(14.), px(15.))),
                }),
                app_owns_titlebar_drag: true,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(550.), px(390.))),
                ..Default::default()
            },
            |window, cx| {
                let editor = cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    let mut editor = Editor::new(focus);
                    if let Some(path) = path {
                        editor.open(path, cx);
                    } else {
                        editor.tour = view::TourStep::first_launch();
                    }
                    editor
                });
                let weak = editor.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    weak.update(cx, |editor, cx| {
                        if editor.is_modified() || editor.is_busy() {
                            editor.close(window, cx);
                            false
                        } else {
                            true
                        }
                    })
                    .unwrap_or(true)
                });
                editor
            },
        );
        cx.spawn(async move |cx| {
            if let Err(err) = open.await {
                eprintln!("QWave: could not open a window: {err}");
                std::process::exit(1);
            }
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });
}

#[cfg(test)]
mod project_ui_tests {
    use super::*;

    #[test]
    fn lane_lists_map_to_project_indices_across_transfers_and_reload() {
        let mut project = Project::new(48000).unwrap();
        let mut top = LaneList::new();
        let mut tray = LaneList::new();
        let ids: Vec<_> = (0..24).map(|_| project.add_lane("lane").unwrap()).collect();
        top.reset(&project, false);
        tray.reset(&project, true);
        let all: Vec<_> = (0..ids.len()).collect();
        assert_eq!(top.indices, all);
        assert!(tray.indices.is_empty());
        for i in (0..ids.len()).rev() {
            top.move_to(&mut tray, i);
        }
        assert!(top.indices.is_empty());
        assert_eq!(tray.indices, all);
        project.collapse(&ids, true).unwrap();
        for i in (0..ids.len()).step_by(2) {
            tray.move_to(&mut top, i);
            project.collapse(&[ids[i]], false).unwrap();
        }
        for (minimized, list) in [(false, top), (true, tray)] {
            let mut rebuilt = LaneList::new();
            rebuilt.reset(&project, minimized);
            assert_eq!(rebuilt.indices, list.indices);
            assert_eq!(list.state.item_count(), ids.len() / 2);
            assert!(
                list.indices
                    .iter()
                    .all(|index| (index % 2 == 1) == minimized)
            );
        }
    }

    #[test]
    fn stereo_import_is_one_row_until_split_across_save_and_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pair.wav");
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 2,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        writer.write_sample(16384_i16).unwrap();
        writer.write_sample(-8192_i16).unwrap();
        writer.finalize().unwrap();

        let mut project = Project::new(48000).unwrap();
        let ids = project
            .import("pair", &Audio::open(&path).unwrap())
            .unwrap();
        project.select(&ids).unwrap();
        let path = dir.path().join("pair.qwave");
        project.save_new(&path).unwrap();
        let mut project = Project::load(&path).unwrap();
        let mut rows = LaneList::new();
        rows.reset(&project, false);
        assert_eq!(rows.indices, [0]);
        let peaks = project_peaks(&project, 0..1).unwrap().peaks;
        assert!(peaks[0][0].max > 0.4);
        assert!(peaks[1][0].min < -0.2);

        project.split_stereo(0).unwrap();
        project.save(&path).unwrap();
        let project = Project::load(&path).unwrap();
        rows.reset(&project, false);
        assert_eq!(rows.indices, [0, 1]);
        assert_eq!(project.mix().unwrap().info().channels, 2);
    }

    #[test]
    fn short_lane_padding_respects_zoomed_frame_span() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("short.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..10 {
            writer.write_sample(16_384_i16).unwrap();
        }
        writer.finalize().unwrap();
        let audio = Audio::open(&path).unwrap();
        let mut project = Project::new(48_000).unwrap();
        project.import("short", &audio).unwrap();
        let wave = project_peaks(&project, 8..12).unwrap();
        assert_eq!(wave.peaks[0].len(), 4);
        assert!(wave.peaks[0][0].max > 0.4);
        assert!(wave.peaks[0][1].max > 0.4);
        assert_eq!(wave.peaks[0][2], Peak { min: 0., max: 0. });
        assert_eq!(wave.peaks[0][3], Peak { min: 0., max: 0. });
    }
}
