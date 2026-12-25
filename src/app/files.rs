//! # 文件系统操作模块
//!
//! 负责目录扫描、文件过滤和源文件清理。

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use log::{debug, error, info, warn};
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub strict_walk: bool,
    pub include_set: Option<GlobSet>,
    pub exclude_set: Option<GlobSet>,
    pub min_size_bytes: Option<u64>,
    pub max_size_bytes: Option<u64>,
}

#[derive(Debug)]
pub struct ScanOutcome {
    pub files: Vec<PathBuf>,
    pub walk_errors: Vec<String>,
    pub filtered_out: usize,
}

#[derive(Debug, Default)]
pub struct CleanupSummary {
    pub deleted: usize,
    pub missing: usize,
    pub failed: usize,
}

pub fn compile_glob_set(patterns: &[String]) -> Result<Option<GlobSet>, globset::Error> {
    if patterns.is_empty() {
        return Ok(None);
    }

    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(GlobBuilder::new(pattern).literal_separator(true).build()?);
    }
    Ok(Some(builder.build()?))
}

pub fn find_wav_files(root_path: &Path, options: &ScanOptions) -> Result<ScanOutcome, io::Error> {
    info!("\n正在扫描文件夹: {}", root_path.display());

    let mut files = Vec::new();
    let mut walk_errors = Vec::new();
    let mut filtered_out = 0usize;

    for entry_result in WalkDir::new(root_path).follow_links(false).into_iter() {
        match entry_result {
            Ok(entry) => {
                if !entry.file_type().is_file() {
                    continue;
                }

                let path = entry.path();
                if !is_wav_file(path) {
                    continue;
                }

                let metadata = match entry.metadata() {
                    Ok(meta) => meta,
                    Err(err) => {
                        let msg = format!("读取文件元数据失败: {} ({err})", path.display());
                        warn!("{msg}");
                        walk_errors.push(msg);
                        continue;
                    }
                };

                if !matches_filters(path, root_path, metadata.len(), options) {
                    filtered_out += 1;
                    continue;
                }

                debug!("找到 .wav 文件: {}", path.display());
                files.push(path.to_path_buf());
            }
            Err(err) => {
                let msg = format!("目录遍历错误: {err}");
                warn!("{msg}");
                walk_errors.push(msg);
            }
        }
    }

    files.sort();

    if options.strict_walk && !walk_errors.is_empty() {
        return Err(io::Error::other(format!(
            "扫描过程中出现 {} 个目录遍历错误（strict-walk 模式）",
            walk_errors.len()
        )));
    }

    if !walk_errors.is_empty() {
        warn!(
            "扫描完成，但存在 {} 个目录遍历错误（已按非严格模式忽略）",
            walk_errors.len()
        );
    }

    Ok(ScanOutcome {
        files,
        walk_errors,
        filtered_out,
    })
}

pub fn prompt_delete_confirmation<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
) -> Result<bool, io::Error> {
    loop {
        write!(writer, "是否要删除已完整归档的源 WAV? (y/n): ")?;
        writer.flush()?;

        let mut line = String::new();
        let bytes = reader.read_line(&mut line)?;
        if bytes == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "标准输入已关闭，无法确认删除操作",
            ));
        }

        match line.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => {
                writeln!(writer, "请输入 y 或 n。")?;
                writer.flush()?;
            }
        }
    }
}

pub fn delete_wav_files(files_to_delete: &[PathBuf]) -> Result<CleanupSummary, io::Error> {
    info!("\n--- 开始删除原始 .wav 文件 ---");
    let mut summary = CleanupSummary::default();

    for path in files_to_delete {
        match fs::remove_file(path) {
            Ok(_) => {
                info!("[✓] 已删除: {}", path.display());
                summary.deleted += 1;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                warn!("源文件不存在: {}", path.display());
                summary.missing += 1;
            }
            Err(e) => {
                error!("[✗] 错误: 删除 {} 失败: {}", path.display(), e);
                summary.failed += 1;
            }
        }
    }

    info!(
        "--- 删除完成。成功: {}, 不存在: {}, 失败: {} ---",
        summary.deleted, summary.missing, summary.failed
    );
    Ok(summary)
}

fn is_wav_file(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
}

fn matches_filters(path: &Path, root_path: &Path, file_size: u64, options: &ScanOptions) -> bool {
    let relative_path = path.strip_prefix(root_path).unwrap_or(path);

    if let Some(include_set) = &options.include_set {
        if !include_set.is_match(relative_path) {
            return false;
        }
    }

    if let Some(exclude_set) = &options.exclude_set {
        if exclude_set.is_match(relative_path) {
            return false;
        }
    }

    if let Some(min_size) = options.min_size_bytes {
        if file_size < min_size {
            return false;
        }
    }

    if let Some(max_size) = options.max_size_bytes {
        if file_size > max_size {
            return false;
        }
    }

    true
}
