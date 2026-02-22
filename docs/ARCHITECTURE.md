# 架构说明

本文档描述 `wav-to-flac-rs` 的模块职责、执行流程和安全策略。

## 目录结构

```text
.
├── Cargo.toml
├── src/
│   ├── main.rs
│   ├── lib.rs
│   └── app/
│       ├── mod.rs
│       ├── config.rs
│       ├── error.rs
│       ├── interaction.rs
│       ├── files.rs
│       ├── ffmpeg.rs
│       └── report.rs
├── tests/
└── docs/
```

## 模块职责

- `main.rs`
  - 初始化日志。
  - 解析 CLI 参数（`clap`）。
  - 调用 `run(cli)`。

- `lib.rs`
  - 顶层编排：
    1. 参数校验与 FFmpeg 检查。
    2. 解析输入目录与压缩级别（交互/非交互）。
    3. 文件扫描与过滤。
    4. 断点续跑跳过。
    5. 并行转换。
    6. 审计报告输出（JSON/CSV）。
    7. 可选删除源文件。

- `app/config.rs`
  - 定义 CLI 参数结构 `CliArgs`。
  - 提供参数校验与运行期选项转换（扫描选项、转换选项）。

- `app/files.rs`
  - 目录递归扫描（`walkdir`）。
  - 大小写不敏感 `.wav` 识别。
  - include/exclude glob 和大小过滤。
  - 严格/非严格遍历错误处理。
  - 删除确认与源文件删除逻辑（可测试）。

- `app/ffmpeg.rs`
  - `ffmpeg` 可用性检查。
  - 并行转换执行（`rayon` + `indicatif` 进度条）。
  - 安全策略：拒绝 symlink 输出、默认不覆盖。
  - 资源控制：`jobs`、超时、重试。
  - 结果模型：`success/failure/skipped` + 尝试次数 + 耗时 + 错误信息。

- `app/report.rs`
  - JSON/CSV 报告输出。
  - 从 JSON 报告加载历史成功输入集合，实现断点续跑。

- `app/interaction.rs`
  - 交互式输入读取。
  - EOF 安全处理（避免空输入死循环）。

- `app/error.rs`
  - 统一错误类型（I/O、配置、glob、JSON、CSV、报告错误等）。

## 安全策略（默认开启）

- `no-overwrite=true`：存在同名输出时跳过，防止误覆盖。
- `reject-symlink=true`：输出路径为符号链接时拒绝写入，防止链接劫持。
- `strict-walk=true`：遍历错误直接失败，防止静默漏扫。

## 关键数据流

1. CLI/交互输入 -> `CliArgs`
2. `CliArgs` -> `ScanOptions` + `ConversionOptions`
3. `find_wav_files` -> 输入文件列表
4. `load_successful_inputs` -> 断点续跑跳过集
5. `convert_files_to_flac` -> `Vec<ConversionResult>`
6. `write_json_report` / `write_csv_report`
7. `delete_wav_files`（可选）
