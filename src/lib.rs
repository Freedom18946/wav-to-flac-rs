//! # WAV to FLAC Converter Pro - 核心库
//!
//! 这个文件是 `wav_to_flac_converter_pro` 库的根（root）。
//! 它的主要职责是组织和编排整个应用程序的工作流程。
//!
//! ## 设计原则
//!
//! - **模块化**: 具体的实现逻辑被封装在 `app` 模块的各个子模块中。
//! - **流程控制**: `run()` 函数作为唯一的公共入口点，定义了所有操作的执行顺序。
//! - **清晰的职责分离**: `lib.rs` 只负责“调用”和“组合”，不负责“实现”。
//!   例如，它调用 `app::ffmpeg` 来处理转换，调用 `app::interaction` 来获取用户输入。

// 声明 `app` 模块，使其内容在 `lib.rs` 中可用。
pub mod app;

use log::{debug, error, info, warn};
use crate::app::error::AppError;
use crate::app::ffmpeg::{check_ffmpeg_exists, convert_files_to_flac, ConversionResult};
use crate::app::files::{cleanup_wav_files, find_wav_files};
use crate::app::interaction::{get_compression_level, get_user_input_path};


/// 程序的总入口点，负责编排整个转换流程。
///
/// # 返回
///
/// * `Ok(())`: 如果整个流程（包括用户取消操作）正常完成。
/// * `Err(AppError)`: 如果在流程中发生不可恢复的错误（如 FFmpeg 未找到或 I/O 错误）。
pub fn run() -> Result<(), AppError> {
    // 步骤 1: 检查核心依赖 `ffmpeg` 是否存在。如果不存在，程序无法继续。
    check_ffmpeg_exists()?;

    // 步骤 2: 从用户那里获取所有必要的参数。
    let root_path = get_user_input_path()?;
    let compression_level = get_compression_level()?;

    // 步骤 3: 根据用户提供的路径，递归地查找所有目标文件。
    let wav_files = find_wav_files(&root_path)?;

    // 如果没有找到任何文件，则没有必要继续执行，提前退出。
    if wav_files.is_empty() {
        warn!("在指定路径下未找到任何 .wav 文件。");
        return Ok(());
    }

    info!("成功找到 {} 个 .wav 文件，准备开始转换...", wav_files.len());

    // 步骤 4: 执行核心转换逻辑。
    let results = convert_files_to_flac(&wav_files, compression_level);

    // 步骤 5: 分析并报告转换结果。
    let mut successful_conversions = Vec::new();
    info!("\n--- 转换结果报告 ---");
    for result in results {
        match result {
            ConversionResult::Success(original, new_file) => {
                debug!("转换成功: {} -> {}", original.display(), new_file.display());
                successful_conversions.push(original);
            }
            ConversionResult::Failure(original, error_msg) => {
                error!("[-] 转换失败: {}\n    原因: {}", original.display(), error_msg);
            }
        }
    }
    let failed_conversions = wav_files.len() - successful_conversions.len();
    info!("\n总计: {} 个成功, {} 个失败。", successful_conversions.len(), failed_conversions);

    // 如果没有任何文件成功转换，则跳过清理步骤。
    if successful_conversions.is_empty() {
        warn!("\n没有成功转换的文件，程序退出。");
        return Ok(());
    }

    // 步骤 6: 在所有工作完成后，执行可选的清理操作。
    cleanup_wav_files(&successful_conversions)?;

    info!("\n程序执行完毕。");
    Ok(())
}