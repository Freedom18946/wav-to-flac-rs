//! # 应用模块集合
//!
//! 这个 `mod.rs` 文件将 `app` 目录声明为一个 Rust 模块的集合。
//! 它公开了其子模块，以便 `lib.rs` 或其他外部模块可以访问它们。

pub mod config;
pub mod error;
pub mod ffmpeg;
pub mod files;
pub mod interaction;
pub mod report;

pub(crate) mod media;
pub(crate) mod paths;
pub(crate) mod process;
