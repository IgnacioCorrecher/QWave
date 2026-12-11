use clap::{Args, Subcommand, ValueEnum};
use qwave::{AudioError, formats, project::Project};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Args)]
pub struct Targets {
    /// Target lane IDs (comma-separated or repeated); default: persisted selection.
    #[arg(long = "track", value_delimiter = ',', conflicts_with = "all")]
    ids: Vec<u64>,
    /// Target every lane regardless of selection.
    #[arg(long)]
    all: bool,
}
impl Targets {
    fn resolve(&self, p: &Project) -> Vec<u64> {
        if self.ids.is_empty() {
            p.tracks()
                .iter()
                .filter(|t| self.all || t.selected)
                .map(|t| t.id)
                .collect()
        } else {
            self.ids.clone()
        }
    }
}
#[derive(Clone, Copy, ValueEnum)]
pub enum EditOp {
    Trim,
    Delete,
    Silence,
    FadeIn,
    FadeOut,
    Normalize,
    GainDown,
    GainUp,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum MonitorMode {
    Mute,
    Unmute,
    Solo,
    Unsolo,
}
#[derive(Subcommand)]
pub enum ProjectCommand {
    /// Create a new, empty project. Never overwrites.
    Create {
        path: PathBuf,
        #[arg(long, default_value_t = 48000)]
        sample_rate: u32,
    },
    /// Show ordered lane IDs, selection and display state.
    Inspect { path: PathBuf },
    /// Add and select an empty mono lane.
    Add {
        path: PathBuf,
        #[arg(long, default_value = "Audio lane")]
        name: String,
    },
    /// Append files; each source channel becomes an editable mono lane.
    Import {
        path: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
    },
    /// Replace the saved lane selection; no flags clears it.
    Select {
        path: PathBuf,
        #[command(flatten)]
        targets: Targets,
    },
    /// Remove targeted lanes from the project.
    Remove {
        path: PathBuf,
        #[command(flatten)]
        targets: Targets,
    },
    /// Collapse targeted lanes without changing audio.
    Collapse {
        path: PathBuf,
        #[command(flatten)]
        targets: Targets,
    },
    /// Expand targeted lanes without changing audio.
    Expand {
        path: PathBuf,
        #[command(flatten)]
        targets: Targets,
    },
    /// Change which lanes feed playback and export.
    Monitor {
        path: PathBuf,
        mode: MonitorMode,
        #[command(flatten)]
        targets: Targets,
    },
    /// Edit targeted lanes over the half-open frame range.
    Edit {
        path: PathBuf,
        op: EditOp,
        #[command(flatten)]
        targets: Targets,
        #[arg(long, default_value_t = 0)]
        start_frame: u64,
        #[arg(long)]
        end_frame: u64,
    },
    /// Query each targeted lane over a shared time range.
    Waveform {
        path: PathBuf,
        #[command(flatten)]
        targets: Targets,
        #[command(flatten)]
        range: super::Frames,
        #[arg(long, default_value_t = 512)]
        buckets: usize,
    },
    /// Save a project clipboard and delete those frames from the targeted lanes.
    Cut {
        path: PathBuf,
        clip: PathBuf,
        #[command(flatten)]
        targets: Targets,
        #[arg(long, default_value_t = 0)]
        start_frame: u64,
        #[arg(long)]
        end_frame: u64,
    },
    /// Save a range from targeted lanes as a new project clipboard.
    Copy {
        path: PathBuf,
        clip: PathBuf,
        #[command(flatten)]
        targets: Targets,
        #[arg(long, default_value_t = 0)]
        start_frame: u64,
        #[arg(long)]
        end_frame: u64,
    },
    /// Replace a range (or insert) from a project clipboard.
    Paste {
        path: PathBuf,
        clip: PathBuf,
        #[command(flatten)]
        targets: Targets,
        #[arg(long, default_value_t = 0)]
        start_frame: u64,
        #[arg(long)]
        end_frame: Option<u64>,
    },
    /// Audition the mix or a frame range.
    Play {
        /// Repeat until interrupted.
        #[arg(long = "loop")]
        repeat: bool,
        path: PathBuf,
        #[command(flatten)]
        range: super::Frames,
    },
    /// Render the mix or a frame range to a new audio file.
    Export {
        path: PathBuf,
        output: PathBuf,
        #[command(flatten)]
        range: super::Frames,
    },
}
fn describe(p: &Project, operation: &str) -> Value {
    let tracks: Vec<_> = p
        .tracks()
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "frames": t.audio.info().frames,
                "output_channel": t.output_channel,
                "centered": t.is_centered(),
                "selected": t.selected,
                "collapsed": t.collapsed,
                "muted": t.muted,
                "solo": t.solo,
            })
        })
        .collect();
    json!({"operation":operation,"sample_rate":p.sample_rate(),"output_channels":p.output_channels(),"tracks":tracks})
}
pub fn run(cmd: ProjectCommand) -> Result<Value, AudioError> {
    use ProjectCommand::*;
    let path = match &cmd {
        Create { path, .. }
        | Add { path, .. }
        | Inspect { path }
        | Import { path, .. }
        | Select { path, .. }
        | Remove { path, .. }
        | Collapse { path, .. }
        | Expand { path, .. }
        | Monitor { path, .. }
        | Edit { path, .. }
        | Waveform { path, .. }
        | Cut { path, .. }
        | Copy { path, .. }
        | Paste { path, .. }
        | Play { path, .. }
        | Export { path, .. } => path.clone(),
    };
    let mut p = if let Create { sample_rate, .. } = cmd {
        Project::new(sample_rate)?
    } else {
        Project::load(&path)?
    };
    let op = match cmd {
        Create { .. } => "project_create",
        Inspect { .. } => return Ok(describe(&p, "project_inspect")),
        Add { name, .. } => {
            let id = p.add_lane(&name)?;
            p.select(&[id])?;
            "project_add"
        }
        Import { inputs, .. } => {
            let mut imported = Vec::new();
            for input in inputs {
                imported.extend(p.import(
                    &input.file_stem().unwrap_or_default().to_string_lossy(),
                    &formats::open(&input)?,
                )?);
            }
            p.select(&imported)?;
            "project_import"
        }
        Select { targets, .. } => {
            let ids = if targets.all {
                targets.resolve(&p)
            } else {
                targets.ids
            };
            p.select(&ids)?;
            "project_select"
        }
        Remove { targets, .. } => {
            p.remove(&targets.resolve(&p))?;
            "project_remove"
        }
        Collapse { targets, .. } => {
            p.collapse(&targets.resolve(&p), true)?;
            "project_collapse"
        }
        Expand { targets, .. } => {
            p.collapse(&targets.resolve(&p), false)?;
            "project_expand"
        }
        Monitor { targets, mode, .. } => {
            use MonitorMode::*;
            p.set_monitor(
                &targets.resolve(&p),
                matches!(mode, Solo | Unsolo),
                matches!(mode, Mute | Solo),
            )?;
            "project_monitor"
        }
        Edit {
            op,
            targets,
            start_frame,
            end_frame,
            ..
        } => {
            p.edit(
                &targets.resolve(&p),
                match op {
                    EditOp::Trim => "trim",
                    EditOp::Delete => "delete",
                    EditOp::Silence => "silence",
                    EditOp::FadeIn => "fade-in",
                    EditOp::FadeOut => "fade-out",
                    EditOp::Normalize => "normalize",
                    EditOp::GainDown => "gain-down",
                    EditOp::GainUp => "gain-up",
                },
                start_frame..end_frame,
            )?;
            "project_edit"
        }
        Waveform {
            targets,
            range,
            buckets,
            ..
        } => {
            if !(1..=qwave::MAX_BUCKETS).contains(&buckets) {
                return Err(AudioError::Buckets);
            }
            let ids = targets.resolve(&p);
            let max = p
                .tracks()
                .iter()
                .map(|t| t.audio.info().frames)
                .max()
                .unwrap_or(0);
            let end = range.end_frame.unwrap_or(max);
            if end > max || range.start_frame >= end {
                return Err(AudioError::Range(max));
            }
            let lanes: std::collections::HashMap<_, _> =
                p.tracks().iter().map(|t| (t.id, t)).collect();
            let mut tracks = Vec::new();
            for id in ids {
                let t = lanes
                    .get(&id)
                    .ok_or_else(|| AudioError::Project(format!("unknown lane {id}")))?;
                let lane_end = end.min(t.audio.info().frames);
                let peaks = if lane_end > range.start_frame {
                    t.audio.waveform(range.start_frame..lane_end, buckets)?
                } else {
                    Vec::new()
                };
                tracks.push(json!({"id":id,"end_frame":lane_end,"peaks":peaks}));
            }
            return Ok(
                json!({"operation":"project_waveform","tracks":tracks,"start_frame":range.start_frame,"end_frame":end}),
            );
        }
        Cut {
            targets,
            clip,
            start_frame,
            end_frame,
            ..
        } => {
            let ids = targets.resolve(&p);
            let clip_audio = p.copy(&ids, start_frame..end_frame)?;
            p.edit(&ids, "delete", start_frame..end_frame)?;
            clip_audio.save_new(&clip)?;
            "project_cut"
        }
        Copy {
            targets,
            clip,
            start_frame,
            end_frame,
            ..
        } => {
            p.copy(&targets.resolve(&p), start_frame..end_frame)?
                .save_new(&clip)?;
            return Ok(json!({"operation":"project_copy","output":clip}));
        }
        Paste {
            targets,
            clip,
            start_frame,
            end_frame,
            ..
        } => {
            p.paste(
                &targets.resolve(&p),
                start_frame..end_frame.unwrap_or(start_frame),
                &Project::load(&clip)?,
            )?;
            "project_paste"
        }
        Play { range, repeat, .. } => {
            let mix = p.mix()?;
            mix.play_with_loop(
                mix.frame_range(range.start_frame, range.end_frame)?,
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(repeat)),
            )?
            .wait()?;
            return Ok(json!({"operation":"project_play","status":"completed"}));
        }
        Export { output, range, .. } => {
            let mut mix = p.mix()?;
            if range.start_frame != 0 || range.end_frame.is_some() {
                mix = mix.copy(mix.frame_range(range.start_frame, range.end_frame)?)?;
            }
            formats::export(&mix, &output)?;
            return Ok(json!({"operation":"project_export","output":output,"mix":mix.info()}));
        }
    };
    if op == "project_create" {
        p.save_new(&path)?;
    } else {
        p.save(&path)?;
    }
    Ok(describe(&p, op))
}
