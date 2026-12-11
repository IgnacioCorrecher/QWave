use serde_json::Value;
use std::{path::Path, process::Command};

fn invoke(dir: &Path, args: &[&str], success: bool) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_qwave"))
        .current_dir(dir)
        .arg("project")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value = serde_json::from_slice(if success {
        &output.stdout
    } else {
        &output.stderr
    })
    .unwrap();
    assert_eq!(json["schema_version"], 1);
    json
}

fn fixture(dir: &Path, name: &str, left: f32, right: f32) {
    let mut wav = hound::WavWriter::create(
        dir.join(name),
        hound::WavSpec {
            channels: 2,
            sample_rate: 48000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    for frame in 1..=4 {
        for sample in [left, right] {
            wav.write_sample(sample * frame as f32).unwrap();
        }
    }
    wav.finalize().unwrap();
}
fn samples(dir: &Path, name: &str) -> Vec<f32> {
    hound::WavReader::open(dir.join(name))
        .unwrap()
        .samples()
        .collect::<hound::Result<_>>()
        .unwrap()
}

#[test]
fn persisted_selection_focus_and_mix_are_independent() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fixture(dir, "alpha.wav", 0.125, -0.0625);
    fixture(dir, "beta.wav", 0.03125, 0.015625);
    let ok = |args: &[&str]| invoke(dir, args, true);
    let session = "test.qwave";
    ok(&["create", session]);
    invoke(dir, &["create", session], false);
    let imported = ok(&["import", session, "alpha.wav", "beta.wav"]);
    let tracks = imported["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 4);
    let ids: Vec<_> = tracks
        .iter()
        .map(|t| t["id"].as_u64().unwrap().to_string())
        .collect();
    std::fs::remove_file(dir.join("alpha.wav")).unwrap();
    std::fs::remove_file(dir.join("beta.wav")).unwrap();
    ok(&["export", session, "initial.wav"]);
    let initial = samples(dir, "initial.wav");
    assert_eq!(
        initial,
        [
            0.15625, -0.046875, 0.3125, -0.09375, 0.46875, -0.140625, 0.625, -0.1875
        ]
    );
    ok(&["collapse", session, "--track", &ids[0]]);
    ok(&["select", session, "--track", &ids[1]]);
    ok(&["export", session, "focused.wav"]);
    assert_eq!(samples(dir, "focused.wav"), initial);
    let reopened = ok(&["inspect", session]);
    assert_eq!(reopened["tracks"][0]["collapsed"], true);
    assert_eq!(reopened["tracks"][0]["selected"], false);
    assert_eq!(reopened["tracks"][1]["selected"], true);
    ok(&["copy", session, "clipboard.qwave", "--end-frame", "2"]);
    ok(&["edit", session, "silence", "--end-frame", "2"]);
    ok(&["export", session, "edited.wav"]);
    let mut edited = initial.clone();
    edited[1] = 0.015625;
    edited[3] = 0.03125;
    assert_eq!(samples(dir, "edited.wav"), edited);
    ok(&["paste", session, "clipboard.qwave", "--end-frame", "2"]);
    ok(&["export", session, "restored.wav"]);
    assert_eq!(samples(dir, "restored.wav"), initial);
    let wave = ok(&["waveform", session, "--track", &ids[0], "--buckets", "1"]);
    assert_eq!(wave["tracks"][0]["peaks"][0]["max"], 0.5);
    let before = std::fs::read(dir.join(session)).unwrap();
    invoke(dir, &["remove", session, "--track", "99999"], false);
    assert_eq!(std::fs::read(dir.join(session)).unwrap(), before);
    ok(&[
        "remove",
        session,
        "--track",
        &format!("{},{}", ids[2], ids[3]),
    ]);
    ok(&["expand", session, "--all"]);
    let trimmed = ok(&[
        "edit",
        session,
        "trim",
        "--all",
        "--start-frame",
        "1",
        "--end-frame",
        "3",
    ]);
    assert_eq!(trimmed["tracks"].as_array().unwrap().len(), 2);
    assert!(
        trimmed["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["frames"] == 2 && t["collapsed"] == false)
    );
}

#[test]
fn failed_batch_import_leaves_persisted_document_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fixture(dir, "valid.wav", 0.125, -0.125);
    let path = "start.qwave";
    invoke(dir, &["create", path], true);
    let original = std::fs::read(dir.join(path)).unwrap();
    invoke(dir, &["import", path, "valid.wav", "not-here.wav"], false);
    assert_eq!(std::fs::read(dir.join(path)).unwrap(), original);
    std::fs::write(dir.join("notes"), "not a project").unwrap();
    invoke(dir, &["create", "notes"], false);
    assert_eq!(std::fs::read(dir.join("notes")).unwrap(), b"not a project");
}

#[test]
fn cuts_and_pastes_into_new_empty_lanes_without_changing_the_other_source_channel() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fixture(dir, "duet.wav", 0.125, -0.0625);
    let ok = |args: &[&str]| invoke(dir, args, true);
    let file = "arrangement.qwave";
    ok(&["create", file]);
    ok(&["import", file, "duet.wav"]);
    ok(&[
        "cut",
        file,
        "vocal.qwave",
        "--track",
        "2",
        "--end-frame",
        "2",
    ]);
    let state = ok(&["add", file, "--name", "Insert"]);
    let lane = &state["tracks"][2];
    assert_eq!(lane["frames"], 0);
    assert_eq!(lane["selected"], true);
    assert_eq!(lane["centered"], true);
    let state = ok(&["paste", file, "vocal.qwave", "--start-frame", "2"]);
    assert_eq!(state["tracks"][0]["frames"], 4);
    assert_eq!(state["tracks"][1]["frames"], 2);
    assert_eq!(state["tracks"][2]["frames"], 4);
    let wave = ok(&["waveform", file, "--buckets", "4"]);
    let peaks = wave["tracks"][0]["peaks"].as_array().unwrap();
    assert_eq!(
        peaks
            .iter()
            .map(|p| p["max"].as_f64().unwrap())
            .collect::<Vec<_>>(),
        [0., 0., -0.0625, -0.125]
    );
}

#[test]
fn export_range_respects_processing_and_solo() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fixture(dir, "source.wav", 0.125, -0.0625);
    let ok = |args: &[&str]| invoke(dir, args, true);
    let path = "session.qwave";
    ok(&["create", path]);
    ok(&["import", path, "source.wav"]);
    ok(&[
        "edit",
        path,
        "fade-in",
        "--start-frame",
        "1",
        "--end-frame",
        "4",
    ]);
    ok(&["monitor", path, "solo", "--track", "1"]);
    let result = ok(&[
        "export",
        path,
        "part.wav",
        "--start-frame",
        "2",
        "--end-frame",
        "4",
    ]);
    assert_eq!(result["mix"]["frames"], 2);
    assert_eq!(samples(dir, "part.wav"), [0.1875, 0., 0.5, 0.]);
    invoke(
        dir,
        &["export", path, "bad.wav", "--start-frame", "4"],
        false,
    );
    assert!(!dir.join("bad.wav").exists());
}
