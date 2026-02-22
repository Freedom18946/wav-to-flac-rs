# WAV to FLAC Converter Pro

一个批量将 `.wav` 转为 `.flac` 的命令行工具，默认启用安全策略，支持并行转换、超时/重试、过滤、审计报告和断点续跑。

## 功能概览

- 并行转换：可通过 `--jobs` 控制并发。
- 安全默认：
  - `--no-overwrite` 默认 `true`（不覆盖现有输出）。
  - `--reject-symlink` 默认 `true`（拒绝写入符号链接输出）。
  - `--strict-walk` 默认 `true`（扫描遇到遍历错误直接失败）。
- 交互与非交互两种模式：
  - 交互式输入目录/压缩级别。
  - 非交互参数：`--input`、`--compression`、`--delete-source`、`--yes`。
- 转换韧性：
  - `--timeout-seconds` 单文件超时。
  - `--retry` 失败重试次数。
- 文件筛选：
  - `--include-glob` / `--exclude-glob`
  - `--min-size-bytes` / `--max-size-bytes`
  - 扩展名匹配大小写不敏感（`.wav` / `.WAV` 均支持）。
- 审计与恢复：
  - `--report-json` / `--report-csv` 生成报告。
  - `--resume-from` 或 `--resume`（基于 `--report-json`）断点续跑。

## 先决条件

需要系统已安装 `ffmpeg` 且命令可直接执行：

```bash
ffmpeg -version
```

## 安装与构建

```bash
cargo build --release
```

可执行文件位于：

```bash
./target/release/wav-to-flac-rs
```

## 快速开始

### 交互模式

```bash
./target/release/wav-to-flac-rs
```

### 非交互模式（推荐用于自动化）

```bash
./target/release/wav-to-flac-rs \
  --input /path/to/wavs \
  --compression 8 \
  --jobs 4 \
  --timeout-seconds 60 \
  --retry 2 \
  --report-json ./reports/run.json \
  --report-csv ./reports/run.csv
```

### 过滤示例

```bash
./target/release/wav-to-flac-rs \
  --input /path/to/wavs \
  --include-glob "album_a/*.wav" \
  --exclude-glob "album_a/tmp_*" \
  --min-size-bytes 4096 \
  --max-size-bytes 200000000
```

### 断点续跑示例

```bash
./target/release/wav-to-flac-rs \
  --input /path/to/wavs \
  --report-json ./reports/run.json \
  --resume
```

或显式指定历史报告：

```bash
./target/release/wav-to-flac-rs \
  --input /path/to/wavs \
  --resume-from ./reports/previous.json
```

## 关键参数

- `--input <DIR>`：扫描目录。
- `--compression <0-12>`：FLAC 压缩级别。
- `--jobs <N>`：并发数（默认可用 CPU 数）。
- `--timeout-seconds <SECONDS>`：单文件超时。
- `--retry <N>`：失败重试次数。
- `--delete-source`：转换成功后删除源 WAV。
- `--yes`：自动同意交互确认。
- `--no-overwrite <BOOL>`：默认 `true`。
- `--reject-symlink <BOOL>`：默认 `true`。
- `--strict-walk <BOOL>`：默认 `true`。
- `--report-json <PATH>`：输出 JSON 报告。
- `--report-csv <PATH>`：输出 CSV 报告。
- `--resume-from <PATH>`：从历史 JSON 报告恢复。
- `--resume`：使用当前 `--report-json` 作为恢复来源。

## 测试与验收

```bash
cargo test
cargo clippy --all-targets --all-features
```

当前项目已覆盖以下关键场景：

- EOF 输入处理（避免死循环）。
- no-overwrite 跳过逻辑。
- symlink 输出路径拒绝写入。
- 失败重试计数。
- 超时失败路径。
- 过滤与大小写扩展名匹配。
- 删除确认交互逻辑。
- 报告写入与断点续跑加载。
