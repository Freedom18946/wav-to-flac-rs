use std::fs;
use std::io::{Cursor, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::tempdir;
use wav_to_flac_rs::app::{
    ffmpeg::{
        check_ffmpeg_exists, convert_files_to_flac, ConversionOptions, ConversionResult,
        ConversionStatus,
    },
    files::{compile_glob_set, find_wav_files, prompt_delete_confirmation, ScanOptions},
    report::{load_successful_inputs, write_json_report, AuditReport},
};

fn get_fixture_path() -> PathBuf {
    Path::new("tests/fixtures/sample.wav").to_path_buf()
}

fn ensure_fixture_exists() {
    let fixture_path = get_fixture_path();
    assert!(
        fixture_path.exists(),
        "测试样本文件 '{}' 不存在！请运行 'ffmpeg -f lavfi -i anullsrc=r=44100:cl=mono -t 1 -c:a pcm_s16le {}' 来生成它。",
        fixture_path.display(),
        fixture_path.display()
    );
}

fn base_scan_options() -> ScanOptions {
    ScanOptions {
        strict_walk: true,
        include_set: None,
        exclude_set: None,
        min_size_bytes: None,
        max_size_bytes: None,
    }
}

fn base_conversion_options() -> ConversionOptions {
    ConversionOptions {
        compression_level: 8,
        overwrite: false,
        reject_symlink: true,
        timeout: None,
        retries: 0,
        jobs: 1,
    }
}

#[test]
fn test_find_wav_files_case_insensitive_and_size_filter() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let sub = root.join("sub");
    fs::create_dir(&sub).unwrap();

    let small = root.join("small.wav");
    let big_upper = sub.join("big.WAV");
    let txt = root.join("note.txt");
    fs::write(&small, "123").unwrap();
    fs::write(&big_upper, "1234567890").unwrap();
    fs::write(&txt, "x").unwrap();

    let mut options = base_scan_options();
    options.min_size_bytes = Some(5);

    let outcome = find_wav_files(root, &options).unwrap();
    assert_eq!(outcome.files.len(), 1);
    assert_eq!(outcome.files[0], big_upper);
}

#[test]
fn test_find_wav_files_include_and_exclude_glob() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("keep")).unwrap();
    fs::create_dir(root.join("drop")).unwrap();

    let keep_file = root.join("keep").join("a.wav");
    let excluded_file = root.join("keep").join("exclude_me.wav");
    let drop_file = root.join("drop").join("b.wav");
    fs::write(&keep_file, "1").unwrap();
    fs::write(&excluded_file, "1").unwrap();
    fs::write(&drop_file, "1").unwrap();

    let include = compile_glob_set(&["keep/*.wav".to_string()]).unwrap();
    let exclude = compile_glob_set(&["keep/exclude_*".to_string()]).unwrap();
    let options = ScanOptions {
        strict_walk: true,
        include_set: include,
        exclude_set: exclude,
        min_size_bytes: None,
        max_size_bytes: None,
    };

    let outcome = find_wav_files(root, &options).unwrap();
    assert_eq!(outcome.files, vec![keep_file]);
}

#[test]
fn test_no_overwrite_skips_existing_output() {
    if check_ffmpeg_exists().is_err() {
        println!("警告: 未找到 ffmpeg，跳过转换测试。");
        return;
    }
    ensure_fixture_exists();

    let dir = tempdir().unwrap();
    let wav_file = dir.path().join("sample.wav");
    let flac_file = dir.path().join("sample.flac");
    fs::copy(get_fixture_path(), &wav_file).unwrap();
    fs::write(&flac_file, "existing").unwrap();

    let options = base_conversion_options();
    let results = convert_files_to_flac(std::slice::from_ref(&wav_file), &options);

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, ConversionStatus::Skipped);
    assert!(results[0]
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("no-overwrite"));
    assert_eq!(fs::read_to_string(&flac_file).unwrap(), "existing");
}

#[test]
fn test_reject_symlink_output() {
    if check_ffmpeg_exists().is_err() {
        println!("警告: 未找到 ffmpeg，跳过转换测试。");
        return;
    }
    ensure_fixture_exists();

    let dir = tempdir().unwrap();
    let wav_file = dir.path().join("sample.wav");
    let flac_file = dir.path().join("sample.flac");
    let target = dir.path().join("sensitive.txt");
    fs::copy(get_fixture_path(), &wav_file).unwrap();
    fs::write(&target, "SECRET").unwrap();

    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &flac_file).unwrap();
    #[cfg(windows)]
    if let Err(err) = std::os::windows::fs::symlink_file(&target, &flac_file) {
        if err.raw_os_error() == Some(1314) {
            eprintln!("跳过 Windows 符号链接测试，当前帐户缺少创建权限");
            return;
        }
        panic!("创建测试符号链接失败: {err}");
    }

    let mut options = base_conversion_options();
    options.overwrite = true;

    let results = convert_files_to_flac(std::slice::from_ref(&wav_file), &options);
    assert_eq!(results[0].status, ConversionStatus::Failure);
    assert_eq!(results[0].attempts, 0);
    assert!(results[0]
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("符号链接"));
    assert_eq!(fs::read_to_string(&target).unwrap(), "SECRET");
}

#[test]
fn test_conversion_failure_retries_count() {
    if check_ffmpeg_exists().is_err() {
        println!("警告: 未找到 ffmpeg，跳过转换测试。");
        return;
    }

    let dir = tempdir().unwrap();
    let invalid_wav_path = dir.path().join("invalid.wav");
    fs::write(&invalid_wav_path, "this is not a valid wav file").unwrap();

    let mut options = base_conversion_options();
    options.overwrite = true;
    options.retries = 2;

    let results = convert_files_to_flac(std::slice::from_ref(&invalid_wav_path), &options);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, ConversionStatus::Failure);
    assert_eq!(results[0].attempts, 3);
}

#[test]
fn test_timeout_fails_conversion() {
    if check_ffmpeg_exists().is_err() {
        println!("警告: 未找到 ffmpeg，跳过转换测试。");
        return;
    }
    ensure_fixture_exists();

    let dir = tempdir().unwrap();
    let wav_file = dir.path().join("sample.wav");
    fs::copy(get_fixture_path(), &wav_file).unwrap();

    let mut options = base_conversion_options();
    options.overwrite = true;
    options.timeout = Some(Duration::from_nanos(1));

    let results = convert_files_to_flac(std::slice::from_ref(&wav_file), &options);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, ConversionStatus::Failure);
}

#[test]
fn test_prompt_delete_confirmation() {
    let mut writer = Vec::new();
    let mut yes_input = Cursor::new(b"y\n".to_vec());
    assert!(prompt_delete_confirmation(&mut yes_input, &mut writer).unwrap());

    let mut writer = Vec::new();
    let mut no_input = Cursor::new(b"n\n".to_vec());
    assert!(!prompt_delete_confirmation(&mut no_input, &mut writer).unwrap());

    let mut writer = Vec::new();
    let mut invalid_then_no = Cursor::new(b"oops\nn\n".to_vec());
    let decision = prompt_delete_confirmation(&mut invalid_then_no, &mut writer).unwrap();
    assert!(!decision);
    let output = String::from_utf8(writer).unwrap();
    assert!(output.contains("请输入 y 或 n"));

    let mut writer = Vec::new();
    let mut eof_input = Cursor::new(Vec::<u8>::new());
    let err = prompt_delete_confirmation(&mut eof_input, &mut writer).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
}

#[test]
fn test_report_resume_loads_success_only() {
    let dir = tempdir().unwrap();
    let report_path = dir.path().join("report.json");

    let success_input = dir.path().join("ok.wav");
    let failure_input = dir.path().join("fail.wav");
    let entries = vec![
        ConversionResult {
            input: success_input.clone(),
            output: success_input.with_extension("flac"),
            status: ConversionStatus::Success,
            attempts: 1,
            duration_ms: 10,
            error: None,
        },
        ConversionResult {
            input: failure_input.clone(),
            output: failure_input.with_extension("flac"),
            status: ConversionStatus::Failure,
            attempts: 2,
            duration_ms: 20,
            error: Some("x".to_string()),
        },
    ];

    let report = AuditReport::from_results(entries);
    write_json_report(&report_path, &report).unwrap();
    let loaded = load_successful_inputs(&report_path).unwrap();

    assert!(loaded.contains(&success_input));
    assert!(!loaded.contains(&failure_input));
}
