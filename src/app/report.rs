//! Atomic JSON/CSV reports and verified restart checkpoints.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use csv::Writer;
use serde::{Deserialize, Serialize};

use super::error::AppError;
use super::ffmpeg::{Checkpoint, ConversionResult, ConversionStatus};
use super::paths::{self, report_path, Identity};

const SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportSummary {
    pub total: usize,
    pub success: usize,
    pub failed: usize,
    pub skipped: usize,
}

impl ReportSummary {
    pub(crate) fn count(entries: &[ConversionResult]) -> Self {
        let mut counts = Self {
            total: entries.len(),
            success: 0,
            failed: 0,
            skipped: 0,
        };
        for result in entries {
            match result.status {
                ConversionStatus::Success => counts.success += 1,
                ConversionStatus::Failure => counts.failed += 1,
                ConversionStatus::Skipped => counts.skipped += 1,
            }
        }
        counts
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub generated_at_unix_secs: u64,
    pub summary: ReportSummary,
    pub entries: Vec<ConversionResult>,
}

impl AuditReport {
    pub fn from_results(entries: Vec<ConversionResult>) -> Self {
        Self {
            generated_at_unix_secs: now(),
            summary: ReportSummary::count(&entries),
            entries,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct CleanupEntry {
    #[serde(with = "report_path")]
    pub(crate) input: PathBuf,
    pub(crate) status: &'static str,
    pub(crate) error: Option<String>,
}

pub(crate) struct RunReport<'a> {
    pub(crate) entries: &'a [ConversionResult],
    pub(crate) scan_errors: &'a [String],
    pub(crate) checkpoints: &'a BTreeMap<PathBuf, Checkpoint>,
    pub(crate) cleanup: &'a [CleanupEntry],
    pub(crate) cleanup_pending: bool,
}

#[derive(Serialize)]
struct JsonRunReport<'a> {
    schema_version: u32,
    generated_at_unix_secs: u64,
    summary: ReportSummary,
    entries: &'a [ConversionResult],
    scan_errors: &'a [String],
    checkpoints: Vec<&'a Checkpoint>,
    cleanup: &'a [CleanupEntry],
    cleanup_pending: bool,
}

#[derive(Deserialize)]
struct ResumeReport {
    schema_version: Option<u32>,
    #[serde(default)]
    checkpoints: Vec<Checkpoint>,
    #[serde(rename = "entries")]
    _entries: serde::de::IgnoredAny,
}

pub(crate) fn load_checkpoints(
    path: &Path,
    missing_ok: bool,
) -> Result<HashMap<PathBuf, Checkpoint>, AppError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if missing_ok && err.kind() == io::ErrorKind::NotFound => {
            return Ok(HashMap::new())
        }
        Err(err) => {
            return Err(AppError::Report(format!(
                "读取续跑报告 {} 失败: {err}",
                path.display()
            )))
        }
    };
    let report: ResumeReport = serde_json::from_reader(BufReader::new(file))
        .map_err(|e| AppError::Report(format!("解析 JSON 报告失败（{}）: {e}", path.display())))?;
    match report.schema_version {
        Some(SCHEMA_VERSION) => Ok(report
            .checkpoints
            .into_iter()
            .map(|entry| (entry.input.clone(), entry))
            .collect()),
        None | Some(1) => Ok(load_successful_inputs(path)?
            .into_iter()
            .map(|input| (input.clone(), Checkpoint::unverified(input)))
            .collect()),
        Some(version) => Err(AppError::Report(format!("不支持的续跑报告版本: {version}"))),
    }
}

pub fn load_successful_inputs(path: &Path) -> Result<HashSet<PathBuf>, AppError> {
    let file = BufReader::new(File::open(path)?);
    let report: AuditReport = serde_json::from_reader(file)
        .map_err(|e| AppError::Report(format!("解析 JSON 报告失败（{}）: {e}", path.display())))?;
    Ok(report
        .entries
        .into_iter()
        .filter(|entry| entry.status == ConversionStatus::Success)
        .map(|entry| entry.input)
        .collect())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

pub fn write_json_report(path: &Path, report: &AuditReport) -> Result<(), AppError> {
    atomic_write(path, |file| Ok(serde_json::to_writer_pretty(file, report)?))
}

pub fn write_csv_report(path: &Path, entries: &[ConversionResult]) -> Result<(), AppError> {
    write_csv(path, entries, &[], &[])
}

pub(crate) struct Reports {
    json: Option<ReportDestination>,
    csv: Option<ReportDestination>,
}

struct ReportDestination {
    path: PathBuf,
    anchor: PathBuf,
    identity: Identity,
}

impl ReportDestination {
    fn prepare(path: &Path) -> Result<Self, AppError> {
        let (path, anchor) = paths::prospective(path)?;
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav") || ext.eq_ignore_ascii_case("flac"))
        {
            return Err(AppError::Report(format!(
                "报告路径不能使用媒体扩展名: {}",
                path.display()
            )));
        }
        let identity = paths::identity(&anchor)?;
        Ok(Self {
            path,
            anchor,
            identity,
        })
    }

    fn entry_identity(&self) -> Result<Option<Identity>, AppError> {
        let (resolved, _) = paths::prospective(&self.path)?;
        if resolved != self.path || paths::identity(&self.anchor)? != self.identity {
            return Err(AppError::Report(format!(
                "报告目录发生变化: {}",
                self.path.display()
            )));
        }
        match fs::symlink_metadata(&self.path) {
            Ok(meta) if meta.is_file() => Ok(Some(paths::identity(&self.path)?)),
            Ok(_) => Err(AppError::Report(format!(
                "报告目的地不是普通文件: {}",
                self.path.display()
            ))),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.into()),
        }
    }
}

impl Reports {
    pub(crate) fn prepare(
        json: Option<&Path>,
        csv: Option<&Path>,
        resume: Option<&Path>,
        inputs: &[PathBuf],
    ) -> Result<Self, AppError> {
        let reports = Self {
            json: json.map(ReportDestination::prepare).transpose()?,
            csv: csv.map(ReportDestination::prepare).transpose()?,
        };
        reports.validate(inputs)?;
        if let (Some(csv), Some(resume)) = (&reports.csv, resume) {
            let (source, _) = paths::prospective(resume)?;
            if csv.path == source
                || paths::identity(&source)
                    .is_ok_and(|id| csv.entry_identity().is_ok_and(|target| target == Some(id)))
            {
                return Err(AppError::Report("CSV 报告不能覆盖续跑所用的 JSON".into()));
            }
        }
        Ok(reports)
    }

    fn validate(&self, inputs: &[PathBuf]) -> Result<(), AppError> {
        let mut report_paths = HashSet::new();
        let mut report_ids = HashSet::new();
        for dest in [&self.json, &self.csv].into_iter().flatten() {
            if !report_paths.insert(dest.path.as_path())
                || dest
                    .entry_identity()?
                    .is_some_and(|id| !report_ids.insert(id))
            {
                return Err(AppError::Report("JSON 与 CSV 报告指向同一个文件".into()));
            }
        }
        if report_paths.is_empty() {
            return Ok(());
        }
        for input in inputs {
            for media in [input.as_path(), input.with_extension("flac").as_path()] {
                if report_paths.iter().any(|report| report.starts_with(media))
                    || (!report_ids.is_empty()
                        && paths::identity(media).is_ok_and(|id| report_ids.contains(&id)))
                {
                    return Err(AppError::Report(format!(
                        "报告路径与媒体路径冲突: {}",
                        media.display()
                    )));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn write(&self, inputs: &[PathBuf], report: &RunReport<'_>) -> Result<(), AppError> {
        self.validate(inputs)?;
        if let Some(json) = &self.json {
            let document = JsonRunReport {
                schema_version: SCHEMA_VERSION,
                generated_at_unix_secs: now(),
                summary: ReportSummary::count(report.entries),
                entries: report.entries,
                scan_errors: report.scan_errors,
                checkpoints: report.checkpoints.values().collect(),
                cleanup: report.cleanup,
                cleanup_pending: report.cleanup_pending,
            };
            atomic_write(&json.path, |file| {
                Ok(serde_json::to_writer_pretty(file, &document)?)
            })?;
        }
        if let Some(csv) = &self.csv {
            // On a case-insensitive volume the second spelling may only
            // resolve to the first file after publication.
            self.validate(inputs)?;
            write_csv(
                &csv.path,
                report.entries,
                report.scan_errors,
                report.cleanup,
            )?;
        }
        Ok(())
    }
}

fn write_csv(
    path: &Path,
    entries: &[ConversionResult],
    scan_errors: &[String],
    cleanup: &[CleanupEntry],
) -> Result<(), AppError> {
    let cleanup: HashMap<_, _> = cleanup.iter().map(|entry| (&entry.input, entry)).collect();
    atomic_write(path, |file| {
        let mut writer = Writer::from_writer(file);
        writer.write_record([
            "input",
            "output",
            "status",
            "attempts",
            "duration_ms",
            "error",
            "cleanup_status",
            "cleanup_error",
        ])?;
        for entry in entries {
            let status = match entry.status {
                ConversionStatus::Success => "success",
                ConversionStatus::Failure => "failure",
                ConversionStatus::Skipped => "skipped",
            };
            let cleanup = cleanup.get(&entry.input);
            writer.write_record([
                report_path::csv(&entry.input).as_str(),
                report_path::csv(&entry.output).as_str(),
                status,
                entry.attempts.to_string().as_str(),
                entry.duration_ms.to_string().as_str(),
                entry.error.as_deref().unwrap_or_default(),
                cleanup.map_or("", |result| result.status),
                cleanup
                    .and_then(|result| result.error.as_deref())
                    .unwrap_or_default(),
            ])?;
        }
        for error in scan_errors {
            writer.write_record(["", "", "scan_error", "", "", error, "", ""])?;
        }
        writer.flush()?;
        Ok(())
    })
}

fn ensure_parent_dir(path: &Path) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn atomic_write(
    path: &Path,
    write: impl FnOnce(&mut File) -> Result<(), AppError>,
) -> Result<(), AppError> {
    ensure_parent_dir(path)?;
    let path = paths::resolved(path)?;
    let parent = path.parent().expect("已解析报告父目录");
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    write(staged.as_file_mut())?;
    staged.as_file().sync_all()?;
    staged
        .into_temp_path()
        .persist(&path)
        .map_err(|err| err.error)?;
    paths::sync_directory(parent)?;
    Ok(())
}
