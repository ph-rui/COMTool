# M4-WP1 远程监控状态栏实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 为 SSH 会话补上 C# 版远程监控：`remoteMonitor` 配置、`MON_*` 采集与解析、2 s 轮询引擎、SFTP 面板开关、底部状态栏分段与右键显隐/复制/保存。

**Architecture:** `comtool-core` 显式建模 `remoteMonitor`；`comtool-conn` 新增 `remote_monitor` 模块（纯解析/差分 + 轮询线程），SSH 连接在现有命令循环上挂一次性 exec 通道；`comtool-app` 新增 `monitor_ui`，每帧对齐“当前活动 SSH 标签 + 开关”并消费引擎事件，状态栏作为终端区底部面板绘制。

**Tech Stack:** Rust 2024 / `russh` 0.65 独立 channel exec / `std::thread` + `mpsc` / egui 0.37 / 既有 `serde_json`、`rfd`。本 WP 不新增第三方 crate。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.1、§4、§5、§6、§7、§8）。C# 行为源：`avalonia/src/COMTool.Connections/RemoteMonitor/{RemoteMonitor,RemoteMetricsParser,MonitorSnapshot}.cs`、`avalonia/src/COMTool.Core/Config/ComtoolConfig.cs`、`avalonia/src/COMTool.App/ViewModels/MainViewModel.Monitor.cs`、`avalonia/src/COMTool.App/Views/MainWindow.axaml.cs`。

## Global Constraints

- 依赖仅限 MIT/Apache-2.0/BSD；本 WP 不新增 crate。
- `config.json` 与 C# 双向兼容：新增字段带默认值，未知键经 `extra` 原样保留。
- 用户可见文案照 spec/C# 原文；菜单勾选项用 spec 的中文标签，复制/保存文本用 C# `MonitorSnapshot.Format` 格式。
- 不碰 10.0.9.2；不启动/终止 VM 上的 C# `COMTool.App.exe`。
- 采集只走当前活动 SSH 会话，不并发轮询多个标签；切标签/关标签立即停止旧轮询。
- 连续失败 2 次停止并清空状态栏；单次失败不终止；用户停止/会话关闭不记失败。
- 新增代码 `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- 中文注释；提交信息用 `feat(rust):` / `test(rust):` / `fix(rust):` / `docs(rust):`。

## Review Focus

1. **exec 隔离**：监控命令在独立 channel 执行，交互 shell 的输入输出不被打断；exec 超时 5 s 后返回错误而不是挂住 UI。
2. **切标签竞态**：A 标签轮询中切到 B，A 的迟到快照不得覆盖 B 的状态栏；关闭 A 后其句柄必须停止。
3. **失败阈值**：第一次 exec 异常/无 `MON_*` 段只跳过本轮；第二次立即停止、清空状态栏，且不因每帧 reconcile 立即重启。
4. **CPU 计数回退**：`/proc/stat` 重置导致 `dTotal <= 0` 时 CPU 段省略，不出现 0% 或 NaN。
5. **分区挂载点含空格**：`df` 输出 `12% /mnt/my disk` 必须解析为挂载点 `/mnt/my disk`，不能截成 `/mnt/my`。
6. **开关持久化**：SFTP 面板切换后 `sshSessions[i].monitor` 立即写盘；重启后按钮与轮询状态一致；未知字段不丢。
7. **非 Linux 远端**：无任何可解析段按 unsupported 处理，连续两次后停止，不弹崩溃。

---

### Task 1: `remoteMonitor` 配置模型

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`
- Modify: `comtool-rs/crates/comtool-core/src/lib.rs`
- Test: `comtool-rs/crates/comtool-core/tests/config_roundtrip.rs`

**Interfaces:**
- Produces:
  - `RemoteMonitorConfig { show_host: bool, show_cpu: bool, show_ram: bool, show_net_up: bool, show_net_down: bool, show_uptime: bool, show_partitions: bool, extra: HashMap<String, Value> }`（`#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`），`Default` 七项全 `true`。
  - `AppConfig.remote_monitor: RemoteMonitorConfig`（JSON 键 `remoteMonitor`）。
  - 顶层再导出 `RemoteMonitorConfig`。

- [x] **Step 1: 写失败测试**

在 `crates/comtool-core/tests/config_roundtrip.rs` 追加：

```rust
#[test]
fn remote_monitor_defaults_and_unknown_keys() {
    let cfg: AppConfig = serde_json::from_str(
        r#"{"remoteMonitor":{"show_cpu":false,"future":1}}"#,
    )
    .unwrap();
    assert!(!cfg.remote_monitor.show_cpu);
    assert!(cfg.remote_monitor.show_host);
    assert!(cfg.remote_monitor.show_net_down);
    assert_eq!(cfg.remote_monitor.extra["future"], 1);

    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains(r#""show_host":true"#));
    assert!(text.contains(r#""future":1"#));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
}

#[test]
fn missing_remote_monitor_uses_csharp_defaults() {
    let cfg: AppConfig = serde_json::from_str("{}").unwrap();
    assert!(cfg.remote_monitor.show_host);
    assert!(cfg.remote_monitor.show_partitions);
    assert!(cfg.remote_monitor.extra.is_empty());
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-core --test config_roundtrip remote_monitor -v`
Expected: FAIL，`AppConfig` 没有 `remote_monitor` 字段。

- [x] **Step 3: 实现模型**

在 `config.rs` 的 `SshSession` 之前新增：

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteMonitorConfig {
    #[serde(rename = "show_host", default = "def_true")]
    pub show_host: bool,
    #[serde(rename = "show_cpu", default = "def_true")]
    pub show_cpu: bool,
    #[serde(rename = "show_ram", default = "def_true")]
    pub show_ram: bool,
    #[serde(rename = "show_net_up", default = "def_true")]
    pub show_net_up: bool,
    #[serde(rename = "show_net_down", default = "def_true")]
    pub show_net_down: bool,
    #[serde(rename = "show_uptime", default = "def_true")]
    pub show_uptime: bool,
    #[serde(rename = "show_partitions", default = "def_true")]
    pub show_partitions: bool,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}
```

`Default` 用结构体字面量把七项设为 `true`、`extra` 为空。给 `AppConfig` 加：

```rust
#[serde(rename = "remoteMonitor", default)]
pub remote_monitor: RemoteMonitorConfig,
```

并在 `AppConfig::default()` 与 `lib.rs` 的 `pub use config::{...}` 中补上。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-core --test config_roundtrip -v`
Expected: PASS（含原有 fixture 用例）。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core/src/config.rs comtool-rs/crates/comtool-core/src/lib.rs comtool-rs/crates/comtool-core/tests/config_roundtrip.rs
git commit -m "feat(rust): 建模 remoteMonitor 配置（M4-WP1）"
```

---

### Task 2: `MON_*` 解析、差分与状态行格式

**Files:**
- Create: `comtool-rs/crates/comtool-conn/src/remote_monitor.rs`
- Modify: `comtool-rs/crates/comtool-conn/src/lib.rs`
- Test: `comtool-rs/crates/comtool-conn/tests/remote_monitor.rs`

**Interfaces:**
- Produces:
  - `pub const DUMP_SCRIPT: &str`
  - `pub const DEFAULT_INTERVAL: Duration`（2 s）
  - `pub const MAX_CONSECUTIVE_FAILURES: u32`（2）
  - `MonitorOptions { show_host, show_cpu, show_ram, show_net_up, show_net_down, show_uptime, show_partitions }`，`From<&RemoteMonitorConfig>`。
  - `DumpData { host: Option<String>, cpu: Option<(i64,i64)>, mem: Option<(i64,i64)>, net: Option<(i64,i64)>, uptime_seconds: Option<f64>, partitions: Option<Vec<(String,u8)>> }`，`has_any_section()`。
  - `MonitorSnapshot { host, cpu_percent, ram, net_up_mbps, net_down_mbps, uptime, partitions }`（`#[derive(Debug, Clone, PartialEq)]`），`format(&self, MonitorOptions) -> String`。
  - `parse_dump(&str) -> DumpData`、`cpu_delta(Option<(i64,i64)>, Option<(i64,i64)>) -> Option<f64>`、`net_rate(Option<(i64,i64)>, Option<(i64,i64)>, f64) -> (f64, f64)`、`format_uptime(f64) -> String`。

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-conn/tests/remote_monitor.rs`：

```rust
use comtool_conn::remote_monitor::{
    MonitorOptions, MonitorSnapshot, cpu_delta, format_uptime, net_rate, parse_dump,
};

const SAMPLE: &str = "MON_HOST=box\n\
MON_CPU=cpu  10 0 5 80 5 0 0 0 0 0\n\
MON_MEM=MemTotal: 8000000 kB|MemAvailable: 6000000 kB|\n\
MON_UP=93784.12 100.0\n\
MON_NET=1000 2000\n\
MON_DF=12% /mnt/my disk|80% /|";

#[test]
fn parses_all_sections_and_keeps_mount_spaces() {
    let d = parse_dump(SAMPLE);
    assert_eq!(d.host.as_deref(), Some("box"));
    assert_eq!(d.cpu, Some((85, 100)));
    assert_eq!(d.mem, Some((8_000_000, 2_000_000)));
    assert_eq!(d.net, Some((1000, 2000)));
    assert_eq!(d.uptime_seconds, Some(93784.12));
    assert_eq!(
        d.partitions.as_deref(),
        Some(&[("/mnt/my disk".to_string(), 12), ("/".to_string(), 80)][..])
    );
    assert!(d.has_any_section());
}

#[test]
fn invalid_sections_are_none_and_non_linux_is_empty() {
    let d = parse_dump("MON_CPU=garbage\nMON_MEM=Memory: 1 kB\nMON_DF=none\nhello\n");
    assert!(d.cpu.is_none());
    assert!(d.mem.is_none());
    assert!(d.partitions.is_none());
    assert!(!d.has_any_section());
    assert!(!parse_dump("").has_any_section());
}

#[test]
fn cpu_and_net_deltas_match_csharp() {
    assert_eq!(cpu_delta(Some((80, 100)), Some((85, 120))), Some(75.0));
    assert_eq!(cpu_delta(Some((80, 100)), Some((80, 100))), None);
    assert_eq!(cpu_delta(None, Some((80, 100))), None);

    let (up, down) = net_rate(Some((0, 0)), Some((1_250_000, 2_500_000)), 2.0);
    assert_eq!(up, 5.0);
    assert_eq!(down, 10.0);
    assert_eq!(net_rate(None, Some((1, 2)), 2.0), (0.0, 0.0));
    assert_eq!(net_rate(Some((9, 9)), Some((1, 1)), 2.0), (0.0, 0.0));
}

#[test]
fn uptime_uses_largest_unit_with_singular() {
    assert_eq!(format_uptime(86_400.0), "1 day");
    assert_eq!(format_uptime(172_800.0), "2 days");
    assert_eq!(format_uptime(3_600.0), "1 hour");
    assert_eq!(format_uptime(7_200.0), "2 hours");
    assert_eq!(format_uptime(120.0), "2 min");
    assert_eq!(format_uptime(9.0), "9 s");
}

#[test]
fn format_omits_hidden_and_missing_segments() {
    let snap = MonitorSnapshot {
        host: Some("box".into()),
        cpu_percent: Some(42.4),
        ram: Some((1.5, 8.0)),
        net_up_mbps: Some(0.12),
        net_down_mbps: Some(1.5),
        uptime: Some(86_400.0),
        partitions: Some(vec![("/".into(), 80)]),
    };
    let all = MonitorOptions::default();
    assert_eq!(
        snap.format(all),
        "box  42%  1.50 GB / 8.00 GB  ↑0.12Mb/s ↓1.50Mb/s  1 day  /: 80%"
    );

    let no_cpu = MonitorOptions { show_cpu: false, ..all };
    assert!(!snap.format(no_cpu).contains("42%"));
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-conn --test remote_monitor -v`
Expected: FAIL，模块/函数不存在。

- [x] **Step 3: 实现解析与格式**

`DUMP_SCRIPT` 逐字使用 spec §3.1 的单行脚本（raw string 即可）。解析按 C# 规则：

- 逐行 `trim_end_matches(['\r',' ','\t'])`，`starts_with("MON_")` 且 `=` 位置 `>= 5`；空值跳过。
- CPU 需至少 5 个字段且首字段 `cpu`；`total` 为第 1.. 全部字段和，`idle` 只加第 4、5 字段。
- Mem 用 `|` 分 token，`MemTotal:` / `MemAvailable:` 取第一段数字；`avail > total` → `None`。
- Net 取前两个空白分隔整数 `(rx, tx)`。
- DF 每个 `|` token 在第一个 `%` 处切分；`%` 前整数、`%` 后 `trim` 非空；缺失返回 `None`。
- `format` 段间两个空格；网络上传/下载同一段内一个空格；`{:0.2}`；分区 `挂载点: N%` 空格连接。
- CPU 百分比取整用 `f64::round` 后转 `i32`。C# `Math.Round` 为银行家舍入，恰为 `.5` 时可能与 Rust 差 1；该差异只在半整数边界出现，记录为已知偏差。

`MonitorOptions` 实现 `Default`（全 true）和 `From<&RemoteMonitorConfig>`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-conn --test remote_monitor -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-conn/src/remote_monitor.rs comtool-rs/crates/comtool-conn/src/lib.rs comtool-rs/crates/comtool-conn/tests/remote_monitor.rs
git commit -m "feat(rust): MON 指标解析与状态行格式（M4-WP1）"
```

---

### Task 3: 轮询引擎与失败策略

**Files:**
- Modify: `comtool-rs/crates/comtool-conn/src/remote_monitor.rs`
- Test: `comtool-rs/crates/comtool-conn/tests/remote_monitor.rs`

**Interfaces:**
- Produces:
  - `pub enum SampleOutcome { Snapshot(MonitorSnapshot), Skip, Failed(&'static str) }`（`#[derive(Debug, Clone, PartialEq)]`）
  - `pub struct MonitorEngine`；`new()`、`reset()`、`poll(&mut self, source: &dyn Fn() -> Result<String, String>, now: Instant) -> SampleOutcome`。
  - `pub enum MonitorEvent { Snapshot(MonitorSnapshot), Failed(&'static str) }`
  - `pub type ExecSource = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>`（本任务先定义，Task 4 接到 SSH）。
  - `pub struct MonitorHandle`；`try_recv() -> Option<MonitorEvent>`、`stop()`，`Drop` 自动停止。
  - `pub fn spawn_monitor(source: ExecSource, interval: Duration) -> MonitorHandle`。

- [x] **Step 1: 写失败测试**

在 `crates/comtool-conn/tests/remote_monitor.rs` 追加：

```rust
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use comtool_conn::remote_monitor::{MonitorEngine, SampleOutcome, spawn_monitor, MonitorEvent};

#[test]
fn engine_first_sample_has_no_rate_then_uses_deltas() {
    let mut engine = MonitorEngine::new();
    let t0 = Instant::now();
    let first = engine.poll(&|| Ok(SAMPLE.to_string()), t0);
    let SampleOutcome::Snapshot(first) = first else { panic!("first") };
    assert!(first.cpu_percent.is_none());
    assert!(first.net_up_mbps.is_none());
    assert!(first.net_down_mbps.is_none());

    let second = engine.poll(&|| Ok(SAMPLE.to_string()), t0 + Duration::from_secs(2));
    let SampleOutcome::Snapshot(second) = second else { panic!("second") };
    assert!(second.cpu_percent.is_some());
    assert_eq!(second.net_up_mbps, Some(0.0));
    assert_eq!(second.net_down_mbps, Some(0.0));
}

#[test]
fn two_consecutive_failures_stop_one_is_tolerated() {
    let mut engine = MonitorEngine::new();
    let t0 = Instant::now();
    assert_eq!(engine.poll(&|| Err("boom".into()), t0), SampleOutcome::Skip);
    assert_eq!(
        engine.poll(&|| Err("boom".into()), t0 + Duration::from_secs(2)),
        SampleOutcome::Failed("transport")
    );

    let mut engine = MonitorEngine::new();
    assert_eq!(engine.poll(&|| Ok(String::new()), t0), SampleOutcome::Skip);
    assert_eq!(
        engine.poll(&|| Ok("not linux".into()), t0 + Duration::from_secs(2)),
        SampleOutcome::Failed("unsupported")
    );
}

#[test]
fn success_resets_failure_counter() {
    let mut engine = MonitorEngine::new();
    let t0 = Instant::now();
    assert_eq!(engine.poll(&|| Err("x".into()), t0), SampleOutcome::Skip);
    assert!(matches!(
        engine.poll(&|| Ok(SAMPLE.to_string()), t0 + Duration::from_secs(1)),
        SampleOutcome::Snapshot(_)
    ));
    assert_eq!(
        engine.poll(&|| Err("x".into()), t0 + Duration::from_secs(2)),
        SampleOutcome::Skip
    );
}

#[test]
fn spawn_monitor_pushes_snapshot_and_stops() {
    let calls = AtomicUsize::new(0);
    let source: comtool_conn::remote_monitor::ExecSource =
        std::sync::Arc::new(move |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(SAMPLE.to_string())
        });
    let mut handle = spawn_monitor(source, Duration::from_millis(10));
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut got = false;
    while Instant::now() < deadline {
        if let Some(MonitorEvent::Snapshot(_)) = handle.try_recv() {
            got = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(got, "expected a snapshot event");
    handle.stop();
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-conn --test remote_monitor engine -v`
Expected: FAIL，`MonitorEngine` 未定义。

- [x] **Step 3: 实现引擎**

`MonitorEngine::poll`：

1. `source()`；`Err` → `failures += 1`，达到 `MAX_CONSECUTIVE_FAILURES` 返回 `Failed("transport")`，否则 `Skip`。
2. `Ok(raw)` → `parse_dump`；`!has_any_section()` → 同 unsupported。
3. 成功：`failures = 0`；CPU 用 `cpu_delta(prev, cur)`，且仅在 `cur` 存在时更新 `prev_cpu`。
4. 网络：首次 `prev_net` 为 `None` 时快照的两个速率都给 `None`（spec §3.1）；之后按 `now - prev_sample` 求秒差，`net_rate` 更新。
5. RAM：`used_kb / 1048576.0`、`total_kb / 1048576.0`；uptime 秒转 `f64`；分区直接克隆。
6. `spawn_monitor` 起名为 `remote-monitor` 的线程，循环 `engine.poll(&*source, Instant::now())`，发送 `MonitorEvent`；每 25 ms 检查停止标志，`interval` 到点再采样。`Drop` 发停止并 `join`（最多等待当前 exec 超时）。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-conn --test remote_monitor -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-conn/src/remote_monitor.rs comtool-rs/crates/comtool-conn/tests/remote_monitor.rs
git commit -m "feat(rust): 远程监控轮询引擎与失败停止（M4-WP1）"
```

---

### Task 4: SSH 一次性 exec 通道

**Files:**
- Modify: `comtool-rs/crates/comtool-conn/src/conn.rs`
- Modify: `comtool-rs/crates/comtool-conn/src/ssh.rs`
- Test: `comtool-rs/crates/comtool-conn/src/ssh.rs`（模块内测试）

**Interfaces:**
- Consumes: `ExecSource`（Task 3）。
- Produces:
  - `Conn::exec_source(&self) -> Option<ExecSource>`，默认 `None`。
  - `SshConn` 返回 `Some`：闭包向命令循环发送 `Cmd::Exec { script, reply }`，阻塞等待 `recv_timeout(5 s)`。
  - `run_session` 收到 `Cmd::Exec` 后用 `tokio::spawn` 在独立 channel 执行 `exec_once`，不阻塞读循环。

- [x] **Step 1: 写失败测试**

在 `ssh.rs` 的 `#[cfg(test)] mod tests` 内追加（若已有模块则并入）：

```rust
#[test]
fn local_conn_has_no_exec_source() {
    let conn = crate::local::open_local_command("true", &[], 80, 24).unwrap();
    assert!(conn.exec_source().is_none());
}

#[test]
fn exec_source_returns_reply_and_times_out() {
    let (tx, rx) = std::sync::mpsc::channel();
    let status = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(ST_OPEN));

    let source = super::exec_source_with_timeout(
        tx.clone(),
        status.clone(),
        std::time::Duration::from_millis(50),
    );
    std::thread::spawn(move || {
        if let Ok(Cmd::Exec { reply, .. }) = rx.recv() {
            let _ = reply.send(Ok("out".into()));
        }
    });
    assert_eq!(source("echo hi").unwrap(), "out");

    let (tx2, _rx2) = std::sync::mpsc::channel();
    let source2 = super::exec_source_with_timeout(
        tx2,
        status,
        std::time::Duration::from_millis(20),
    );
    assert!(source2("sleep 99").is_err());
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-conn ssh::tests::exec_source -v`
Expected: FAIL，`exec_source_with_timeout` / `Cmd::Exec` 不存在。

- [x] **Step 3: 实现**

- `conn.rs`：`pub type ExecSource = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;`，`Conn` 加默认方法 `fn exec_source(&self) -> Option<ExecSource> { None }`。
- `ssh.rs`：`enum Cmd` 增加 `Exec { script: String, reply: mpsc::Sender<Result<String, String>> }`；新增 `fn exec_source_with_timeout(tx: mpsc::Sender<Cmd>, status: Arc<AtomicU8>, timeout: Duration) -> ExecSource`，先检查 `ST_OPEN`，发送后 `recv_timeout`。
- `SshConn::exec_source` 调 `exec_source_with_timeout(self.cmd_tx.clone()?, Arc::clone(&self.status), Duration::from_secs(5))`。
- `run_session` 的 `Cmd::Exec` 分支：克隆 `client::Handle`，`tokio::spawn` 调 `exec_once`，结果回 `reply`。`exec_once` 打开 session、`exec(true, script)`，循环 `timeout(5s, channel.wait())` 收集 `ChannelMsg::Data`，遇 `Eof`/`Close`/`None` 结束；超时返回 `Err("ssh: exec timeout")`；输出 `String::from_utf8_lossy`。
- `Cmd::Stop` 时已 spawn 的 exec 任务随 runtime 退出，无需额外 join。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-conn ssh::tests::exec_source -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-conn/src/conn.rs comtool-rs/crates/comtool-conn/src/ssh.rs
git commit -m "feat(rust): SSH 一次性 exec 采集通道（M4-WP1）"
```

---

### Task 5: 监控状态机、标签对齐与 SFTP 开关

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/monitor_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/tabs.rs`
- Modify: `comtool-rs/crates/comtool-app/src/sftp_pane.rs`
- Modify: `comtool-rs/crates/comtool-app/src/sftp_ui.rs`
- Test: `comtool-rs/crates/comtool-app/tests/monitor_ui.rs`

**Interfaces:**
- Consumes: `ExecSource`、`MonitorHandle`、`MonitorEvent`、`MonitorSnapshot`、`MonitorOptions`。
- Produces:
  - `Tab.monitor_enabled: bool`、`Tab.ssh_browser_auto_opened: bool`。
  - `SftpPane.monitor_enabled: bool`；`SftpAct::SetMonitor(bool)`。
  - `MonitorUiState { handle, tab_id, snapshot, cpu_history: VecDeque<f64>, suppressed_tab: Option<u64>, last_error: Option<&'static str>, save_prompt: Option<String> }`，`new`、`stop`、`push_cpu`、`formatted(&RemoteMonitorConfig) -> String`、`is_active()`。
  - `monitor_ui::reconcile(app: &mut ComtoolApp)`：每帧消费事件、按活动标签启停、自动切 SSH 浏览器页。
  - `monitor_ui::monitor_target_matches(handle_tab_id: u64, active_tab_id: Option<u64>) -> bool`：句柄目标仍等于活动 tab 才继续。
  - `ComtoolApp::set_session_monitor(&mut self, key: &str, enabled: bool)`：写 `cfg.ssh_sessions` 并保存。
  - `ComtoolApp::set_monitor_enabled(&mut self, tab_id: u64, enabled: bool)`：同步 tab/pane/config。

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-app/tests/monitor_ui.rs`：

```rust
use comtool_core::AppConfig;

fn app(tag: &str) -> (comtool_app::app::ComtoolApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-mon-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        r#"{"sshSessions":[{"key":"u@h:22","host":"h","user":"u","monitor":false,"custom":7}]}"#,
    )
    .unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().unwrap();
    (comtool_app::app::ComtoolApp::new(cfg, fonts, path.clone()), path)
}

#[test]
fn monitor_toggle_persists_and_preserves_extra() {
    let (mut app, path) = app("persist");
    app.set_session_monitor("u@h:22", true);
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["sshSessions"][0]["monitor"], true);
    assert_eq!(raw["sshSessions"][0]["custom"], 7);
}

#[test]
fn cpu_history_keeps_last_28_samples() {
    let mut state = comtool_app::monitor_ui::MonitorUiState::new();
    for i in 0..40 {
        state.push_cpu(Some(i as f64));
    }
    assert_eq!(state.cpu_history.len(), 28);
    assert_eq!(state.cpu_history.front().copied(), Some(12.0));
    assert_eq!(state.cpu_history.back().copied(), Some(39.0));
}

#[test]
fn monitor_target_matches_only_active_tab() {
    use comtool_app::monitor_ui::monitor_target_matches;
    assert!(monitor_target_matches(7, Some(7)));
    assert!(!monitor_target_matches(7, Some(8)), "切走后旧句柄必须停");
    assert!(!monitor_target_matches(7, None));
}

#[test]
fn formatted_uses_remote_monitor_options() {
    let mut state = comtool_app::monitor_ui::MonitorUiState::new();
    state.snapshot = Some(comtool_conn::remote_monitor::MonitorSnapshot {
        host: Some("box".into()),
        cpu_percent: Some(10.0),
        ram: None,
        net_up_mbps: None,
        net_down_mbps: None,
        uptime: None,
        partitions: None,
    });
    let mut cfg = comtool_core::RemoteMonitorConfig::default();
    cfg.show_cpu = false;
    assert_eq!(state.formatted(&cfg), "box");
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test monitor_ui -v`
Expected: FAIL，`monitor_ui` / `set_session_monitor` 不存在。

- [x] **Step 3: 实现状态机与开关**

- `MonitorUiState::new()`：空句柄、28 容量 `VecDeque`、`save_prompt = None`。`push_cpu` 推入并裁剪到 28。
- `formatted` 用 `snapshot.format(MonitorOptions::from(cfg))`。
- `set_session_monitor`：按 `key` 找到 SSH 会话，改 `monitor`，`save_config()`。
- `set_monitor_enabled`：按 tab id 找 tab，更新 `tab.monitor_enabled` 与 `tab.sftp.monitor_enabled`，`session_id` 非空时调 `set_session_monitor`；清 `suppressed_tab` 若等于该 tab。
- `do_open_ssh_conn`：新 tab 的 `monitor_enabled = s.monitor`，`ssh_browser_auto_opened = false`；`SftpPane::new` 用 `session.monitor` 初始化 `monitor_enabled`。
- `SftpAct::SetMonitor(bool)`；`draw_footer` 返回 `Vec<SftpAct>`，底部通栏按钮 `远程监控`，按下推 `SetMonitor(!pane.monitor_enabled)`；`apply_sftp_act` 调 `set_monitor_enabled`。
- `reconcile` 顺序：
  1. 收集并消费当前句柄事件；`Snapshot` 覆盖 `snapshot` 并 `push_cpu`；`Failed(reason)` 停句柄、清快照、记 `suppressed_tab = tab_id`、`last_error = Some(reason)`。
  2. 取活动 tab：若 `!monitor_target_matches(handle.tab_id, Some(active.id))`、或 tab 不满足 `SSH + Open + monitor_enabled + sftp.is_some()` → stop。
  3. 若活动 tab 满足且 `suppressed_tab != tab.id` 且无句柄 → `conn.exec_source()` 取源，`spawn_monitor(src, DEFAULT_INTERVAL)`。
  4. SSH 首次 `Open` 且 `!ssh_browser_auto_opened` → 置位并 `sidebar_tab = SshBrowser`。
  5. 同步 `pane.monitor_enabled = tab.monitor_enabled`。
- `app.ui` 在 `let dirty = self.pump_all()` 之后调用一次 `monitor_ui::reconcile(self)`；reconcile 只做状态推进与启停，不绘制。活动连接已有 0.1 s 低频重绘，快照到达后 100 ms 内可见。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test monitor_ui -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/monitor_ui.rs comtool-rs/crates/comtool-app/src/lib.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/src/tabs.rs comtool-rs/crates/comtool-app/src/sftp_pane.rs comtool-rs/crates/comtool-app/src/sftp_ui.rs comtool-rs/crates/comtool-app/tests/monitor_ui.rs
git commit -m "feat(rust): 监控状态机与 SFTP 远程监控开关（M4-WP1）"
```

---

### Task 6: 底部状态栏、分段绘制与右键菜单

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/monitor_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Test: `comtool-rs/crates/comtool-app/tests/monitor_ui.rs`

**Interfaces:**
- Produces:
  - `monitor_ui::draw_status_bar(app: &mut ComtoolApp, ui: &mut egui::Ui)`：监控有快照时画分段，否则画常规状态文案。
  - `monitor_ui::draw_save_prompt(app: &mut ComtoolApp, ctx: &egui::Context)`：非 Windows 的保存路径输入窗。
  - `monitor_ui::default_monitor_file_name(now: SystemTime) -> String`。
  - `monitor_ui::save_monitor_text(path: &Path, text: &str) -> Result<(), String>`。
  - 常量 `CPU_BAR_COLUMNS = 28`、`CPU_BAR_MAX_HEIGHT = 18.0`、`CPU_BAR_COLUMN_WIDTH = 2.0`。

- [x] **Step 1: 写失败测试**

追加：

```rust
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn default_file_name_is_utc_compact() {
    // 2026-12-02 03:04:05 UTC
    let t = UNIX_EPOCH + Duration::from_secs(1_796_180_645);
    assert_eq!(
        comtool_app::monitor_ui::default_monitor_file_name(t),
        "remote-monitor-20261202-030405.txt"
    );
}

#[test]
fn save_text_creates_utf8_file() {
    let dir = std::env::temp_dir().join(format!("comtool-mon-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.txt");
    comtool_app::monitor_ui::save_monitor_text(&path, "↑1.00Mb/s").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "↑1.00Mb/s");
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test monitor_ui default_file_name -v`
Expected: FAIL。

- [x] **Step 3: 实现绘制与菜单**

- 时间戳用 `civil_from_days`（Howard Hinnant）从 UNIX 秒算 UTC 年月日，格式 `remote-monitor-{yyyyMMdd}-{HHmmss}.txt`；不引新 crate。C# 用本地时间，Rust 用 UTC，记录为 spec 偏离 12。
- `draw_status_bar`：
  - 无快照：一行 `tab.conn.status_line()` 或 `status_text(&tab.status)`，字号 `.small()`。
  - 有快照：`ui.horizontal_wrapped`，每个指标一个 `egui::Frame`：浅色 `fill #ffffff` / 深色 `#2b2b2b`，`stroke` 1 px 浅色 `#d0d0d0` / 深色 `#3a3a3a`，`corner_radius(3)`、`inner_margin(4,1)`（WP2 接入主题后再改为 `theme.mon_seg_*`）。顺序：主机、CPU、RAM、上传、下载、运行时间、分区。
  - CPU 盒文本 `CPU {pct}%`，后接 28 列，每列宽 2 px、高 `18 * pct/100`；颜色按阈值：`>=80` 红 `#d84a2f`、`>=50` 橙 `#e8a31a`、其余绿 `#2e9e4f`；按 `cpu_history` 从左到右画。
  - RAM `RAM {:.2} GB / {:.2} GB`；上传 `↑{:.2} Mb/s`；下载 `↓{:.2} Mb/s`；运行时间 `UP {format_uptime}`；分区 `{mount}: {pct}%`，`>=80` 用警示色（浅色 `#d84a2f` / 深色 `#ff6b6b`）。
  - 隐藏/缺失段不占位。
  - `response.context_menu`：`复制(O)` 写 `state.formatted(cfg)` 到剪贴板；`保存到文件(P)` 保存当前状态栏文本：Windows 用 `rfd::FileDialog`（该调用置于 `#[cfg(windows)]` 分支；`rfd` 只在 Windows 依赖），标题 `Save remote monitor status`、默认名 `default_monitor_file_name(SystemTime::now())`；其他平台把默认名写入 `state.save_prompt`，由 `draw_save_prompt` 弹出路径输入窗（`保存`/`取消`）。写 UTF-8；成功后 `state.last_error = None`，失败写 `last_error`。分隔线；7 个 `ui.checkbox`，标签依次 `显示主机信息(Q)`、`CPU(C)`、`RAM(R)`、`网络上传(S)`、`网络下载(T)`、`正常运行时间(X)`、`分区信息(Z)`。菜单前后比较 `cfg.remote_monitor`，有变化即 `save_config()`。
- `draw_save_prompt`：`egui::Window::new("Save remote monitor status")`，单行输入路径，`保存` 调 `save_monitor_text`；成功清空输入并关闭，失败保留窗口并显示错误。
- `app.ui` 在绘制状态栏之后调用 `monitor_ui::draw_save_prompt(self, &ctx)`。
- 在 `app.ui` 的 tab 条 `Panel::top("comtool_tabs")` 之后、`sidebar::draw_sidebar` 之前声明根级 `egui::Panel::bottom("comtool_status_bar").show(ui, |ui| monitor_ui::draw_status_bar(self, ui));`，状态栏横贯整窗、位于侧栏与中央区之下。
- 顶部 tab 条右侧移除常规状态文案，只保留 Zmodem 进度/取消；常规状态由底部状态栏显示。

- [x] **Step 4: 运行测试与 clippy**

Run: `cargo test -p comtool-app --test monitor_ui -v`
Expected: PASS。
Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 无告警。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/monitor_ui.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/tests/monitor_ui.rs
git commit -m "feat(rust): 远程监控状态栏与右键菜单（M4-WP1）"
```

---

### Task 7: VM 验收与截图

**Files:**
- Create: `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp1-report.md`（实施回填）
- Create: `docs/superpowers/plans/assets/m4-wp1-monitor.png`

**Interfaces:**
- Consumes: 前六个任务的成果。

- [x] **Step 1: 本机单测与 clippy**

Run: `cargo test --workspace`
Expected: 0 failed。
Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 无告警。

- [x] **Step 2: VM 原生构建**

在 `172.16.66.163` 的会话 1 外执行（不终止 C# 进程）：
`set AWS_LC_SYS_PREBUILT_NASM=1 && cargo build -p comtool-app`
Expected: 构建成功。

- [x] **Step 3: 连接本地 SSH 验收**

用 `ssh -p 2222` 建立 Rust 会话，开启 SFTP 面板底部 `远程监控`，等待 ≥3 个采样周期。核对：
- 状态栏出现主机、CPU、RAM、上传、下载、运行时间、分区；
- CPU 与 `top`/`/proc/stat` 同量级；
- RAM 与 `free -m` 同量级；
- 分区与 `df -P` 一致；
- 复制文本与状态栏数值一致。

- [x] **Step 4: 截图**

用 RDP/PrintWindow 保存 `docs/superpowers/plans/assets/m4-wp1-monitor.png`，记录 SHA-256。

- [x] **Step 5: 回填并提交**

在 report 中记录命令、结果、截图哈希、与 C# 的数值对照。提交：

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp1-report.md docs/superpowers/plans/assets/m4-wp1-monitor.png
git commit -m "docs(rust): M4-WP1 远程监控验收回填"
```
