//! # WAV to FLAC Converter Pro - 二进制入口点
//!
//! 这个文件是项目的可执行二进制文件的入口。
//! 它的职责非常单一和明确。

// 从我们的核心库中导入 `run` 函数。
use clap::Parser;
use log::error;
use wav_to_flac_rs::app::config::CliArgs;
use wav_to_flac_rs::run;

/// `main` 函数是所有 Rust 二进制程序的起点。
fn main() {
    // 初始化 `env_logger`。
    // `env_logger` 是一个日志实现，它允许通过环境变量来配置日志级别。
    // `Env::default().default_filter_or("info")` 的意思是：
    // 1. 尝试从 `RUST_LOG` 环境变量读取日志配置。
    // 2. 如果没有设置 `RUST_LOG`，则默认使用 "info" 级别。
    //    这意味着 `info!`, `warn!`, `error!` 宏的输出会被显示，而 `debug!` 和 `trace!` 会被忽略。
    // `init()` 应用配置并启动日志记录器。
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    // 调用库中定义的 `run` 函数来启动应用程序的全部逻辑。
    // `if let Err(e) = run()` 是处理 `Result` 的一种标准模式。
    // 如果 `run()` 返回一个 `Err`，我们就在这里捕获它。
    let cli = CliArgs::parse();
    if let Err(e) = run(cli) {
        // 使用 `error!` 宏记录下这个顶层错误。
        // 这个错误信息会非常友好，因为它是由我们定义的 `AppError` 中的 `#[error("...")]` 宏生成的。
        error!("程序遇到严重错误: {e}");
        // 以非零退出码终止程序，这是向调用者（如 shell 脚本）表明程序异常退出的标准方式。
        std::process::exit(1);
    }
}
