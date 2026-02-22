//! # 审计报告模块
//!
//! 支持 JSON/CSV 报告输出与断点续跑加载。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use csv::Writer;
use serde::{Deserialize, Serialize};

use crate::app::error::AppError;
use crate::app::ffmpeg::{ConversionResult, ConversionStatus};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportSummary {
    pub total: usize,
    pub success: usize,
    pub failed: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub generated_at_unix_secs: u64,
    pub summary: ReportSummary,
    pub entries: Vec<ConversionResult>,
}

#[derive(Debug, Serialize)]
struct CsvRecord {
    input: String,
    output: String,
    status: String,
    attempts: u32,
    duration_ms: u128,
    error: String,
}

impl AuditReport {
    pub fn from_results(entries: Vec<ConversionResult>) -> Self {
        let success = entries
            .iter()
            .filter(|r| r.status == ConversionStatus::Success)
            .count();
        let failed = entries
            .iter()
            .filter(|r| r.status == ConversionStatus::Failure)
            .count();
        let skipped = entries
            .iter()
            .filter(|r| r.status == ConversionStatus::Skipped)
            .count();

        let generated_at_unix_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());

        Self {
            generated_at_unix_secs,
            summary: ReportSummary {
                total: entries.len(),
                success,
                failed,
                skipped,
            },
            entries,
        }
    }
}

pub fn write_json_report(path: &Path, report: &AuditReport) -> Result<(), AppError> {
    ensure_parent_dir(path)?;
    let content = serde_json::to_string_pretty(report)?;
    fs::write(path, content)?;
    Ok(())
}

pub fn write_csv_report(path: &Path, entries: &[ConversionResult]) -> Result<(), AppError> {
    ensure_parent_dir(path)?;
    let mut writer = Writer::from_path(path)?;

    for entry in entries {
        let record = CsvRecord {
            input: entry.input.display().to_string(),
            output: entry.output.display().to_string(),
            status: match entry.status {
                ConversionStatus::Success => "success".to_string(),
                ConversionStatus::Failure => "failure".to_string(),
                ConversionStatus::Skipped => "skipped".to_string(),
            },
            attempts: entry.attempts,
            duration_ms: entry.duration_ms,
            error: entry.error.clone().unwrap_or_default(),
        };
        writer.serialize(record)?;
    }
    writer.flush()?;
    Ok(())
}

pub fn load_successful_inputs(path: &Path) -> Result<HashSet<PathBuf>, AppError> {
    let content = fs::read_to_string(path)?;
    let report: AuditReport = serde_json::from_str(&content)
        .map_err(|e| AppError::Report(format!("解析 JSON 报告失败（{}）: {e}", path.display())))?;

    let mut successful = HashSet::new();
    for entry in report.entries {
        if entry.status == ConversionStatus::Success {
            successful.insert(entry.input);
        }
    }
    Ok(successful)
}

fn ensure_parent_dir(path: &Path) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}
