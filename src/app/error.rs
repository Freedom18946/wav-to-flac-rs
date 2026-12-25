//! # 错误处理模块
//!
//! 定义了应用程序中所有可能发生的、可恢复的顶级错误。
//! 使用 `thiserror` 库可以方便地将标准库错误（如 `std::io::Error`）转换为自定义错误类型，
//! 并为每种错误提供清晰、统一的错误信息。

use std::io;
use thiserror::Error;

/// `AppError` 枚举定义了应用中所有预期的错误类型。
///
/// 通过 `#[derive(Error, Debug)]`，`thiserror` 会自动为我们实现 `std::error::Error` trait
/// 和 `Debug` trait，使得错误处理和日志记录变得简单。
#[derive(Error, Debug)]
pub enum AppError {
    /// 当在系统中找不到 `ffmpeg` 命令或 `ffmpeg` 无法执行时，返回此错误。
    /// `#[error("...")]` 宏定义了当这个错误被打印时应显示的具体信息。
    #[error("FFmpeg 命令未找到或无法执行。请确保已正确安装并配置在系统 PATH 中。")]
    FfmpegNotFound,

    /// 当发生任何标准输入/输出（I/O）错误时，返回此错误。
    /// `#[from]` 属性使得 `std::io::Error` 可以被自动转换（into）为 `AppError::Io`。
    /// 这极大地简化了在代码中使用 `?` 操作符进行错误传播的写法。
    /// 例如，一个返回 `Result<_, std::io::Error>` 的函数可以在返回 `Result<_, AppError>` 的函数中
    /// 直接使用 `?`，编译器会自动完成转换。
    #[error("IO 错误: {0}")]
    Io(#[from] io::Error),

    /// 命令行或运行时配置错误。
    #[error("配置错误: {0}")]
    Config(String),

    /// Glob 模式无效。
    #[error("Glob 模式无效: {0}")]
    Glob(#[from] globset::Error),

    /// JSON 处理错误。
    #[error("JSON 处理错误: {0}")]
    Json(#[from] serde_json::Error),

    /// CSV 处理错误。
    #[error("CSV 处理错误: {0}")]
    Csv(#[from] csv::Error),

    #[error("批次未完成：转换失败 {conversion}，扫描错误 {scan}，清理未完成 {cleanup}")]
    Incomplete {
        conversion: usize,
        scan: usize,
        cleanup: usize,
    },

    /// 历史报告读取失败或格式不匹配。
    #[error("报告错误: {0}")]
    Report(String),
}
