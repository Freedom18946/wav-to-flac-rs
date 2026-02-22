//! # WAV to FLAC Converter Pro - 核心库
//!
//! 负责组装参数、扫描、转换、报告与清理流程。

pub mod app;

use std::collections::HashSet;
use std::io;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use log::{debug, error, info, warn};

use crate::app::config::{canonicalize_dir, CliArgs};
use crate::app::error::AppError;
use crate::app::ffmpeg::{
    check_ffmpeg_exists, convert_files_to_flac, ConversionResult, ConversionStatus,
};
use crate::app::files::{
    compile_glob_set, delete_wav_files, find_wav_files, prompt_delete_confirmation,
};
use crate::app::interaction::{get_compression_level, get_user_input_path};
use crate::app::report::{
    load_successful_inputs, write_csv_report, write_json_report, AuditReport,
};

pub fn run(cli: CliArgs) -> Result<(), AppError> {
    cli.validate()?;
    check_ffmpeg_exists()?;

    let root_input_path = match &cli.input {
        Some(path) => path.clone(),
        None => get_user_input_path()?,
    };
    let root_path = canonicalize_dir(root_input_path)?;

    let compression_level = match cli.compression {
        Some(level) => level,
        None if cli.input.is_some() => {
            let default_level = cli.resolve_compression();
            info!("未指定压缩级别，使用默认值 {default_level}。");
            default_level
        }
        None => get_compression_level()?,
    };

    let include_set = compile_glob_set(&cli.include_globs)?;
    let exclude_set = compile_glob_set(&cli.exclude_globs)?;
    let scan_options = cli.to_scan_options(include_set, exclude_set);

    let scan_outcome = find_wav_files(&root_path, &scan_options)?;
    let mut wav_files = scan_outcome.files;
    info!(
        "扫描结果: 共匹配 {} 个 WAV，过滤掉 {} 个，遍历错误 {} 个",
        wav_files.len(),
        scan_outcome.filtered_out,
        scan_outcome.walk_errors.len()
    );

    let mut results: Vec<ConversionResult> = Vec::new();

    let resume_source = cli.resolve_resume_source();
    let resume_success_set = match resume_source {
        Some(ref path) => {
            let loaded = load_successful_inputs(path)?;
            info!(
                "断点续跑: 从 {} 加载到 {} 个历史成功项",
                path.display(),
                loaded.len()
            );
            loaded
        }
        None => HashSet::new(),
    };

    if !resume_success_set.is_empty() {
        let mut retained_files = Vec::with_capacity(wav_files.len());
        for input in wav_files {
            if resume_success_set.contains(&input) {
                results.push(ConversionResult {
                    input: input.clone(),
                    output: input.with_extension("flac"),
                    status: ConversionStatus::Skipped,
                    attempts: 0,
                    duration_ms: 0,
                    error: Some("断点续跑：历史报告中已成功，跳过".to_string()),
                });
            } else {
                retained_files.push(input);
            }
        }
        wav_files = retained_files;
    }

    if wav_files.is_empty() {
        warn!("没有需要转换的文件。");
    } else {
        info!("成功找到 {} 个待转换文件，准备开始转换...", wav_files.len());
        let conversion_options = cli.to_conversion_options(compression_level);
        let mut converted = convert_files_to_flac(&wav_files, &conversion_options);
        results.append(&mut converted);
    }

    log_conversion_summary(&results);
    write_reports_if_requested(&cli, &results)?;
    maybe_cleanup_sources(&cli, &results)?;

    info!("\n程序执行完毕。");
    Ok(())
}

fn log_conversion_summary(results: &[ConversionResult]) {
    info!("\n--- 转换结果报告 ---");
    for result in results {
        match result.status {
            ConversionStatus::Success => {
                debug!(
                    "[+] 成功: {} -> {} (attempts: {}, {} ms)",
                    result.input.display(),
                    result.output.display(),
                    result.attempts,
                    result.duration_ms
                );
            }
            ConversionStatus::Failure => {
                error!(
                    "[-] 失败: {}\n    原因: {}",
                    result.input.display(),
                    result.error.as_deref().unwrap_or("未知错误")
                );
            }
            ConversionStatus::Skipped => {
                info!(
                    "[=] 跳过: {} ({})",
                    result.input.display(),
                    result.error.as_deref().unwrap_or("无")
                );
            }
        }
    }

    let success = results
        .iter()
        .filter(|r| r.status == ConversionStatus::Success)
        .count();
    let failed = results
        .iter()
        .filter(|r| r.status == ConversionStatus::Failure)
        .count();
    let skipped = results
        .iter()
        .filter(|r| r.status == ConversionStatus::Skipped)
        .count();

    info!(
        "\n总计: {} 个成功, {} 个失败, {} 个跳过。",
        success, failed, skipped
    );
}

fn write_reports_if_requested(cli: &CliArgs, results: &[ConversionResult]) -> Result<(), AppError> {
    if cli.report_json.is_none() && cli.report_csv.is_none() {
        return Ok(());
    }

    let report = AuditReport::from_results(results.to_vec());
    if let Some(path) = &cli.report_json {
        write_json_report(path, &report)?;
        info!("已写入 JSON 报告: {}", path.display());
    }
    if let Some(path) = &cli.report_csv {
        write_csv_report(path, results)?;
        info!("已写入 CSV 报告: {}", path.display());
    }

    Ok(())
}

fn maybe_cleanup_sources(cli: &CliArgs, results: &[ConversionResult]) -> Result<(), AppError> {
    let successful_sources: Vec<PathBuf> = results
        .iter()
        .filter(|r| r.status == ConversionStatus::Success)
        .map(|r| r.input.clone())
        .collect();

    if successful_sources.is_empty() {
        warn!("没有成功转换的文件，跳过源文件清理。");
        return Ok(());
    }

    let should_delete = if cli.delete_source || cli.yes {
        true
    } else if io::stdin().is_terminal() {
        let stdin = io::stdin();
        let mut reader = stdin.lock();
        let stdout = io::stdout();
        let mut writer = stdout.lock();
        prompt_delete_confirmation(&mut reader, &mut writer)?
    } else {
        false
    };

    if should_delete {
        let summary = delete_wav_files(&successful_sources)?;
        info!(
            "清理完成: 删除 {}, 不存在 {}, 失败 {}",
            summary.deleted, summary.missing, summary.failed
        );
    } else {
        info!("未删除任何源文件。");
    }

    Ok(())
}

#[allow(dead_code)]
fn _is_under_root(path: &Path, root: &Path) -> bool {
    path.starts_with(root)
}
