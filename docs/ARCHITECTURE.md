# 架构说明

本文档简要介绍了 `wav-to-flac-rs` 项目的内部结构和设计原则。

## 1. 顶层目录结构

```
.
├── Cargo.toml      # 项目配置和依赖
├── docs/           # 详细的项目文档
│   ├── ARCHITECTURE.md # 本文件
│   └── CHANGELOG.md    # 版本更新日志
├── src/            # 所有源代码
│   ├── app/        # 核心应用逻辑模块
│   ├── lib.rs      # 库的入口点和主流程编排
│   └── main.rs     # 二进制程序的入口点
├── tests/          # 集成和单元测试
│   ├── fixtures/   # 测试所需的数据样本 (如 sample.wav)
│   └── ...
└── README.md       # 项目的快速入门指南
```

## 2. 核心逻辑 (`src/app/`)

为了提高代码的可读性和可维护性，所有核心应用逻辑都被拆分到 `src/app/` 目录下的多个模块中。

- **`app/mod.rs`**: 声明 `app` 文件夹为一个模块集合。

- **`app/error.rs`**:
    - **目的**: 定义项目全局的自定义错误类型。
    - **实现**: 使用 `thiserror` 库创建了 `AppError` 枚举，它整合了来自不同操作（如 IO、FFmpeg 调用）的潜在失败情况。这使得错误处理更加类型安全和结构化。

- **`app/ffmpeg.rs`**:
    - **目的**: 封装所有与 `ffmpeg` 命令行工具的交互。
    - **内容**:
        - `check_ffmpeg_exists()`: 检查系统环境中 `ffmpeg` 是否可用。
        - `convert_files_to_flac()`: 构建并执行 `ffmpeg` 命令以完成 `.wav` 到 `.flac` 的转换。它利用 `rayon` 和 `indicatif` 实现并行处理和进度条显示。

- **`app/files.rs`**:
    - **目的**: 处理所有文件系统相关的操作。
    - **内容**:
        - `find_wav_files()`: 使用 `walkdir` 递归地在指定目录中查找所有 `.wav` 文件。
        - `cleanup_wav_files()`: 在转换成功后，交互式地询问用户并删除原始文件。

- **`app/interaction.rs`**:
    - **目的**: 管理所有与用户的直接命令行交互。
    - **内容**:
        - `get_user_input_path()`: 提示用户输入并验证文件夹路径。
        - `get_compression_level()`: 提示用户输入并验证 FLAC 压缩级别。

## 3. 主流程 (`src/lib.rs` 和 `src/main.rs`)

- **`src/lib.rs`**:
    - 作为库的根，它不包含具体的实现逻辑。
    - 它的主要职责是调用 `app` 模块中的函数，以正确的顺序编排整个转换流程（检查依赖 -> 获取输入 -> 查找文件 -> 转换 -> 报告 -> 清理）。

- **`src/main.rs`**:
    - 作为二进制可执行文件的入口点，它的职责非常单一：
        1. 初始化 `env_logger` 日志系统。
        2. 调用 `run()` 函数来启动整个应用程序。
        3. 如果 `run()` 返回错误，则将其记录下来并以非零状态码退出。
