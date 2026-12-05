# Windows 目标构建告警清理

清理 UI 原生修复报告 §7 曾登记的 Windows-only 告警（原第 7 项）。这些代码路径只在
Windows target 编译时暴露，本机 Linux `clippy -D warnings` 不覆盖。

## 范围与约束

1. 只做条件编译与去 `mut` 的精确化，不改变运行时行为。
2. 不新增依赖，不改 `config.json`。
3. 保证 Linux 测试与 `clippy -D warnings` 继续全绿。
4. VM 重建后 `cargo build -p comtool-app` 无告警。

## 告警与处理

| 位置 | 告警 | 处理 |
| --- | --- | --- |
| `crates/comtool-conn/src/sftp.rs` | `let mut ft` 不需可变 | 去掉 `mut` |
| `crates/comtool-conn/src/sftp.rs` | `civil_from_days` 在 Windows 未使用 | 加 `#[cfg(any(unix, test))]`，仅 Unix 回退与单测编译 |
| `crates/comtool-app/src/smoke.rs` | `std::io::Write` / `open_serial` / `SerialParams` 未使用 | 三个导入加 `#[cfg(unix)]`，仅 pty 路径使用 |
| `crates/comtool-app/src/app.rs` | `tab_id` 在 Windows 未使用 | 两个原生对话框分支内 `let _ = tab_id;` |
| `crates/comtool-app/src/app.rs` | `set_pane_prompt` 在 Windows 未使用 | 方法加 `#[cfg(not(windows))]` |
| `crates/comtool-app/src/app.rs` | `Prompt` / `PromptMode` 导入未使用 | 拆出 `#[cfg(not(windows))]` 导入 |

## 验证

- 本机 `cargo test --workspace`：53 个测试目标、578 项通过。
- 本机 `cargo clippy --workspace --all-targets -- -D warnings`：无告警。
- VM `cargo build -p comtool-app`：rc=0，日志无 `warning`。
- 部署产物：`C:\Users\zhangrui\COMTool-Rust\comtool-app.exe`，
  84,889,088 B，2026-12-05 12:29:39。
