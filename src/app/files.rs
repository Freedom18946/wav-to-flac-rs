//! # 文件系统操作模块
//!
//! 包含所有与文件系统交互的函数，例如递归查找文件和删除文件。
//! 将这些功能分离出来，有助于保持代码的整洁和专注。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use log::{debug, error, info, warn};
use walkdir::WalkDir;

/// 在指定的根目录下递归地查找所有 `.wav` 文件。
///
/// # 参数
///
/// * `root_path`: 一个指向要开始扫描的目录的 `Path` 引用。
///
/// # 返回
///
/// * `Ok(Vec<PathBuf>)`: 一个包含所有找到的 `.wav` 文件绝对路径的向量。
/// * `Err(io::Error)`: 如果在文件系统遍历过程中发生 I/O 错误。
///
/// # 实现
///
/// - 使用 `walkdir` crate，这是一个非常高效的递归目录遍历库。
/// - `filter_map(|e| e.ok())`: 过滤掉遍历过程中可能出现的错误（如权限问题），只保留有效条目。
/// - `filter(...)`: 对每个条目进行筛选，只保留满足以下两个条件的路径：
///   1. 它是一个文件 (`e.path().is_file()`)。
///   2. 它的扩展名是 "wav"。
/// - `map(|e| e.into_path())`: 将 `DirEntry` 对象转换为 `PathBuf`。
/// - `collect()`: 将所有符合条件的路径收集到一个 `Vec<PathBuf>` 中。
pub fn find_wav_files(root_path: &Path) -> Result<Vec<PathBuf>, io::Error> {
    info!("\n正在扫描文件夹: {}", root_path.display());
    let wav_files: Vec<PathBuf> = WalkDir::new(root_path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| {
            let is_wav = e.path().is_file() &&
                         e.path().extension().and_then(|s| s.to_str()) == Some("wav");
            if is_wav {
                // 在 debug 日志级别下，记录下每一个找到的文件，便于详细追踪
                debug!("找到 .wav 文件: {}", e.path().display());
            }
            is_wav
        })
        .map(|e| e.into_path())
        .collect();
    Ok(wav_files)
}

/// 在所有转换任务完成后，交互式地询问用户是否要删除原始的 `.wav` 文件。
///
/// # 参数
///
/// * `files_to_delete`: 一个 `PathBuf` 的切片，包含所有成功转换的原始文件的路径。
///
/// # 返回
///
/// * `Ok(())`: 如果操作成功完成（无论用户是否选择删除）。
/// * `Err(io::Error)`: 如果在读取用户输入或删除文件时发生 I/O 错误。
pub fn cleanup_wav_files(files_to_delete: &[PathBuf]) -> Result<(), io::Error> {
    info!("\n所有文件转换完成。");
    print!("是否要删除所有原始的 .wav 文件? (y/n): ");
    io::stdout().flush()?;

    let mut confirmation = String::new();
    io::stdin().read_line(&mut confirmation)?;

    // 将用户输入转换为小写并去除空白，然后与 "y" 比较
    if confirmation.trim().to_lowercase() == "y" {
        info!("\n--- 开始删除原始 .wav 文件 ---");
        let mut deleted_count = 0;
        // 遍历所有待删除的文件路径
        for path in files_to_delete {
            // 在删除前再次确认文件是否存在，这是一个好习惯
            if path.exists() {
                // 尝试删除文件
                match fs::remove_file(path) {
                    Ok(_) => {
                        info!("[✓] 已删除: {}", path.display());
                        deleted_count += 1;
                    }
                    Err(e) => {
                        // 如果删除失败，记录错误日志但不会中断整个程序
                        error!("[✗] 错误: 删除 {} 失败: {}", path.display(), e);
                    }
                }
            } else {
                // 如果文件在转换后、删除前被移动或删除了，记录一个警告
                warn!("尝试删除一个不存在的文件: {}", path.display());
            }
        }
        info!("--- 删除完成。共删除了 {deleted_count} 个文件。 ---");
    } else {
        info!("操作取消，未删除任何文件。");
    }

    Ok(())
}