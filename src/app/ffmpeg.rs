
//! # FFmpeg 交互模块
//! 
//! 封装了所有与 `ffmpeg` 命令行工具的直接交互。
//! 包括检查 `ffmpeg` 是否存在以及执行文件格式转换。

use std::path::PathBuf;
use std::process::{Command, Stdio};
use indicatif::{ParallelProgressIterator, ProgressBar, ProgressStyle};
use log::{debug, error, info};
use rayon::prelude::*;
use crate::app::error::AppError;

/// 定义转换操作的结果。
///
/// 在并行处理中，每个任务都可能成功或失败。这个枚举用于从所有并行任务中
/// 收集并区分这两种结果。
#[derive(Debug)]
pub enum ConversionResult {
    /// 表示转换成功。
    /// 包含原始文件路径和新生成的文件路径。
    Success(PathBuf, PathBuf),
    /// 表示转换失败。
    /// 包含试图转换的原始文件路径和一条描述失败原因的错误信息字符串。
    Failure(PathBuf, String),
}

/// 检查系统中 `ffmpeg` 命令是否可用。
///
/// # 返回
///
/// * `Ok(())`: 如果 `ffmpeg -version` 命令成功执行。
/// * `Err(AppError::FfmpegNotFound)`: 如果命令无法执行或未找到。
///
/// # 实现
///
/// - 通过 `Command::new("ffmpeg").arg("-version")` 构建一个命令。
/// - `stdout(Stdio::null())` 和 `stderr(Stdio::null())` 用于丢弃 `ffmpeg` 的正常输出，
///   我们只关心它是否能成功执行。
/// - `.status()` 执行命令并等待其完成，返回一个 `ExitStatus`。
/// - `match status { Ok(s) if s.success() => ... }` 检查命令是否被成功找到并以状态码 0 退出。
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

/// 使用 Rayon 并行地将 `.wav` 文件列表转换为 `.flac` 格式。
///
/// # 参数
///
/// * `files`: 一个包含所有待转换 `.wav` 文件路径的切片。
/// * `compression_level`: 用户指定的 FLAC 压缩级别 (0-12)。
///
/// # 返回
///
/// * `Vec<ConversionResult>`: 一个包含每个文件转换结果的向量。
///
/// # 实现
///
/// - **进度条**: 使用 `indicatif` 创建并配置一个美观的进度条。
/// - **并行迭代**: `files.par_iter()` 由 `rayon` 提供，它返回一个并行迭代器，
///   使得后续的 `.map()` 操作可以在多个 CPU 核心上同时进行。
/// - **进度条集成**: `.progress_with(pb)` 是 `indicatif` 与 `rayon` 的集成功能，
///   它会自动在每次迭代时更新进度条。
/// - **FFmpeg 命令构建**: 
///   - `-i input.wav`: 指定输入文件。
///   - `-y`: 如果输出文件已存在，则自动覆盖，无需交互。
///   - `-hide_banner`: 隐藏 `ffmpeg` 启动时打印的版本和编译信息。
///   - `-loglevel error`: 只显示错误信息，保持输出干净。
///   - `-map_metadata 0`: 从第一个输入文件（索引为0）复制所有元数据到输出文件。
///   - `-c:a flac`: 明确指定使用 `flac` 音频编码器。
///   - `-compression_level N`: 设置 FLAC 的压缩级别。
/// - **结果收集**: `.collect()` 将所有并行任务返回的 `ConversionResult` 收集到一个向量中。
pub fn convert_files_to_flac(files: &[PathBuf], compression_level: u8) -> Vec<ConversionResult> {
    info!("\n--- 开始并行转换 (利用所有CPU核心) ---");
    let pb = ProgressBar::new(files.len() as u64);
    pb.set_style(ProgressStyle::default_bar()
        .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} ({percent}%)")
        .unwrap()
        .progress_chars("#>-"));

    let level_str = compression_level.to_string();

    files.par_iter()
        .progress_with(pb)
        .map(|input_path| {
            let output_path = input_path.with_extension("flac");
            debug!("准备转换: {} -> {} (压缩级别: {})", input_path.display(), output_path.display(), &level_str);

            let output = Command::new("ffmpeg")
                .arg("-i")
                .arg(input_path)
                .arg("-y")
                .arg("-hide_banner")
                .arg("-loglevel")
                .arg("error")
                .arg("-map_metadata")
                .arg("0")
                .arg("-c:a")
                .arg("flac")
                .arg("-compression_level")
                .arg(&level_str)
                .arg(&output_path)
                .output();

            match output {
                Ok(out) => {
                    if out.status.success() {
                        ConversionResult::Success(input_path.clone(), output_path)
                    } else {
                        let error_message = String::from_utf8_lossy(&out.stderr).to_string();
                        ConversionResult::Failure(input_path.clone(), error_message)
                    }
                }
                Err(e) => {
                    ConversionResult::Failure(input_path.clone(), e.to_string())
                }
            }
        })
        .collect()
}
