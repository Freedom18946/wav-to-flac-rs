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
  - `--timeout-seconds` 限制单个文件的转换、校验和重试总耗时。
  - `--retry` 失败重试次数。
- 文件筛选：
  - `--include-glob` / `--exclude-glob`
  - `--min-size-bytes` / `--max-size-bytes`
  - 扩展名匹配大小写不敏感（`.wav` / `.WAV` 均支持）。
- 审计与恢复：
  - `--report-json` / `--report-csv` 生成报告。
  - `--resume-from` 或 `--resume`（基于 `--report-json`）断点续跑。

## 先决条件

需要 Rust 1.85 或更新版本。系统须安装可直接执行的 `ffmpeg`。

```bash
ffmpeg -version
```

## 安装与构建

```bash
cargo build --locked --release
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

### 无损校验与源文件清理

程序校验 WAV 容器及数据边界，并比对原始与转换后的解码样本、采样率、声道数和可确定的帧数。浮点 WAV 或未通过校验的文件会报告失败并保留源文件。转换、超时和重试涉及的半成品存放在临时目录中，校验通过后才发布为最终 FLAC。

对于可完整还原的 RIFF、RF64 和 Wave64 整数 PCM，FLAC 会包含原始 WAV 容器及附加元数据块，例如 `iXML`。可用支持外来元数据的 `flac --decode --keep-foreign-metadata` 恢复 WAV。对于其他可验证音频，程序仍可保存 FLAC，并保留无法完整归档的 WAV。

显式传 `--input` 时，只有 `--delete-source` 会请求清理。程序只删除本轮已发布、可完整归档且在清理前复核通过的源文件。若源文件无法安全恢复到原名，报告会给出临时恢复路径。

### 过滤示例

glob 区分大小写，`*` 不跨目录，`**` 可跨目录。扩展名扫描独立识别所有大小写形式的 `.wav`。

```bash
./target/release/wav-to-flac-rs \
  --input /path/to/wavs \
  --include-glob "album_a/*.[wW][aA][vV]" \
  --exclude-glob "album_a/tmp_*" \
  --min-size-bytes 4096 \
  --max-size-bytes 200000000
```

### 断点续跑示例

首次使用 `--resume --report-json` 会生成检查点。后续运行核对 WAV、FLAC 和压缩级别后才会跳过转换。若输出缺失则重建。若已有输出对应已失效的检查点或缺少指纹的旧版成功记录，则须显式允许覆盖才能重建。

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
- `--timeout-seconds <SECONDS>`：单文件总时限，含转换、校验和重试。
- `--retry <N>`：失败重试次数。
- `--delete-source`：请求删除已完整归档并复核的源 WAV。
- `--yes`：仅在交互模式下自动同意删除确认。
- `--no-overwrite <BOOL>`：默认 `true`。
- `--reject-symlink <BOOL>`：默认 `true`。
- `--strict-walk <BOOL>`：默认 `true`。
- `--report-json <PATH>`：输出 JSON 报告。
- `--report-csv <PATH>`：输出 CSV 报告。
- `--resume-from <PATH>`：从历史 JSON 报告恢复。
- `--resume`：使用当前 `--report-json` 作为恢复来源。

## 报告与退出码

JSON 报告包含格式版本、转换结果、扫描错误、续跑检查点和清理记录。普通路径以字符串输出。非 Unicode 路径使用 `unix_bytes` 或 `windows_wide` 对象，CSV 将此对象写入路径字段。空批次的 CSV 仍包含表头。

报告文件须与媒体路径分开，建议为报告使用 `.json` 或 `.csv` 扩展名。

转换失败、扫描不完整、请求的清理未完成或报告写入失败时返回非零退出码。非严格扫描会继续处理可访问的目录，并在报告和退出码中体现漏扫。

## 测试与验收

```bash
cargo test --locked
cargo clippy --locked --all-targets --all-features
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

- 32 位整数样本与外来元数据归档、浮点拒绝、截断检测和源文件保护。
- 输出与报告路径冲突、连续续跑、非 Unicode 路径和失败后的半成品清理。
