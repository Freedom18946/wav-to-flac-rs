//! # FFmpeg 交互模块
//!
//! 封装 FFmpeg 调用、重试、超时与并发控制。

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use indicatif::{ParallelProgressIterator, ProgressBar, ProgressStyle};
use log::{debug, error, info};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use wait_timeout::ChildExt;

use crate::app::error::AppError;

#[derive(Debug, Clone)]
pub struct ConversionOptions {
    pub compression_level: u8,
    pub overwrite: bool,
    pub reject_symlink: bool,
    pub timeout: Option<Duration>,
    pub retries: u32,
    pub jobs: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversionStatus {
    Success,
    Failure,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionResult {
    pub input: PathBuf,
    pub output: PathBuf,
    pub status: ConversionStatus,
    pub attempts: u32,
    pub duration_ms: u128,
    pub error: Option<String>,
}

pub fn check_ffmpeg_exists() -> Result<(), AppError> {
    info!("正在检查 FFmpeg 环境...");
    let status = Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    match status {
        Ok(s) if s.success() => {
            info!("FFmpeg 环境正常。");
            Ok(())
        }
        _ => {
            error!("FFmpeg 未找到或执行失败。");
            Err(AppError::FfmpegNotFound)
        }
    }
}

pub fn convert_files_to_flac(
    files: &[PathBuf],
    options: &ConversionOptions,
) -> Vec<ConversionResult> {
    info!("\n--- 开始并行转换 (jobs: {}) ---", options.jobs);

    let pb = ProgressBar::new(files.len() as u64);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} ({percent}%)")
            .unwrap()
            .progress_chars("#>-"),
    );

    match rayon::ThreadPoolBuilder::new()
        .num_threads(options.jobs)
        .build()
    {
        Ok(pool) => pool.install(|| {
            files
                .par_iter()
                .progress_with(pb)
                .map(|input_path| convert_one_file(input_path, options))
                .collect()
        }),
        Err(e) => {
            error!("创建线程池失败（{}），回退到全局线程池。", e);
            files
                .par_iter()
                .progress_with(pb)
                .map(|input_path| convert_one_file(input_path, options))
                .collect()
        }
    }
}

fn convert_one_file(input_path: &Path, options: &ConversionOptions) -> ConversionResult {
    let output_path = input_path.with_extension("flac");
    let start = Instant::now();

    if options.reject_symlink {
        match fs::symlink_metadata(&output_path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return ConversionResult {
                    input: input_path.to_path_buf(),
                    output: output_path,
                    status: ConversionStatus::Failure,
                    attempts: 0,
                    duration_ms: start.elapsed().as_millis(),
                    error: Some("输出路径是符号链接，已拒绝写入".to_string()),
                };
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return ConversionResult {
                    input: input_path.to_path_buf(),
                    output: output_path,
                    status: ConversionStatus::Failure,
                    attempts: 0,
                    duration_ms: start.elapsed().as_millis(),
                    error: Some(format!("读取输出路径元数据失败: {err}")),
                };
            }
        }
    }

    if !options.overwrite && output_path.exists() {
        return ConversionResult {
            input: input_path.to_path_buf(),
            output: output_path,
            status: ConversionStatus::Skipped,
            attempts: 0,
            duration_ms: start.elapsed().as_millis(),
            error: Some("输出文件已存在（no-overwrite）".to_string()),
        };
    }

    let max_attempts = options.retries.saturating_add(1);
    let mut last_error: Option<String> = None;

    for attempt in 1..=max_attempts {
        debug!(
            "准备转换: {} -> {} (压缩级别: {}, attempt: {attempt}/{max_attempts})",
            input_path.display(),
            output_path.display(),
            options.compression_level
        );

        match run_ffmpeg_once(input_path, &output_path, options) {
            Ok(()) => {
                return ConversionResult {
                    input: input_path.to_path_buf(),
                    output: output_path,
                    status: ConversionStatus::Success,
                    attempts: attempt,
                    duration_ms: start.elapsed().as_millis(),
                    error: None,
                };
            }
            Err(err) => {
                last_error = Some(err);
                if attempt < max_attempts {
                    debug!(
                        "转换失败，将重试: {} (attempt: {attempt}/{max_attempts})",
                        input_path.display()
                    );
                }
            }
        }
    }

    ConversionResult {
        input: input_path.to_path_buf(),
        output: output_path,
        status: ConversionStatus::Failure,
        attempts: max_attempts,
        duration_ms: start.elapsed().as_millis(),
        error: last_error,
    }
}

fn run_ffmpeg_once(
    input_path: &Path,
    output_path: &Path,
    options: &ConversionOptions,
) -> Result<(), String> {
    let overwrite_flag = if options.overwrite { "-y" } else { "-n" };
    let level_str = options.compression_level.to_string();

    let mut child = Command::new("ffmpeg")
        .arg("-i")
        .arg(input_path)
        .arg(overwrite_flag)
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-map_metadata")
        .arg("0")
        .arg("-c:a")
        .arg("flac")
        .arg("-compression_level")
        .arg(level_str)
        .arg(output_path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动 ffmpeg 失败: {e}"))?;

    let status = if let Some(timeout) = options.timeout {
        match child
            .wait_timeout(timeout)
            .map_err(|e| format!("等待 ffmpeg 失败: {e}"))?
        {
            Some(status) => status,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                let mut stderr_text = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    let _ = stderr.read_to_string(&mut stderr_text);
                }
                let timeout_msg = format!("ffmpeg 超时（>{} 秒）", timeout.as_secs());
                if stderr_text.trim().is_empty() {
                    return Err(timeout_msg);
                }
                return Err(format!("{timeout_msg}; stderr: {}", stderr_text.trim()));
            }
        }
    } else {
        child.wait().map_err(|e| format!("等待 ffmpeg 失败: {e}"))?
    };

    let mut stderr_text = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut stderr_text);
    }

    if status.success() {
        return Ok(());
    }

    if stderr_text.trim().is_empty() {
        Err(format!("ffmpeg 非零退出: {status}"))
    } else {
        Err(stderr_text.trim().to_string())
    }
}
