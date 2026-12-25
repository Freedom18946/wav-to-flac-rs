use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use tempfile::tempdir;
use wav_to_flac_rs::app::ffmpeg::check_ffmpeg_exists;

fn cli(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_wav-to-flac-rs"));
    command.arg("--input").arg(root).stdin(Stdio::null());
    command
}

fn run(command: &mut Command) -> Output {
    command.output().unwrap()
}

fn assert_success(output: Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn wav(path: &Path, codec: u16, frames: usize) -> Vec<u8> {
    let mut content = b"WAVEfmt \x10\0\0\0".to_vec();
    content.extend_from_slice(&codec.to_le_bytes());
    content.extend_from_slice(&1u16.to_le_bytes());
    content.extend_from_slice(&44_100u32.to_le_bytes());
    content.extend_from_slice(&176_400u32.to_le_bytes());
    content.extend_from_slice(&4u16.to_le_bytes());
    content.extend_from_slice(&32u16.to_le_bytes());

    let metadata = b"<BWFXML>audit</BWFXML>";
    content.extend_from_slice(b"iXML");
    content.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
    content.extend_from_slice(metadata);
    if metadata.len() % 2 != 0 {
        content.push(0);
    }

    content.extend_from_slice(b"data");
    content.extend_from_slice(&(frames as u32 * 4).to_le_bytes());
    for frame in 0..frames {
        let sample = if codec == 3 {
            0.000_000_001_f32.to_bits()
        } else {
            frame as u32
        };
        content.extend_from_slice(&sample.to_le_bytes());
    }

    let mut wave = b"RIFF".to_vec();
    wave.extend_from_slice(&(content.len() as u32).to_le_bytes());
    wave.extend_from_slice(&content);
    fs::write(path, &wave).unwrap();
    wave
}

#[test]
fn pcm_32_round_trip_preserves_samples_and_wav_metadata() {
    if check_ffmpeg_exists().is_err() {
        return;
    }

    let dir = tempdir().unwrap();
    let source = dir.path().join("source.wav");
    let target = dir.path().join("source.flac");
    let report = dir.path().join("logs/report.json");
    let original = wav(&source, 1, 5120);
    let sample_bytes = &original[original.len() - 5120 * 4..];

    assert_success(run(cli(dir.path())
        .arg("--report-json")
        .arg(&report)
        .arg("--delete-source")));
    assert!(!source.exists());
    let archive = fs::read(&target).unwrap();
    assert!(archive.windows(8).any(|window| window == b"riffiXML"));

    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&target)
        .args(["-c:a", "pcm_s32le", "-f", "s32le", "-"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(decoded.status.success());
    assert_eq!(decoded.stdout, sample_bytes);
    assert_eq!(json(&report)["cleanup"][0]["status"], "deleted");
}

#[test]
fn failed_conversion_keeps_original_and_exits_nonzero() {
    if check_ffmpeg_exists().is_err() {
        return;
    }

    let dir = tempdir().unwrap();
    let floating = dir.path().join("float.wav");
    let truncated = dir.path().join("truncated.wav");
    let report = dir.path().join("report.json");
    wav(&floating, 3, 80);
    let mut damaged = wav(&truncated, 1, 48_000);
    damaged.truncate(damaged.len() - 24_000 * 4);
    fs::write(&truncated, damaged).unwrap();

    let output = run(cli(dir.path())
        .arg("--delete-source")
        .arg("--report-json")
        .arg(&report));
    assert!(!output.status.success());
    assert_eq!(json(&report)["summary"]["failed"], 2);
    for original in [&floating, &truncated] {
        assert!(original.is_file());
        assert!(!original.with_extension("flac").exists());
    }
}

#[test]
fn repeated_resume_checks_output_and_retains_checkpoint() {
    if check_ffmpeg_exists().is_err() {
        return;
    }

    let dir = tempdir().unwrap();
    let source = dir.path().join("source.wav");
    let report = dir.path().join("report.json");
    wav(&source, 1, 80);

    for expected in ["success", "skipped", "skipped"] {
        assert_success(run(cli(dir.path())
            .arg("--report-json")
            .arg(&report)
            .arg("--resume")));
        let contents = json(&report);
        assert_eq!(contents["entries"][0]["status"], expected);
        assert_eq!(contents["checkpoints"].as_array().unwrap().len(), 1);
    }
    wav(&source, 1, 81);
    assert!(!run(cli(dir.path())
        .arg("--report-json")
        .arg(&report)
        .arg("--resume"))
    .status
    .success());
    fs::remove_file(source.with_extension("flac")).unwrap();
    assert_success(run(cli(dir.path())
        .arg("--report-json")
        .arg(&report)
        .arg("--resume")));
    assert_eq!(json(&report)["entries"][0]["status"], "success");

    let mut legacy = json(&report);
    legacy.as_object_mut().unwrap().remove("schema_version");
    legacy.as_object_mut().unwrap().remove("checkpoints");
    fs::write(&report, serde_json::to_vec(&legacy).unwrap()).unwrap();
    for _ in 0..2 {
        assert!(!run(cli(dir.path())
            .arg("--report-json")
            .arg(&report)
            .arg("--resume"))
        .status
        .success());
    }
    assert_success(run(cli(dir.path())
        .arg("--report-json")
        .arg(&report)
        .arg("--resume")
        .args(["--no-overwrite", "false"])));
    assert_eq!(json(&report)["entries"][0]["status"], "success");
}

#[test]
fn rejects_report_aliases_before_writing_media() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("source.wav");
    let target = dir.path().join("source.flac");
    let report = dir.path().join("report");
    let original = wav(&source, 1, 80);

    for destination in [&source, &target, &target.join("report.json")] {
        assert!(!run(cli(dir.path())
            .arg("--report-json")
            .arg(destination)
            .arg("--delete-source"))
        .status
        .success());
        assert!(!target.exists());
        assert_eq!(fs::read(&source).unwrap(), original);
    }
    assert!(!run(cli(dir.path())
        .arg("--report-json")
        .arg(&report)
        .arg("--report-csv")
        .arg(&report))
    .status
    .success());
    assert!(!report.exists());
    assert!(!target.exists());
    assert!(!run(cli(dir.path())
        .arg("--exclude-glob")
        .arg("*.wav")
        .arg("--report-json")
        .arg(&source))
    .status
    .success());
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn empty_csv_has_headers_and_file_input_is_rejected() {
    let dir = tempdir().unwrap();
    let report = dir.path().join("new/report.csv");
    assert_success(run(cli(dir.path()).arg("--report-csv").arg(&report)));
    let mut reader = csv::Reader::from_path(&report).unwrap();
    assert_eq!(
        reader.headers().unwrap().iter().take(2).collect::<Vec<_>>(),
        ["input", "output"]
    );
    assert_eq!(reader.records().count(), 0);

    let source = dir.path().join("source.wav");
    wav(&source, 1, 80);
    assert!(!run(&mut cli(&source)).status.success());
}

#[test]
fn unattended_yes_preserves_source() {
    if check_ffmpeg_exists().is_err() {
        return;
    }
    let dir = tempdir().unwrap();
    let source = dir.path().join("source.wav");
    wav(&source, 1, 80);
    assert_success(run(cli(dir.path()).arg("--yes")));
    assert!(source.is_file() && source.with_extension("flac").is_file());
}

#[test]
fn rejects_duplicate_targets_on_case_sensitive_filesystems() {
    let dir = tempdir().unwrap();
    let lower = dir.path().join("clip.wav");
    let upper = dir.path().join("clip.WAV");
    wav(&lower, 1, 40);
    if upper.exists() || check_ffmpeg_exists().is_err() {
        return;
    }
    wav(&upper, 1, 80);
    let report = dir.path().join("report.json");
    assert!(!run(cli(dir.path())
        .args(["--no-overwrite", "false", "--delete-source"])
        .arg("--report-json")
        .arg(&report))
    .status
    .success());
    assert_eq!(json(&report)["summary"]["failed"], 2);
    assert!(lower.is_file() && upper.is_file());
    assert!(!lower.with_extension("flac").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn json_and_resume_round_trip_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;

    if check_ffmpeg_exists().is_err() {
        return;
    }

    let dir = tempdir().unwrap();
    let source = dir
        .path()
        .join(std::ffi::OsString::from_vec(b"clip_\xff.wav".to_vec()));
    let report = dir.path().join("report.json");
    wav(&source, 1, 80);
    assert_success(run(cli(dir.path())
        .arg("--report-json")
        .arg(&report)
        .arg("--resume")));
    assert!(json(&report)["entries"][0]["input"]["unix_bytes"].is_array());
    assert_success(run(cli(dir.path())
        .arg("--report-json")
        .arg(&report)
        .arg("--resume")));
    assert_eq!(json(&report)["entries"][0]["status"], "skipped");
}

#[cfg(unix)]
#[test]
fn timeout_never_publishes_partial_output_or_replaces_existing_file() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().unwrap();
    let binaries = tempdir().unwrap();
    let stub = binaries.path().join("ffmpeg");
    fs::write(
        &stub,
        b"#!/bin/sh\n\
        [ \"$1\" = '-version' ] && exit 0\n\
        for destination do :; done\n\
        printf 'partial' > \"$destination\"\n\
        exec /bin/sleep 4\n",
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    let path = std::env::join_paths(std::iter::once(binaries.path().to_path_buf()).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
    ))
    .unwrap();

    let source = dir.path().join("source.wav");
    let destination = source.with_extension("flac");
    let report = dir.path().join("report.json");
    wav(&source, 1, 80);

    for original in [None, Some(b"previous complete archive".as_slice())] {
        if let Some(original) = original {
            fs::write(&destination, original).unwrap();
        }
        let output = run(cli(dir.path())
            .env("PATH", &path)
            .args([
                "--no-overwrite",
                "false",
                "--timeout-seconds",
                "1",
                "--retry",
                "2",
            ])
            .arg("--report-json")
            .arg(&report));
        assert!(!output.status.success());
        assert_eq!(json(&report)["entries"][0]["attempts"], 1);
        assert_eq!(fs::read(&destination).ok().as_deref(), original);
        assert!(source.is_file());
        assert!(!dir.path().read_dir().unwrap().flatten().any(|entry| entry
            .file_name()
            .to_string_lossy()
            .starts_with(".wav-to-flac-")));
    }
}
