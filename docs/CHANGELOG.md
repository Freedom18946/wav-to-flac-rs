# 更新日志

## 版本 0.3.0 (2026-02-22)

### 安全修复

- 修复了交互输入在 `stdin EOF` 下的高频死循环问题（DoS 风险）。
- 增加输出符号链接防护：默认拒绝写入 symlink 输出路径。
- 默认启用 no-overwrite，避免误覆盖现有目标文件。
- 修复目录扫描错误被静默吞掉的问题：默认严格模式下遍历错误将直接失败。
- 扩展名识别改为大小写不敏感（支持 `.WAV`）。

### 新增功能

- 非交互运行参数：
  - `--input`
  - `--compression`
  - `--delete-source`
  - `--yes`
- 安全配置参数：
  - `--no-overwrite <BOOL>`
  - `--reject-symlink <BOOL>`
  - `--strict-walk <BOOL>`
- 资源控制参数：
  - `--jobs`
  - `--timeout-seconds`
  - `--retry`
- 过滤参数：
  - `--include-glob` / `--exclude-glob`
  - `--min-size-bytes` / `--max-size-bytes`
- 报告与恢复：
  - `--report-json`
  - `--report-csv`
  - `--resume-from`
  - `--resume`

### 测试改进

- 新增并通过以下集成测试：
  - no-overwrite 跳过逻辑。
  - symlink 拒绝写入。
  - 失败重试次数。
  - 单文件超时失败路径。
  - glob/大小过滤。
  - 大小写扩展名匹配。
  - 删除确认交互（含 EOF）。
  - 报告写入与断点续跑加载。

### 文档更新

- 全面重写 `README.md`，补充新参数与使用示例。
- 更新 `docs/ARCHITECTURE.md`，反映新模块与数据流。
