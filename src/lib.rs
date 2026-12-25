//! Scanning, conversion, restart and source cleanup orchestration.

pub mod app;

use std::collections::BTreeMap;
use std::io::{self, IsTerminal};

use log::{error, info};

use app::config::{canonicalize_dir, CliArgs};
use app::error::AppError;
use app::ffmpeg::{check_ffmpeg_exists, convert_batch, remove_verified_source, ConversionStatus};
use app::files::{compile_glob_set, find_wav_files, prompt_delete_confirmation};
use app::interaction::{get_compression_level, get_user_input_path};
use app::report::{load_checkpoints, CleanupEntry, ReportSummary, Reports, RunReport};

pub fn run(cli: CliArgs) -> Result<(), AppError> {
    cli.validate()?;

    let root = canonicalize_dir(match &cli.input {
        Some(path) => path.clone(),
        None => get_user_input_path()?,
    })?;
    let compression = match cli.compression {
        Some(level) => level,
        None if cli.input.is_some() => cli.resolve_compression(),
        None => get_compression_level()?,
    };

    let options = cli.to_scan_options(
        compile_glob_set(&cli.include_globs)?,
        compile_glob_set(&cli.exclude_globs)?,
    );
    let scan = find_wav_files(&root, &options)?;
    info!(
        "扫描结果: 匹配 {} 个 WAV，过滤 {} 个，遍历错误 {} 个",
        scan.files.len(),
        scan.filtered_out,
        scan.walk_errors.len()
    );

    let resume = cli.resolve_resume_source();
    let previous = resume
        .as_deref()
        .map(|path| load_checkpoints(path, cli.resume_from.is_none()))
        .transpose()?
        .unwrap_or_default();
    let reports = Reports::prepare(
        cli.report_json.as_deref(),
        cli.report_csv.as_deref(),
        resume.as_deref(),
        &scan.files,
    )?;
    if !scan.files.is_empty() {
        check_ffmpeg_exists()?;
    }

    let completed = convert_batch(
        &scan.files,
        &cli.to_conversion_options(compression),
        &previous,
    );
    let mut checkpoints: BTreeMap<_, _> = previous.into_iter().collect();
    let mut entries = Vec::with_capacity(completed.len());
    let mut candidates = Vec::new();
    for item in completed {
        if let Some(checkpoint) = item.checkpoint {
            checkpoints.insert(checkpoint.input.clone(), checkpoint);
        }
        if let Some(verified) = item.verified {
            candidates.push((entries.len(), verified));
        }
        let entry = item.result;
        match entry.status {
            ConversionStatus::Success => info!(
                "成功: {} -> {}",
                entry.input.display(),
                entry.output.display()
            ),
            ConversionStatus::Failure => error!(
                "失败: {}: {}",
                entry.input.display(),
                entry.error.as_deref().unwrap_or_default()
            ),
            ConversionStatus::Skipped => info!(
                "跳过: {}: {}",
                entry.input.display(),
                entry.error.as_deref().unwrap_or_default()
            ),
        }
        entries.push(entry);
    }

    let mut report = RunReport {
        entries: &entries,
        checkpoints: &checkpoints,
        scan_errors: &scan.walk_errors,
        cleanup: &[],
        cleanup_pending: !candidates.is_empty()
            && (cli.delete_source || (cli.input.is_none() && io::stdin().is_terminal())),
    };
    reports.write(&scan.files, &report)?;

    let mut cleanup = Vec::new();
    let mut cleanup_failed = 0;
    if report.cleanup_pending {
        if confirms_cleanup(&cli)? {
            for (index, verified) in candidates {
                let checkpoint = &checkpoints[&entries[index].input];
                let (status, reason) = match remove_verified_source(&verified, checkpoint) {
                    Ok(true) => ("deleted", None),
                    Ok(false) => ("retained", Some("源 WAV 的容器或元数据无法完整归档".into())),
                    Err(err) => ("failure", Some(err)),
                };
                if let Some(reason) = &reason {
                    cleanup_failed += 1;
                    error!(
                        "保留或清理源文件失败: {}: {reason}",
                        checkpoint.input.display()
                    );
                } else {
                    info!("已删除源文件: {}", checkpoint.input.display());
                }
                cleanup.push(CleanupEntry {
                    input: checkpoint.input.clone(),
                    status,
                    error: reason,
                });
            }
        }
        report.cleanup = &cleanup;
        report.cleanup_pending = false;
        reports.write(&scan.files, &report)?;
    }

    let summary = ReportSummary::count(&entries);
    info!(
        "总计: {} 个成功，{} 个失败，{} 个跳过",
        summary.success, summary.failed, summary.skipped
    );

    if summary.failed != 0 || !scan.walk_errors.is_empty() || cleanup_failed != 0 {
        return Err(AppError::Incomplete {
            conversion: summary.failed,
            scan: scan.walk_errors.len(),
            cleanup: cleanup_failed,
        });
    }
    Ok(())
}

fn confirms_cleanup(cli: &CliArgs) -> Result<bool, AppError> {
    if cli.delete_source || cli.yes {
        return Ok(true);
    }
    let mut reader = io::stdin().lock();
    let mut writer = io::stdout().lock();
    Ok(prompt_delete_confirmation(&mut reader, &mut writer)?)
}
