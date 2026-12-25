//! FFmpeg execution, output verification and publication.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use indicatif::{ParallelProgressIterator, ProgressBar, ProgressStyle};
use log::{debug, info};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::error::AppError;
use super::media::Wav;
use super::paths::{self, report_path, Identity, Stamp};
use super::process::{self, Deadline};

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
    #[serde(with = "report_path")]
    pub input: PathBuf,
    #[serde(with = "report_path")]
    pub output: PathBuf,
    pub status: ConversionStatus,
    pub attempts: u32,
    pub duration_ms: u128,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Checkpoint {
    #[serde(with = "report_path")]
    pub(crate) input: PathBuf,
    #[serde(with = "report_path")]
    pub(crate) output: PathBuf,
    input_digest: Option<String>,
    output_digest: Option<String>,
    compression: Option<u8>,
}

impl Checkpoint {
    pub(crate) fn unverified(input: PathBuf) -> Self {
        Self {
            output: input.with_extension("flac"),
            input,
            input_digest: None,
            output_digest: None,
            compression: None,
        }
    }
}

pub(crate) struct Completed {
    pub(crate) result: ConversionResult,
    pub(crate) checkpoint: Option<Checkpoint>,
    pub(crate) verified: Option<Verified>,
}

pub(crate) struct Verified {
    source: Stamp,
    output: Stamp,
    parent: Identity,
    metadata_preserved: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Target {
    Missing,
    File(Stamp),
    Symlink(PathBuf),
}

impl Target {
    fn inspect(path: &Path, reject_symlink: bool) -> io::Result<Self> {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_symlink() && reject_symlink => {
                Err(io::Error::other("输出路径是符号链接，已拒绝写入"))
            }
            Ok(meta) if meta.is_symlink() => Ok(Self::Symlink(fs::read_link(path)?)),
            Ok(meta) if meta.is_file() => Ok(Self::File(paths::stamp(path)?)),
            Ok(_) => Err(io::Error::other("输出路径不是普通文件")),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::Missing),
            Err(err) => Err(err),
        }
    }
}

struct Work {
    source: PathBuf,
    output: PathBuf,
    target: Target,
    parent: Identity,
}

impl Work {
    fn prepare(input: &Path, options: &ConversionOptions) -> io::Result<Self> {
        let source = paths::resolved(input)?;
        let output = source.with_extension("flac");
        if source == output {
            return Err(io::Error::other("输入与输出路径相同"));
        }
        let target = Target::inspect(&output, options.reject_symlink)?;
        let parent = paths::identity(source.parent().expect("已解析输入父目录"))?;
        Ok(Self {
            source,
            output,
            target,
            parent,
        })
    }

    fn check_parent(&self) -> io::Result<()> {
        let parent = self.output.parent().expect("已解析输出父目录");
        if paths::identity(parent)? != self.parent {
            return Err(io::Error::other("输出目录在转换期间发生变化"));
        }
        Ok(())
    }
}

pub fn check_ffmpeg_exists() -> Result<(), AppError> {
    let mut command = Command::new("ffmpeg");
    command.arg("-version");
    process::run(
        &mut command,
        Deadline::new(Some(Duration::from_secs(10))),
        false,
    )
    .map_err(|err| {
        debug!("FFmpeg 环境检查失败: {err}");
        AppError::FfmpegNotFound
    })?;
    Ok(())
}

pub fn convert_files_to_flac(
    files: &[PathBuf],
    options: &ConversionOptions,
) -> Vec<ConversionResult> {
    convert_batch(files, options, &HashMap::new())
        .into_iter()
        .map(|completed| completed.result)
        .collect()
}

pub(crate) fn convert_batch(
    files: &[PathBuf],
    options: &ConversionOptions,
    checkpoints: &HashMap<PathBuf, Checkpoint>,
) -> Vec<Completed> {
    if files.is_empty() {
        return Vec::new();
    }
    if options.compression_level > 12 || options.retries == u32::MAX {
        return files
            .iter()
            .map(|input| failure(input, Instant::now(), 0, "无效的压缩级别或重试次数".into()))
            .collect();
    }

    let mut destinations = HashSet::new();
    let mut collisions = HashSet::new();
    let mut identities = HashMap::new();
    // Plan the entire batch before opening an output. Existing file identities
    // also catch differently spelled aliases on case-insensitive filesystems.
    let work: Vec<_> = files
        .iter()
        .map(|input| Work::prepare(input, options))
        .collect();
    for item in work.iter().filter_map(|item| item.as_ref().ok()) {
        if !destinations.insert(&item.output) {
            collisions.insert(&item.output);
        }
        if let Target::File(stamp) = &item.target {
            if let Some(previous) = identities.insert(stamp.id, &item.output) {
                collisions.insert(previous);
                collisions.insert(&item.output);
            }
        }
    }

    let jobs = options.jobs.max(1).min(files.len());
    let pool = match rayon::ThreadPoolBuilder::new().num_threads(jobs).build() {
        Ok(pool) => pool,
        Err(err) => {
            return files
                .iter()
                .map(|input| failure(input, Instant::now(), 0, format!("创建线程池失败: {err}")))
                .collect()
        }
    };

    info!("开始并行转换 (jobs: {jobs})");
    let progress = ProgressBar::new(files.len() as u64);
    progress.set_style(
        ProgressStyle::with_template(
            "{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} ({percent}%)",
        )
        .expect("进度条模板有效")
        .progress_chars("#>-"),
    );

    pool.install(|| {
        files
            .par_iter()
            .zip(&work)
            .progress_with(progress)
            .map(|(input, item)| {
                let start = Instant::now();
                match item {
                    Err(err) => failure(input, start, 0, format!("无法使用输出路径: {err}")),
                    Ok(item) if collisions.contains(&item.output) => {
                        failure(input, start, 0, "多个输入映射到同一个输出文件".into())
                    }
                    Ok(item) => convert_one(input, item, options, checkpoints.get(input), start),
                }
            })
            .collect()
    })
}

fn outcome(
    input: &Path,
    start: Instant,
    status: ConversionStatus,
    attempts: u32,
    error: Option<String>,
) -> Completed {
    Completed {
        result: ConversionResult {
            input: input.to_path_buf(),
            output: input.with_extension("flac"),
            status,
            attempts,
            duration_ms: start.elapsed().as_millis(),
            error,
        },
        checkpoint: None,
        verified: None,
    }
}

fn failure(input: &Path, start: Instant, attempts: u32, error: String) -> Completed {
    outcome(
        input,
        start,
        ConversionStatus::Failure,
        attempts,
        Some(error),
    )
}

fn convert_one(
    input: &Path,
    work: &Work,
    options: &ConversionOptions,
    previous: Option<&Checkpoint>,
    start: Instant,
) -> Completed {
    let deadline = Deadline::new(options.timeout);
    if let Some(checkpoint) = previous {
        let valid = checkpoint.compression == Some(options.compression_level)
            && checkpoint.output == input.with_extension("flac")
            && matches!(work.target, Target::File(_))
            && paths::fingerprint(&work.source, deadline)
                .is_ok_and(|(_, digest)| Some(digest) == checkpoint.input_digest)
            && paths::fingerprint(&work.output, deadline)
                .is_ok_and(|(_, digest)| Some(digest) == checkpoint.output_digest);
        if valid {
            let mut skipped = outcome(
                input,
                start,
                ConversionStatus::Skipped,
                0,
                Some("断点续跑：已校验源文件与已有 FLAC".into()),
            );
            skipped.checkpoint = Some(checkpoint.clone());
            return skipped;
        }
        if !options.overwrite && work.target != Target::Missing {
            return failure(
                input,
                start,
                0,
                "续跑检查点已失效且输出已存在，需显式允许覆盖才能重新转换".into(),
            );
        }
    }
    if !options.overwrite && work.target != Target::Missing {
        return outcome(
            input,
            start,
            ConversionStatus::Skipped,
            0,
            Some("输出文件已存在（no-overwrite）".into()),
        );
    }

    let mut last_error = String::new();
    let mut attempts = 0;
    while attempts <= options.retries {
        if let Err(err) = deadline.check() {
            return failure(input, start, attempts, err.to_string());
        }
        attempts += 1;
        match convert_attempt(input, work, options, deadline) {
            Ok((checkpoint, verified)) => {
                let mut success = outcome(input, start, ConversionStatus::Success, attempts, None);
                success.checkpoint = Some(checkpoint);
                success.verified = Some(verified);
                return success;
            }
            Err(err) => {
                debug!("转换失败 (attempt {attempts}): {}: {err}", input.display());
                last_error = err;
            }
        }
    }

    failure(input, start, attempts, last_error)
}

fn convert_attempt(
    input: &Path,
    work: &Work,
    options: &ConversionOptions,
    deadline: Deadline,
) -> Result<(Checkpoint, Verified), String> {
    work.check_parent().map_err(|e| e.to_string())?;
    let source_before = paths::stamp(&work.source).map_err(|e| e.to_string())?;
    let wav = Wav::inspect(&work.source, deadline).map_err(|e| format!("检查 WAV 失败: {e}"))?;
    let (source, input_digest) =
        paths::fingerprint(&work.source, deadline).map_err(|e| e.to_string())?;
    if source != source_before {
        return Err("源文件在检查期间发生变化".into());
    }

    let parent = work.output.parent().expect("已解析输出父目录");
    let staging = paths::staging_directory(parent, ".wav-to-flac-")
        .map_err(|e| format!("创建转换临时目录失败: {e}"))?;
    let encoded = staging.path().join("encoded.flac");
    wav.encode(&work.source, &encoded, options.compression_level, deadline)?;
    let flac = wav.verify(&work.source, &encoded, deadline)?;

    let final_file = tempfile::NamedTempFile::new_in(staging.path()).map_err(|e| e.to_string())?;
    let metadata_preserved = wav
        .preserve_metadata(
            &work.source,
            &encoded,
            &flac,
            final_file.as_file(),
            deadline,
        )
        .map_err(|e| format!("归档 WAV 元数据失败: {e}"))?;
    let permissions = fs::metadata(&encoded)
        .map_err(|e| e.to_string())?
        .permissions();
    final_file
        .as_file()
        .set_permissions(permissions)
        .map_err(|e| e.to_string())?;
    final_file
        .as_file()
        .sync_all()
        .map_err(|e| format!("同步 FLAC 失败: {e}"))?;
    let (stage_stamp, output_digest) =
        paths::fingerprint(final_file.path(), deadline).map_err(|e| e.to_string())?;
    if paths::fingerprint(&work.source, deadline).map_err(|e| e.to_string())?
        != (source.clone(), input_digest.clone())
    {
        return Err("源 WAV 在转换期间发生变化".into());
    }
    deadline.check().map_err(|e| e.to_string())?;
    work.check_parent().map_err(|e| e.to_string())?;

    let staged_path = final_file.into_temp_path();
    if work.target == Target::Missing {
        staged_path.persist_noclobber(&work.output)
    } else {
        if Target::inspect(&work.output, options.reject_symlink).map_err(|e| e.to_string())?
            != work.target
        {
            return Err("原有输出在转换期间发生变化".into());
        }
        staged_path.persist(&work.output)
    }
    .map_err(|e| format!("提交 FLAC 失败: {e}"))?;
    paths::sync_directory(parent).map_err(|e| format!("同步输出目录失败: {e}"))?;
    if paths::stamp(&work.output).map_err(|e| e.to_string())? != stage_stamp {
        return Err("已提交的 FLAC 发生变化".into());
    }

    Ok((
        Checkpoint {
            input: input.to_path_buf(),
            output: input.with_extension("flac"),
            input_digest: Some(input_digest),
            output_digest: Some(output_digest),
            compression: Some(options.compression_level),
        },
        Verified {
            source,
            output: stage_stamp,
            parent: work.parent,
            metadata_preserved,
        },
    ))
}

pub(crate) fn remove_verified_source(
    verified: &Verified,
    checkpoint: &Checkpoint,
) -> Result<bool, String> {
    if !verified.metadata_preserved {
        return Ok(false);
    }
    let source = paths::resolved(&checkpoint.input).map_err(|e| e.to_string())?;
    let output = paths::resolved(&checkpoint.output).map_err(|e| e.to_string())?;
    let parent = source.parent().expect("已解析源文件父目录");
    let deadline = Deadline::new(None);
    if paths::identity(parent).map_err(|e| e.to_string())? != verified.parent
        || paths::stamp(&source).map_err(|e| e.to_string())? != verified.source
    {
        return Err("源文件或目录在转换完成后发生变化".into());
    }

    // Move the current directory entry out of the way before inspecting and
    // deleting it. A replacement at the original name will never be unlinked.
    let mut staging =
        paths::staging_directory(parent, ".wav-to-flac-recovery-").map_err(|e| e.to_string())?;
    let held = staging.path().join("source.wav.backup");
    staging.disable_cleanup(true);
    if let Err(err) = fs::rename(&source, &held) {
        staging
            .close()
            .map_err(|cleanup| format!("移动源文件失败: {err}，清理临时目录失败: {cleanup}"))?;
        return Err(format!("移动源文件失败: {err}"));
    }

    let remove = || -> io::Result<()> {
        let (source_stamp, source_digest) = paths::fingerprint(&held, deadline)?;
        let (output_stamp, output_digest) = paths::fingerprint(&output, deadline)?;
        if source_stamp != verified.source
            || Some(source_digest) != checkpoint.input_digest
            || output_stamp != verified.output
            || Some(output_digest) != checkpoint.output_digest
        {
            return Err(io::Error::other("源 WAV 或已提交 FLAC 在清理前发生变化"));
        }
        fs::remove_file(&held)
    };

    if let Err(err) = remove() {
        // Creating the original name as a hard link cannot replace a new file.
        // Keep the staged entry if the name was reused or cannot be restored.
        if fs::symlink_metadata(&held).is_ok_and(|meta| meta.is_file())
            && fs::hard_link(&held, &source).is_ok()
        {
            staging
                .close()
                .map_err(|e| format!("{err}，清理恢复目录失败: {e}"))?;
            return Err(err.to_string());
        }
        return Err(format!("{err}，源文件保存在 {}", held.display()));
    }

    staging
        .close()
        .map_err(|e| format!("删除已完成，但清理临时目录失败: {e}"))?;
    Ok(true)
}
