# WAV to FLAC Converter Pro

一个高效、可靠的命令行工具，用于将 `.wav` 音频文件批量转换为 `.flac` 无损格式。利用所有可用的 CPU 核心进行并行处理，以实现最快的转换速度。

## ✨ 功能特性

- **并行处理**: 利用 [Rayon](https://github.com/rayon-rs/rayon) 库，充分利用多核 CPU 并行转换文件，极大地缩短了处理时间。
- **依赖检查**: 启动时自动检查 `ffmpeg` 是否存在于系统 PATH 中。
- **递归扫描**: 自动扫描指定文件夹及其所有子文件夹中的 `.wav` 文件。
- **美观的进度条**: 使用 [Indicatif](httpss://github.com/console-rs/indicatif) 库，在转换过程中显示一个清晰、美观的进度条。
- **交互式清理**: 转换完成后，用户可以选择是否要删除原始的 `.wav` 文件。
- **详细报告**: 任务结束后，清晰地报告成功和失败的文件列表。
- **可配置压缩级别**: 用户可以自定义 FLAC 的压缩级别（0-12），以在速度和文件大小之间进行权衡。

## ⚙️ 先决条件

在运行此工具之前，您必须在您的系统上安装 **FFmpeg**。

- **在 macOS 上 (使用 Homebrew):**
  ```bash
  brew install ffmpeg
  ```
- **在 Debian/Ubuntu 上:**
  ```bash
  sudo apt update && sudo apt install ffmpeg
  ```
- **在 Windows 上 (使用 Chocolatey):**
  ```bash
  choco install ffmpeg
  ```

安装后，请确保 `ffmpeg` 命令可以在您的终端中直接运行。您可以通过运行 `ffmpeg -version` 来验证。

## 🚀 如何使用

1.  **克隆或下载项目:**
    ```bash
    git clone <repository-url>
    cd wav-to-flac-rs
    ```

2.  **编译项目:**
    ```bash
    cargo build --release
    ```
    编译后的可执行文件将位于 `./target/release/` 目录下。

3.  **运行工具:**
    ```bash
    ./target/release/wav-to-flac-rs
    ```

4.  **按照提示操作:**
    - 程序会首先检查 FFmpeg 环境。
    - 然后，它会提示您输入要扫描的文件夹的绝对路径。
    - 接着，它会要求您输入 FLAC 压缩级别（0-12）。
    - 找到所有 `.wav` 文件后，转换将自动开始。
    - 转换完成后，程序会询问您是否要删除原始文件。

    **示例会话:**
    ```
    正在检查 FFmpeg 环境...
    FFmpeg 环境正常。
    请输入要扫描的文件夹绝对路径: /Users/bob/Music/MyRecordings
    请输入 FLAC 压缩级别 (0-12, 默认 8): 10

    正在扫描文件夹: /Users/bob/Music/MyRecordings
    成功找到 5 个 .wav 文件，准备开始转换...

    --- 开始并行转换 (利用所有CPU核心) ---
     [00:00:01] [########################################] 5/5 (100%)

    --- 转换结果报告 ---
    总计: 5 个成功, 0 个失败。

    所有文件转换完成。
    是否要删除所有原始的 .wav 文件? (y/n): y

    --- 开始删除原始 .wav 文件 ---
    [✓] 已删除: /Users/bob/Music/MyRecordings/rec1.wav
    ...
    --- 删除完成。共删除了 5 个文件。 ---

    程序执行完毕。
    ```

## 🤝 贡献

欢迎提交 Pull Requests 或报告 Issues 来改进这个项目。
