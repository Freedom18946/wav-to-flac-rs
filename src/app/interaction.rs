//! # 用户交互模块
//!
//! 封装了所有需要从命令行直接获取用户输入的函数。
//! 这使得主逻辑与具体的输入方式解耦，未来如果需要改为图形界面或配置文件，
//! 只需修改这个模块即可。

use log::{error, info};
use std::io::{self, Write};
use std::path::PathBuf;

fn read_line_checked(prompt: &str) -> Result<String, io::Error> {
    print!("{prompt}");
    io::stdout().flush()?;

    let mut value = String::new();
    let bytes = io::stdin().read_line(&mut value)?;
    if bytes == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "标准输入已关闭，无法继续读取用户输入",
        ));
    }
    if value.ends_with('\n') {
        value.pop();
        if value.ends_with('\r') {
            value.pop();
        }
    }
    Ok(value)
}

/// 提示用户输入一个要扫描的文件夹的绝对路径。
///
/// # 返回
///
/// - `Ok(PathBuf)`: 如果用户输入了一个有效的、存在的目录路径。
/// - `Err(io::Error)`: 如果在读取标准输入时发生错误。
///
/// # 行为
///
/// - 函数会进入一个无限循环，直到用户提供一个有效的目录为止。
/// - 对于无效的输入（如文件路径、不存在的路径或格式错误的文本），它会打印一条错误信息并要求重新输入。
/// - 使用 `io::stdout().flush()` 确保提示信息在读取用户输入之前被立即显示在终端上。
pub fn get_user_input_path() -> Result<PathBuf, io::Error> {
    loop {
        let trimmed_path = read_line_checked("请输入要扫描的文件夹绝对路径: ")?;
        // 将字符串路径转换为 `PathBuf` 类型，这是一个拥有所有权的路径表示
        let path = PathBuf::from(&trimmed_path);

        // 检查路径是否存在并且是一个目录
        if path.is_dir() {
            // 如果路径有效，则返回 Ok 结果，退出循环
            return Ok(path);
        } else {
            // 如果路径无效，则通过 `log::error!` 记录一条错误日志，并继续下一次循环
            error!(
                "'{}' 不是一个有效的文件夹或不存在，请重新输入。",
                trimmed_path
            );
        }
    }
}

/// 提示用户输入 FLAC 文件的压缩级别。
///
/// # 返回
///
/// - `Ok(u8)`: 返回一个在 0 到 12 范围内的有效压缩级别。
/// - `Err(io::Error)`: 如果在读取标准输入时发生错误。
///
/// # 行为
///
/// - 同样使用无限循环来确保获得有效输入。
/// - 用户可以直接按回车键，此时函数会返回默认值 `8`。
/// - 如果用户输入了非数字或超出范围（0-12）的数字，会打印错误信息并要求重新输入。
pub fn get_compression_level() -> Result<u8, io::Error> {
    loop {
        let trimmed_level = read_line_checked("请输入 FLAC 压缩级别 (0-12, 默认 8): ")?;

        // 如果用户没有输入任何内容（直接回车），则返回默认值
        if trimmed_level.trim().is_empty() {
            info!("用户未输入压缩级别，使用默认值 8。");
            return Ok(8);
        }

        // 尝试将用户输入的字符串解析为 u8 类型的整数
        match trimmed_level.trim().parse::<u8>() {
            // 解析成功，并且数字在 0 到 12 的范围内
            Ok(level) if (0..=12).contains(&level) => {
                info!("用户设定压缩级别为: {level}");
                return Ok(level);
            }
            // 解析失败或数字超出范围
            _ => {
                error!("输入无效: 请输入一个 0 到 12 之间的整数。");
            }
        }
    }
}
