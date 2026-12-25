//! # 命令行参数与运行配置
//!
//! 集中定义 CLI 参数，供 `main` 和 `lib` 使用。

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use clap::{ArgAction, Parser};

use crate::app::error::AppError;
use crate::app::ffmpeg::ConversionOptions;
use crate::app::files::ScanOptions;

const DEFAULT_COMPRESSION_LEVEL: u8 = 8;

#[derive(Parser, Debug, Clone)]
#[command(
    name = "wav-to-flac-rs",
    version,
    about = "批量将 WAV 转为 FLAC（安全默认）"
)]
pub struct CliArgs {
    /// 扫描目录（不传则进入交互输入）
    #[arg(long, value_name = "DIR")]
    pub input: Option<PathBuf>,

    /// FLAC 压缩级别 (0-12)
    #[arg(long, value_name = "LEVEL", value_parser = clap::value_parser!(u8).range(0..=12))]
    pub compression: Option<u8>,

    /// 默认 true：不覆盖已存在输出文件。可传 `--no-overwrite false` 关闭。
    #[arg(long, default_value_t = true, action = ArgAction::Set, value_name = "BOOL")]
    pub no_overwrite: bool,

    /// 默认 true：拒绝写入到符号链接输出路径。可传 `--reject-symlink false` 关闭。
    #[arg(long, default_value_t = true, action = ArgAction::Set, value_name = "BOOL")]
    pub reject_symlink: bool,

    /// 默认 true：目录遍历遇错则失败。可传 `--strict-walk false` 关闭。
    #[arg(long, default_value_t = true, action = ArgAction::Set, value_name = "BOOL")]
    pub strict_walk: bool,

    /// 并发任务数（默认使用可用 CPU 数）
    #[arg(long, value_name = "N")]
    pub jobs: Option<usize>,

    /// 单文件总时限，含转换、校验和重试（秒）
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..))]
    pub timeout_seconds: Option<u64>,

    /// 失败重试次数（例如 2 表示最多尝试 3 次）
    #[arg(long, default_value_t = 0, value_name = "N")]
    pub retry: u32,

    /// 仅包含匹配这些 glob 的文件（可多次指定）
    #[arg(long = "include-glob", value_name = "GLOB")]
    pub include_globs: Vec<String>,

    /// 排除匹配这些 glob 的文件（可多次指定）
    #[arg(long = "exclude-glob", value_name = "GLOB")]
    pub exclude_globs: Vec<String>,

    /// 仅处理不小于该大小的文件（字节）
    #[arg(long, value_name = "BYTES")]
    pub min_size_bytes: Option<u64>,

    /// 仅处理不大于该大小的文件（字节）
    #[arg(long, value_name = "BYTES")]
    pub max_size_bytes: Option<u64>,

    /// 删除样本和元数据均已验证并完整归档的源 WAV
    #[arg(long, default_value_t = false)]
    pub delete_source: bool,

    /// 自动同意交互模式中的删除确认
    #[arg(long, default_value_t = false)]
    pub yes: bool,

    /// 输出 JSON 审计报告
    #[arg(long, value_name = "PATH")]
    pub report_json: Option<PathBuf>,

    /// 输出 CSV 审计报告
    #[arg(long, value_name = "PATH")]
    pub report_csv: Option<PathBuf>,

    /// 从历史 JSON 报告加载成功项并跳过（断点续跑）
    #[arg(long, value_name = "PATH")]
    pub resume_from: Option<PathBuf>,

    /// 使用 `--report-json` 作为断点续跑来源
    #[arg(long, default_value_t = false)]
    pub resume: bool,
}

impl CliArgs {
    pub fn validate(&self) -> Result<(), AppError> {
        if self.compression.is_some_and(|level| level > 12)
            || self.timeout_seconds == Some(0)
            || self.retry == u32::MAX
        {
            return Err(AppError::Config("压缩级别、超时或重试次数无效".into()));
        }
        if let (Some(min), Some(max)) = (self.min_size_bytes, self.max_size_bytes) {
            if min > max {
                return Err(AppError::Config(
                    "min-size-bytes 不能大于 max-size-bytes".to_string(),
                ));
            }
        }
        if self.jobs == Some(0) {
            return Err(AppError::Config("jobs 必须大于 0".to_string()));
        }
        if self.resume && self.resume_from.is_none() && self.report_json.is_none() {
            return Err(AppError::Config(
                "启用 --resume 时，必须同时提供 --resume-from 或 --report-json".to_string(),
            ));
        }
        Ok(())
    }

    pub fn resolve_compression(&self) -> u8 {
        self.compression.unwrap_or(DEFAULT_COMPRESSION_LEVEL)
    }

    pub fn resolve_jobs(&self) -> usize {
        self.jobs
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
    }

    pub fn resolve_resume_source(&self) -> Option<PathBuf> {
        if let Some(path) = &self.resume_from {
            return Some(path.clone());
        }
        if self.resume {
            return self.report_json.clone();
        }
        None
    }

    pub fn to_scan_options(
        &self,
        include_set: Option<globset::GlobSet>,
        exclude_set: Option<globset::GlobSet>,
    ) -> ScanOptions {
        ScanOptions {
            strict_walk: self.strict_walk,
            include_set,
            exclude_set,
            min_size_bytes: self.min_size_bytes,
            max_size_bytes: self.max_size_bytes,
        }
    }

    pub fn to_conversion_options(&self, compression_level: u8) -> ConversionOptions {
        ConversionOptions {
            compression_level,
            overwrite: !self.no_overwrite,
            reject_symlink: self.reject_symlink,
            timeout: self.timeout_seconds.map(Duration::from_secs),
            retries: self.retry,
            jobs: self.resolve_jobs(),
        }
    }
}

pub fn canonicalize_dir(path: PathBuf) -> Result<PathBuf, io::Error> {
    let path = std::fs::canonicalize(path)?;
    if !std::fs::metadata(&path)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "输入路径必须是目录",
        ));
    }
    Ok(path)
}
