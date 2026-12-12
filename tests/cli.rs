use std::{
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};

fn qwave(command: &str, path: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_qwave"))
        .arg(command)
        .arg(path)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn fixture() -> tempfile::NamedTempFile {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut writer = hound::WavWriter::new(
        file.reopen().unwrap(),
        hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            sample_format: hound::SampleFormat::Int,
            bits_per_sample: 16,
        },
    )
    .unwrap();
    for sample in [-32768_i16, 0, 0, 16384, -8192, 8192, -16384, 0] {
        writer.write_sample(sample).unwrap();
    }
    writer.finalize().unwrap();
    file
}

#[test]
fn inspect_and_waveform_emit_versioned_json_without_input() {
    let file = fixture();
    let out = qwave("inspect", file.path(), &[]);
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        json!({
            "schema_version": 1,
            "operation": "inspect",
            "audio": {
                "channels": 2,
                "sample_rate": 48_000,
                "bits_per_sample": 16,
                "encoding": "pcm_integer",
                "frames": 4,
                "duration_seconds": 4.0 / 48_000.0
            }
        })
    );

    let out = qwave(
        "waveform",
        file.path(),
        &["--start-frame", "1", "--end-frame", "4", "--buckets", "2"],
    );
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        json!({
            "schema_version": 1,
            "operation": "waveform",
            "start_frame": 1,
            "end_frame": 4,
            "peaks": [{"min": 0.0, "max": 0.5}, {"min": -0.5, "max": 0.25}]
        })
    );
}

#[test]
fn runtime_errors_use_stderr_and_distinct_status() {
    let file = fixture();
    let out = qwave("waveform", file.path(), &["--start-frame", "4"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let failure = serde_json::from_slice::<Value>(&out.stderr).unwrap();
    assert_eq!(failure["schema_version"], 1);
    assert_eq!(failure["error"], "invalid_argument");

    let mut bad = tempfile::NamedTempFile::new().unwrap();
    bad.write_all(b"not a wav file").unwrap();
    let out = qwave("inspect", bad.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let failure = serde_json::from_slice::<Value>(&out.stderr).unwrap();
    assert_eq!(failure["error"], "invalid_wav");
}

fn success(out: Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    serde_json::from_slice(&out.stdout).unwrap()
}

fn samples(path: &Path) -> Vec<f32> {
    let mut wav = hound::WavReader::open(path).unwrap();
    assert_eq!(wav.spec().channels, 2);
    assert_eq!(wav.spec().sample_rate, 48_000);
    assert_eq!(wav.spec().bits_per_sample, 32);
    wav.samples().collect::<hound::Result<_>>().unwrap()
}

#[test]
fn edits_and_reopens_a_stereo_clip_without_touching_inputs() {
    let file = fixture();
    let dir = tempfile::tempdir().unwrap();
    let initial = std::fs::read(file.path()).unwrap();
    let target = |name| dir.path().join(name).to_str().unwrap().to_owned();
    let cut = target("cut.wav");
    let clip = target("clip.wav");
    let pasted = target("pasted.wav");
    let trimmed = target("trimmed.wav");
    let exported = target("exported.wav");

    let out = success(qwave(
        "waveform",
        file.path(),
        &["--channels", "--buckets", "1"],
    ));
    assert_eq!(
        out["channel_peaks"],
        json!([
            [{"min": -1.0, "max": 0.0}], [{"min": 0.0, "max": 0.5}]
        ])
    );
    assert!(out.get("peaks").is_none());

    let out = success(qwave(
        "cut",
        file.path(),
        &[
            &cut,
            "--start-frame",
            "1",
            "--end-frame",
            "3",
            "--clip-output",
            &clip,
        ],
    ));
    assert_eq!(out["schema_version"], 1);
    assert_eq!(out["operation"], "cut");
    assert_eq!(out["audio"]["frames"], 2);
    assert_eq!(out["clip_output"], clip);
    assert_eq!(samples(Path::new(&cut)), [-1., 0., -0.5, 0.]);
    assert_eq!(samples(Path::new(&clip)), [0., 0.5, -0.25, 0.25]);

    success(qwave(
        "paste",
        Path::new(&cut),
        &[&clip, &pasted, "--start-frame", "1"],
    ));
    assert_eq!(
        samples(Path::new(&pasted)),
        [-1., 0., 0., 0.5, -0.25, 0.25, -0.5, 0.]
    );

    success(qwave(
        "trim",
        Path::new(&pasted),
        &[&trimmed, "--start-frame", "1", "--end-frame", "3"],
    ));
    assert_eq!(samples(Path::new(&trimmed)), samples(Path::new(&clip)));
    success(qwave("export", Path::new(&trimmed), &[&exported]));
    assert_eq!(samples(Path::new(&exported)), samples(Path::new(&clip)));

    let duplicate = qwave("export", Path::new(&pasted), &[&cut]);
    assert_eq!(duplicate.status.code(), Some(1));
    let failure = serde_json::from_slice::<Value>(&duplicate.stderr).unwrap();
    assert_eq!(failure["error"], "destination_exists");
    assert_eq!(samples(Path::new(&cut)), [-1., 0., -0.5, 0.]);
    assert_eq!(std::fs::read(file.path()).unwrap(), initial);
}

#[test]
fn empty_timelines_round_trip_and_can_accept_paste() {
    let file = fixture();
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty.wav");
    let clip = dir.path().join("copy.wav");
    let result = dir.path().join("result.wav");
    let replacement = dir.path().join("replaced.wav");
    let result_json = success(qwave("delete", file.path(), &[empty.to_str().unwrap()]));
    assert_eq!(result_json["audio"]["frames"], 0);
    assert_eq!(success(qwave("inspect", &empty, &[]))["audio"]["frames"], 0);
    success(qwave(
        "copy",
        file.path(),
        &[clip.to_str().unwrap(), "--end-frame", "1"],
    ));
    success(qwave(
        "paste",
        &empty,
        &[clip.to_str().unwrap(), result.to_str().unwrap()],
    ));
    assert_eq!(samples(&result), [-1., 0.]);
    success(qwave(
        "paste",
        file.path(),
        &[
            clip.to_str().unwrap(),
            replacement.to_str().unwrap(),
            "--start-frame",
            "1",
            "--end-frame",
            "4",
        ],
    ));
    assert_eq!(samples(&replacement), [-1., 0., -1., 0.]);
}

#[test]
fn skill_install_is_repeatable_and_preserves_a_custom_skill() {
    let home = tempfile::tempdir().unwrap();
    let install = || {
        Command::new(env!("CARGO_BIN_EXE_qwave"))
            .env("HOME", home.path())
            .args(["skill", "install"])
            .output()
            .unwrap()
    };
    let path = home.path().join(".agents/skills/qwave/SKILL.md");
    for _ in 0..2 {
        let response = install();
        assert!(response.status.success());
        let json: Value = serde_json::from_slice(&response.stdout).unwrap();
        assert_eq!(json["operation"], "skill_install");
        assert_eq!(json["paths"], json!([path.canonicalize().unwrap()]));
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .starts_with("---\nname: qwave\n")
        );
    }
    std::fs::write(&path, "My own skill").unwrap();
    let response = install();
    assert!(!response.status.success());
    let json: Value = serde_json::from_slice(&response.stderr).unwrap();
    assert_eq!(json["error"], "skill_install");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "My own skill");
}
