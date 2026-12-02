# M3-WP8 Cron、Iperf 与 NFS/VNC 占位实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 `comtool-servers` 中实现 Cron 调度与 Iperf 子进程引擎，在 `comtool-app` 中接入 Cron 自启与四个剩余面板（NFS/VNC 为占位），补齐 `servers` 配置建模，使 M3 九行服务器的行为与 C# v0.01 一致。

**Architecture:** Cron 与 Iperf 都实现现有 `ServerHost` trait。Cron 用独立线程 250 ms 轮询本地时间，命中后经系统 shell 执行命令；Iperf 查找随包二进制或 PATH 中的 `iperf3`，以 `-s -p PORT` 子进程运行并逐行转发输出。随包 iperf3 在 Windows 上释放到 `<exe目录>/iperf3/`，与 C# `IperfBinary` 同路径。NFS/VNC 继续由 `placeholder_message()` 写一行日志并保持未运行，但补齐与 C# 一致的设置面板。

**Tech Stack:** Rust 2024 / std 线程与进程 / 既有 `LogQueue` / `include_bytes!` 捆绑 iperf3（BSD-3-Clause）与 `cygwin1.dll`。本 WP 不新增 crate。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m3-design.md`（§5.6、§5.7、§5.8、§5.9）。C# 行为源：`avalonia/src/COMTool.Connections/Servers/CronServer.cs`、`IperfServer.cs`、`avalonia/src/COMTool.App/Services/IperfBinary.cs`、`avalonia/src/COMTool.App/Services/CronAutoStart.cs`、`avalonia/src/COMTool.App/ViewModels/Tools/ServersManagementViewModel.cs`、`avalonia/src/COMTool.App/Views/ServersManagementWindow.axaml`。

## Global Constraints

- 依赖仅限 MIT/Apache-2.0/BSD；本 WP 不新增 crate。iperf3 为 BSD-3-Clause，`cygwin1.dll` 分发条款与 C# 版现状相同，许可证随仓库保存。
- 用户可见文案照 C# 原文，含全角冒号、换行与已有引号瑕疵（NFS 描述 `- 整个 " 目录将被共享和导出`）。
- `config.json` 与 C# 双向兼容：`servers` 九段全部显式建模，未知段仍经 `extra` 原样保留。
- Cron 表达式语义照 C#：5 段、`*`/`N`/`A-B`/`*/N`/`A-B/N`/`N/N`、逗号列表、周 0 = 周日、日与周同时受限取 **AND**、制表符不作分隔符、错误文案逐字一致。
- Cron 每分钟最多执行一次：以 `(年, 月, 日, 时, 分)` 为键，不按 C# 的 `DateTime` 秒级比较重复触发。
- Iperf 二进制查找顺序：显式 override → exe 所在目录 `iperf3.exe`/`iperf.exe` → PATH；缺失时写 C# 原文并保持未运行。
- NFS/VNC 启动只写一行日志，行保持未运行；重复点击不产生副作用。
- 不碰 10.0.9.2；不启动/终止 VM 上的 C# 进程。
- 新增代码 `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- 中文注释；提交信息用 `feat(rust):` / `test(rust):` / `fix(rust):` / `docs(rust):`。

## Review Focus

1. **非法 Cron 表达式**：`start()` 返回 `Ok`，但行必须保持停止，日志逐字含 `Cron 表达式无效：{err}`。
2. **同分钟重复执行**：轮询每 250 ms 一次，同一分钟内只能启动一次命令。
3. **停止杀进程树**：Cron/Iperf 停止后子进程（含 shell 派生的子进程）在 5 s 内退出，窗口不再显示运行中。
4. **iperf 缺失**：行保持未运行、日志逐字提示；端口不被占用。
5. **捆绑二进制释放失败**（只读安装目录）：不得 panic，退回 PATH；仍找不到则走缺失提示。
6. **NFS/VNC 占位**：启动后日志各一行、行未运行，`▶` 可再次点击。
7. **VNC 地址**：面板显示本机非环回 IPv4 与 `httpPort`；无法获取时回落 `127.0.0.1` 而不是空串。
8. **未知配置段**：九段显式建模后，`servers.future` 之类键仍能读写往返。

---

### Task 1: `servers` 剩余四段配置显式建模

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`
- Modify: `comtool-rs/crates/comtool-core/tests/server_settings.rs`

**Interfaces:**
- Produces:
  - `NfsServerSettings { port: u16, root_directory: String, enable_runtime_limit: bool, runtime_seconds: u32, extra }`
  - `VncServerSettings { port: u16, password: String, http_port: u16, enable_runtime_limit: bool, runtime_seconds: u32, extra }`
  - `CronServerSettings { cron_expression: String, command: String, start_with_app: bool, enable_runtime_limit: bool, runtime_seconds: u32, extra }`
  - `IperfServerSettings { port: u16, enable_runtime_limit: bool, runtime_seconds: u32, extra }`
  - `ServerSettings { http, tftp, ftp, ssh, telnet, nfs, vnc, cron, iperf, extra }`
- Defaults 对齐 C#：NFS 2049；VNC 5900 / `httpPort` 5800；Cron `*/5 * * * *` / 空命令 / `startWithApp=false`；Iperf 5201；四段运行时限均开、3600 s。

- [ ] **Step 1: 更新失败测试**

在 `defaults_match_csharp` 追加四段断言：

```rust
let n = comtool_core::config::NfsServerSettings::default();
assert_eq!(n.port, 2049);
assert_eq!(n.root_directory, "");
assert!(n.enable_runtime_limit);
assert_eq!(n.runtime_seconds, 3600);

let v = comtool_core::config::VncServerSettings::default();
assert_eq!(v.port, 5900);
assert_eq!(v.password, "");
assert_eq!(v.http_port, 5800);

let c = comtool_core::config::CronServerSettings::default();
assert_eq!(c.cron_expression, "*/5 * * * *");
assert_eq!(c.command, "");
assert!(!c.start_with_app);
assert!(c.enable_runtime_limit);
assert_eq!(c.runtime_seconds, 3600);

let i = comtool_core::config::IperfServerSettings::default();
assert_eq!(i.port, 5201);
assert!(i.enable_runtime_limit);
assert_eq!(i.runtime_seconds, 3600);
```

把 `fixture_servers_are_typed` 中 `for key in ["nfs", "vnc", "cron", "iperf"]` 改为：

```rust
assert_eq!(cfg.servers.nfs.port, 2049);
assert_eq!(cfg.servers.vnc.http_port, 5800);
assert_eq!(cfg.servers.cron.cron_expression, "*/5 * * * *");
assert_eq!(cfg.servers.iperf.port, 5201);
assert!(cfg.servers.extra.is_empty(), "fixture 不应残留未知段");
```

新增未知段往返测试：

```rust
#[test]
fn nfs_vnc_cron_iperf_typed_and_unknown_section_kept() {
    let raw = r#"{
      "servers": {
        "nfs": {"port": 2049, "rootDirectory": "D:/nfs"},
        "vnc": {"port": 5901, "httpPort": 5801, "password": "p"},
        "cron": {"cronExpression": "0 3 * * *", "command": "echo hi", "startWithApp": true},
        "iperf": {"port": 5202},
        "future": {"port": 9999}
      }
    }"#;
    let cfg: AppConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.servers.nfs.root_directory, "D:/nfs");
    assert_eq!(cfg.servers.vnc.http_port, 5801);
    assert_eq!(cfg.servers.cron.cron_expression, "0 3 * * *");
    assert!(cfg.servers.cron.start_with_app);
    assert_eq!(cfg.servers.iperf.port, 5202);
    assert!(cfg.servers.extra.contains_key("future"));

    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains("\"cronExpression\":\"0 3 * * *\""));
    assert!(text.contains("future"));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
}
```

- [ ] **Step 2: 运行确认失败**

Run: `export PATH="$HOME/.cargo/bin:$PATH"; cargo test -p comtool-core --test server_settings`
Expected: 编译失败（新类型不存在）。

- [ ] **Step 3: 实现**

仿照 `SshServerSettings` 写四个结构体与 `Default`；`ServerSettings` 增加 `#[serde(default)] pub nfs/vnc/cron/iperf`。字段顺序照 C#（VNC 为 port、password、http_port）。新增 `def_nfs_port`、`def_vnc_port`、`def_vnc_http_port`、`def_iperf_port`、`def_cron_expression`。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-core`
Expected: 全部通过。

```bash
git add comtool-rs/crates/comtool-core
git commit -m "feat(rust): 显式建模 NFS/VNC/Cron/Iperf 服务器配置（M3-WP8 T1）"
```

---

### Task 2: Cron 表达式解析与匹配

**Files:**
- Create: `comtool-rs/crates/comtool-servers/src/cron.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`

**Interfaces:**
- Produces:
  - `CronPattern::parse(expression: &str) -> Result<CronPattern, String>`
  - `CronPattern::matches(&self, now: &CronNow) -> bool`
  - `CronNow { year: i32, month: u8, day: u8, weekday: u8, hour: u8, minute: u8, second: u8 }`
  - `CronNow::local() -> CronNow`（Windows `GetLocalTime`；其他平台 UTC，与 `servers_ui::format_log_line` 口径一致）

- [ ] **Step 1: 写失败测试**

`cron.rs` 尾部测试：

```rust
#[cfg(test)]
mod tests {
    use super::{CronNow, CronPattern};

    fn now(minute: u8, hour: u8, day: u8, month: u8, weekday: u8) -> CronNow {
        CronNow { year: 2026, month, day, weekday, hour, minute, second: 0 }
    }

    #[test]
    fn wildcard_and_step() {
        let p = CronPattern::parse("*/5 * * * *").unwrap();
        assert!(p.matches(&now(0, 0, 1, 1, 4)));
        assert!(p.matches(&now(55, 23, 31, 12, 0)));
        assert!(!p.matches(&now(3, 0, 1, 1, 4)));
    }

    #[test]
    fn ranges_lists_and_n_over_step() {
        let p = CronPattern::parse("1-10/2,20 9-17 * * 1-5").unwrap();
        assert!(p.matches(&now(1, 9, 1, 1, 1)));
        assert!(p.matches(&now(20, 17, 1, 1, 5)));
        assert!(!p.matches(&now(2, 9, 1, 1, 1)));
        assert!(!p.matches(&now(1, 9, 1, 1, 0)));
        // N/N = N..max
        let p = CronPattern::parse("58/1 * * * *").unwrap();
        assert!(p.matches(&now(59, 0, 1, 1, 4)));
    }

    #[test]
    fn day_and_weekday_are_and_not_or() {
        let p = CronPattern::parse("0 0 1 * 0").unwrap();
        assert!(p.matches(&now(0, 0, 1, 1, 0)));
        assert!(!p.matches(&now(0, 0, 2, 1, 0)));
        assert!(!p.matches(&now(0, 0, 1, 1, 1)));
    }

    #[test]
    fn errors_match_csharp_text() {
        assert_eq!(CronPattern::parse("* * * *").unwrap_err(), "cron 表达式必须是 5 段（分 时 日 月 周）");
        assert_eq!(CronPattern::parse("1,,2 * * * *").unwrap_err(), "cron 字段存在空项");
        assert_eq!(CronPattern::parse("*/0 * * * *").unwrap_err(), "cron 步长非法: */0");
        assert_eq!(CronPattern::parse("1-2-3 * * * *").unwrap_err(), "cron 范围非法: 1-2-3");
        assert_eq!(CronPattern::parse("abc * * * *").unwrap_err(), "cron 项非法: abc");
        assert_eq!(CronPattern::parse("60 * * * *").unwrap_err(), "cron 值超出 0-59: 60");
        // 制表符不作分隔符：4 段
        assert!(CronPattern::parse("0\t* * * *").is_err());
    }
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-servers cron`
Expected: 编译失败（模块不存在）。

- [ ] **Step 3: 实现**

`lib.rs` 增加 `pub mod cron;`。实现要点：

- `parse` 用 `expression.trim().split(' ')` 后过滤空串；段数不等于 5 返回第一段错误文案。
- 每段先按 `,` 拆分，空项报 `cron 字段存在空项`；`/` 拆分步长（`parse::<usize>()`，`<1` 报 `cron 步长非法: {part}`）。
- body 为 `*` → 全范围；含 `-` → 必须恰两段数字，否则 `cron 范围非法: {part}`；纯数字 → 单值，有步长时 hi=max；其他 → `cron 项非法: {part}`。
- 值域检查失败文案 `cron 值超出 {min}-{max}: {part}`；范围倒置同此文案。
- 五段范围：分 0–59、时 0–23、日 1–31、月 1–12、周 0–6；掩码下标减最小值。
- `matches`：minute/hour 直接用；day 用 `day-1`、month 用 `month-1`、weekday 直接。
- `CronNow::local()`：Windows 用 `GetLocalTime`（结构同 `servers_ui` 的 `SYSTEMTIME`，字段 `wYear/wMonth/wDayOfWeek/wDay/wHour/wMinute/wSecond`）；其他平台用 `SystemTime::duration_since(UNIX_EPOCH)` 换算 UTC 年月日：`days = secs / 86400`，`weekday = (days + 4) % 7`（1970-01-01 为周四），再用 Howard Hinnant `civil_from_days` 算法得 year/month/day。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-servers cron`
Expected: 4 个测试通过。

```bash
git add comtool-rs/crates/comtool-servers
git commit -m "feat(rust): Cron 表达式解析与匹配（M3-WP8 T2）"
```

---

### Task 3: Cron 调度与命令执行

**Files:**
- Modify: `comtool-rs/crates/comtool-servers/src/cron.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`

**Interfaces:**
- Produces: `CronConfig { expression: String, command: String }`；`CronServer::new(cfg, logs) -> Self`；`CronServer` 实现 `ServerHost`（`port()` 恒 0）。

- [ ] **Step 1: 写失败测试**

在同文件测试模块追加：

```rust
use crate::{LogQueue, ServerHost};
use super::{CronConfig, CronServer};
use std::time::{Duration, Instant};

fn wait_log(logs: &LogQueue, needle: &str) -> Vec<String> {
    let started = Instant::now();
    let mut lines = Vec::new();
    while started.elapsed() < Duration::from_secs(5) {
        lines.extend(logs.drain());
        if lines.iter().any(|l| l.contains(needle)) {
            return lines;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("日志未出现 {needle:?}: {lines:?}");
}

#[test]
fn invalid_expression_leaves_server_stopped() {
    let logs = LogQueue::new();
    let mut server = CronServer::new(
        CronConfig { expression: "* * * *".into(), command: "echo x".into() },
        logs.clone(),
    );
    server.start().unwrap();
    assert!(!server.is_running());
    let lines = logs.drain();
    assert!(lines.iter().any(|l| l.starts_with("Cron 表达式无效：cron 表达式必须是 5 段")), "{lines:?}");
}

#[test]
fn empty_command_starts_and_stops() {
    let logs = LogQueue::new();
    let mut server = CronServer::new(
        CronConfig { expression: "* * * * *".into(), command: "  ".into() },
        logs.clone(),
    );
    server.start().unwrap();
    assert!(server.is_running());
    let lines = logs.drain();
    assert!(lines.iter().any(|l| l.contains("执行命令为空，Cron 服务器已就绪但不会执行任务")), "{lines:?}");
    server.stop();
    assert!(!server.is_running());
    assert!(logs.drain().iter().any(|l| l == "Cron server stopped"));
}

#[test]
fn runs_at_most_once_per_minute() {
    let logs = LogQueue::new();
    let mut ticker = super::CronTicker::new(
        CronPattern::parse("* * * * *").unwrap(),
        "echo wp8-cron-test".into(),
        logs.clone(),
    );
    let t = now(30, 12, 2, 12, 3);
    ticker.tick(&t);
    ticker.tick(&t);
    let lines = wait_log(&logs, "[cron] 结束 (exit 0)");
    let runs = lines.iter().filter(|l| l.starts_with("[cron] 执行:")).count();
    assert_eq!(runs, 1, "{lines:?}");
    assert!(lines.iter().any(|l| l == "[cron] wp8-cron-test"), "{lines:?}");
}

#[test]
fn stop_kills_running_command() {
    let logs = LogQueue::new();
    let command = if cfg!(windows) { "ping -n 30 127.0.0.1 >nul" } else { "sleep 30" };
    let mut ticker = super::CronTicker::new(
        CronPattern::parse("* * * * *").unwrap(),
        command.into(),
        logs.clone(),
    );
    ticker.tick(&now(30, 12, 2, 12, 3));
    assert!(wait_log(&logs, "[cron] 执行:").iter().any(|l| l.contains("执行:")));
    let started = Instant::now();
    let mut server = CronServer::from_parts(ticker, logs.clone());
    server.stop();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(logs.drain().iter().any(|l| l == "Cron server stopped"));
}
```

（`from_parts` 仅 `pub(crate)`，供测试把已触发的 ticker 交给停止逻辑。）

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-servers cron`
Expected: 编译失败（`CronTicker`/`CronServer` 未完成）。

- [ ] **Step 3: 实现**

- `CronTicker` 字段：`pattern`、`command`、`logs`、`last_minute: Option<(i32, u8, u8, u8, u8)>`、`busy: Arc<AtomicBool>`、`pid: Arc<Mutex<Option<u32>>>`、`stopping: Arc<AtomicBool>`。
- `tick(&mut self, now: &CronNow)`：`now.second == 0`、键不等于 `last_minute`、`pattern.matches(now)`、`!busy` 四条同时成立时更新键；命令非空则以 `busy.swap(true)` 抢占并 `thread::spawn(run_command)`。
- `run_command`：Windows `cmd.exe /c {command}`，其他平台 `/bin/sh -c {command}`；`Stdio::piped()` 取 stdout/stderr，`spawn` 后把 pid 写入 `pid` 槽；各起一个线程 `read_to_string` 并 join；随后 `wait`，按顺序写 `[cron] {stdout.trim()}`、`[cron][err] {stderr.trim()}`（各自非空时）、`[cron] 结束 (exit {code})`；`finally` 清 pid 与 busy。启动失败写 `[cron] 执行失败: {e}`。
- `kill_current(pid)`：Windows `taskkill /PID {pid} /T /F`，其他平台 `kill -9 {pid}`；文件不存在/已退出忽略。
- `CronServer` 字段：`thread`、`stop: Arc<AtomicBool>`、`running: bool`、`pid`、`stopping`、`logs`、`expression`。
- `start`：先 `CronPattern::parse`；失败写 `Cron 表达式无效：{err}` 并返回 `Ok(())`（`is_running` 为 false）；成功则空命令写就绪提示，起线程每 250 ms 调 `CronNow::local()` + `ticker.tick`，写 `Cron server started ({expression})`，设置 running。
- `stop`：置 stop 与 stopping，kill_current，join 线程，写 `Cron server stopped`。
- `Drop` 调 `stop`。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-servers cron`
Expected: 8 个 cron 测试通过（4 解析 + 4 调度）。

```bash
git add comtool-rs/crates/comtool-servers
git commit -m "feat(rust): Cron 调度与命令执行（M3-WP8 T3）"
```

---

### Task 4: Iperf 二进制与子进程引擎

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/iperf_binary.rs`
- Create: `comtool-rs/crates/comtool-app/assets/iperf3/iperf3.exe`（从 `avalonia/src/COMTool.App/Assets/iperf3/` 复制）
- Create: `comtool-rs/crates/comtool-app/assets/iperf3/cygwin1.dll`（同上）
- Create: `comtool-rs/crates/comtool-app/assets/iperf3/LICENSE`（复制 `avalonia/third_party/iperf3/LICENSE`）
- Create: `comtool-rs/crates/comtool-servers/src/iperf.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`

**Interfaces:**
- Produces:
  - `comtool_app::iperf_binary::locate() -> Option<PathBuf>`（非 Windows 返回 None）
  - `comtool_app::iperf_binary::locate_in(base_dir: &Path) -> Option<PathBuf>`（测试用，提取到 `base_dir/iperf3/`）
  - `IperfConfig { port: u16, binary: Option<PathBuf> }`
  - `IperfServer::new(cfg, logs) -> Self`，实现 `ServerHost`
  - `find_binary(explicit: Option<&Path>) -> Option<PathBuf>`

- [ ] **Step 1: 写失败测试**

`iperf_binary.rs`：

```rust
#[cfg(test)]
mod tests {
    use super::locate_in;

    #[test]
    fn extracts_bundled_binaries() {
        let dir = std::env::temp_dir().join(format!("comtool-iperf-bin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let exe = locate_in(&dir).expect("应释放捆绑的 iperf3.exe");
        assert_eq!(exe.file_name().unwrap(), "iperf3.exe");
        let meta = std::fs::metadata(&exe).unwrap();
        assert!(meta.len() > 100 * 1024, "iperf3.exe 过小: {}", meta.len());
        let dll = dir.join("iperf3").join("cygwin1.dll");
        assert!(dll.is_file(), "缺少 cygwin1.dll");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
```

`iperf.rs`：

```rust
#[cfg(test)]
mod tests {
    use super::{IperfConfig, IperfServer, find_binary};
    use crate::{LogQueue, ServerHost};
    use std::time::{Duration, Instant};

    fn poll_log(logs: &LogQueue, needle: &str) -> Vec<String> {
        let started = Instant::now();
        let mut lines = Vec::new();
        while started.elapsed() < Duration::from_secs(5) {
            lines.extend(logs.drain());
            if lines.iter().any(|l| l.contains(needle)) {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("日志未出现 {needle:?}: {lines:?}");
    }

    #[test]
    fn explicit_binary_must_exist() {
        let dir = std::env::temp_dir().join(format!("comtool-iperf-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join(if cfg!(windows) { "iperf3.exe" } else { "iperf3" });
        std::fs::write(&fake, b"x").unwrap();
        assert_eq!(find_binary(Some(&fake)), Some(fake.clone()));
        assert_eq!(find_binary(Some(&dir.join("missing"))), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_binary_reports_and_stays_stopped() {
        let logs = LogQueue::new();
        let missing = std::env::temp_dir().join("comtool-iperf-definitely-missing");
        let mut server = IperfServer::new(
            IperfConfig { port: 5201, binary: Some(missing) },
            logs.clone(),
        );
        server.start().unwrap();
        assert!(!server.is_running());
        assert!(logs.drain().iter().any(|l| l.starts_with("未找到 iperf3 / iperf：")), "{:?}", logs.drain());
    }

    #[cfg(unix)]
    #[test]
    fn streams_output_and_reports_exit() {
        let logs = LogQueue::new();
        let mut server = IperfServer::new(
            IperfConfig { port: 5201, binary: Some("/bin/echo".into()) },
            logs.clone(),
        );
        server.start().unwrap();
        assert!(server.is_running());
        assert_eq!(server.port(), 5201);
        let lines = poll_log(&logs, "-s -p 5201");
        assert!(lines.iter().any(|l| l == "-s -p 5201"), "{lines:?}");
        let lines = poll_log(&logs, "iperf 意外退出 (exit 0)");
        assert!(lines.iter().any(|l| l.contains("iperf 已启动:")), "{lines:?}");
        assert!(!server.is_running());
    }
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-app iperf_binary; cargo test -p comtool-servers iperf`
Expected: 编译失败。

- [ ] **Step 3: 复制资产并实现**

```bash
mkdir -p comtool-rs/crates/comtool-app/assets/iperf3
cp avalonia/src/COMTool.App/Assets/iperf3/iperf3.exe comtool-rs/crates/comtool-app/assets/iperf3/
cp avalonia/src/COMTool.App/Assets/iperf3/cygwin1.dll comtool-rs/crates/comtool-app/assets/iperf3/
cp avalonia/third_party/iperf3/LICENSE comtool-rs/crates/comtool-app/assets/iperf3/LICENSE
```

实现要点：

- `iperf_binary.rs`：`const IPERF3_EXE: &[u8] = include_bytes!("../assets/iperf3/iperf3.exe");` 与 `CYGWIN1_DLL`；`locate()` 在 `!cfg!(windows)` 时返回 None，否则 `current_exe().parent()` 作为 base 调 `locate_in`；`locate_in` 创建 `base/iperf3`，两个文件缺失时写入（`std::fs::write` 失败返回 None），返回 `base/iperf3/iperf3.exe`。所有错误静默返回 None（C# 同）。
- `lib.rs` 增加 `pub mod iperf_binary;`。
- `iperf.rs`：
  - `find_binary`：显式路径 `is_file()` 才返回（不存在不回落）；否则依次查 `current_exe().parent()`、`PATH` 各目录下的 `iperf3.exe`/`iperf.exe`（Unix 无 `.exe`）。
  - `IperfServer` 字段：`cfg`、`logs`、`port`、`running: Arc<AtomicBool>`、`stopping: Arc<AtomicBool>`、`pid: Arc<Mutex<Option<u32>>>`。
  - `start`：已在运行直接返回；找不到写 C# 原文并返回 Ok；`Command` 参数 `-s -p {port}`、`Stdio::piped()`；spawn 失败写 `iperf 启动失败: {e}`；成功写 `iperf 已启动: {file_name} -s -p {port}`，置 port/running/pid，起输出线程（逐行 `BufRead::lines()` 写日志）与退出监视线程（`wait` 后若 `!stopping` 写 `iperf 意外退出 (exit {code})`，清 running/pid）。
  - `stop`：置 stopping，kill pid（Windows `taskkill /PID {pid} /T /F`，Unix `kill -9`），running=false，写 `iperf 已停止`；未启动时直接返回。
  - `Drop` 调 `stop`。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-app iperf_binary && cargo test -p comtool-servers iperf`
Expected: 4 个测试通过。

```bash
git add comtool-rs/crates/comtool-app comtool-rs/crates/comtool-servers
git commit -m "feat(rust): 捆绑 iperf3 与子进程服务器引擎（M3-WP8 T4）"
```

---

### Task 5: 接入管理窗口、Cron 自启与四个面板

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/servers_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/servers_view.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`

**Interfaces:**
- Consumes: `CronConfig`、`CronServer`、`IperfConfig`、`IperfServer`、`iperf_binary::locate`、四个新设置结构。
- Produces: `local_ip() -> String`；`ServerKind::is_implemented` 覆盖除 NFS/VNC 外的 7 行；九个面板。

- [ ] **Step 1: 写失败测试**

`servers_ui.rs` 测试模块：

```rust
#[test]
fn cron_placeholder_and_start_behaviour() {
    let mut cfg = AppConfig::default();
    cfg.servers.cron.cron_expression = "* * * * *".into();
    cfg.servers.cron.command = "echo wp8-ui".into();
    let mut manager = ServerManager::new();
    assert!(manager.start(ServerKind::Cron, &cfg), "{:?}", manager.row(ServerKind::Cron).lines);
    assert!(manager.row(ServerKind::Cron).running);
    manager.stop(ServerKind::Cron);
    assert!(!manager.row(ServerKind::Cron).running);

    cfg.servers.cron.cron_expression = "* * * *".into();
    assert!(!manager.start(ServerKind::Cron, &cfg));
    assert!(!manager.row(ServerKind::Cron).running);
    manager.pump_logs();
    assert!(manager.row(ServerKind::Cron).lines.iter().any(|l| l.contains("Cron 表达式无效")));
}

#[test]
fn nfs_and_vnc_log_placeholder_and_stay_stopped() {
    let cfg = AppConfig::default();
    let mut manager = ServerManager::new();
    for kind in [ServerKind::Nfs, ServerKind::Vnc] {
        assert!(!manager.start(kind, &cfg));
        assert!(!manager.row(kind).running);
        manager.pump_logs();
        assert!(manager.row(kind).lines.iter().any(|l| l.contains("暂未实现")));
    }
}

#[test]
fn local_ip_is_non_empty() {
    assert!(!local_ip().is_empty());
}
```

把 `unimplemented_kinds_log_placeholder` 删除或改为只测 NFS（与上条重复则删除）。

`app.rs` 测试模块新增：

```rust
#[test]
fn cron_autostart_with_app() {
    let dir = std::env::temp_dir().join(format!("comtool-app-cron-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        r#"{"servers":{"cron":{"cronExpression":"* * * * *","startWithApp":true}}}"#,
    )
    .unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().expect("字体加载失败");
    let mut app = ComtoolApp::new(cfg, fonts, path);
    assert!(app.servers.row(ServerKind::Cron).running);
    app.servers.stop(ServerKind::Cron);
    assert!(!app.servers.row(ServerKind::Cron).running);
    let _ = std::fs::remove_dir_all(&dir);
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-app cron_placeholder_and_start_behaviour`
Expected: 失败（Cron 仍写「暂未实现（M3）」）。

- [ ] **Step 3: 实现**

`servers_ui.rs`：

- `is_implemented` 增加 `Cron | Iperf`；`placeholder_message` 仅 NFS/VNC 返回文案，其余（含 Cron/Iperf）返回 None。
- `start()`：根目录元组增加 `Cron | Iperf => ("", runtime, seconds)`；`needs_root` 不含它们；host 分支：
  ```rust
  ServerKind::Cron => Box::new(CronServer::new(
      CronConfig { expression: cfg.servers.cron.cron_expression.clone(), command: cfg.servers.cron.command.clone() },
      logs,
  )),
  ServerKind::Iperf => Box::new(IperfServer::new(
      IperfConfig { port: cfg.servers.iperf.port, binary: crate::iperf_binary::locate() },
      logs,
  )),
  ```
- 启动后改为按 `host.is_running()` 决定行状态：运行则设 deadline 并存 host；未运行则丢弃 host、deadline 置 None、返回 false（日志已由引擎写入）。
- 新增 `pub fn local_ip() -> String`：`UdpSocket::bind("0.0.0.0:0")` + `connect("8.8.8.8:80")` + `local_addr()` 取 IPv4，失败回落 `"127.0.0.1"`。

`app.rs`：

- `new()` 构造后若 `cfg.servers.cron.start_with_app` 为真，克隆 `AppConfig` 并 `servers.start(ServerKind::Cron, &cfg)`；失败/非法表达式由引擎写行日志，不 panic。

`servers_view.rs`：

- `draw_panel` 改为九分支穷尽匹配，不再看 `is_implemented`。
- 启动按钮与 demo 钩子：无论 `started` 真假都调用 `save_servers_config()`（C# 在 `StartAsync` 末尾保存）。
- 新面板：
  - `draw_nfs_settings`：五行说明（照 C#，含 `- 整个 " 目录将被共享和导出`）+ 运行时限。
  - `draw_vnc_settings`：两行说明（第二行含端口）+ `ui.hyperlink_to(url, url)`（`url = format!("http://{}:{}", local_ip(), settings.http_port)`）+ 「密码 / 端口 / HTTP 端口」一行 + 运行时限。
  - `draw_cron_settings`：三行说明 + `COMTool 启动时启动 Cron 服务器` 勾选 + 「定时表达式」「执行命令」两行文本 + 运行时限。
  - `draw_iperf_settings`：三行说明 + 运行时限。
- 文案照 C#：Cron 说明 `这是一个用于 COMTool 的简单 Cron 服务器。` / `- COMTool 停止时，该服务器无法运行` / `- 定时表达式与执行命令在下方编辑`；Iperf 说明 `这是一个用于 COMTool 的简单 Iperf 服务器。` / `您可通过运行以下命令来测试另一台电脑和此电脑之间的带宽:` / `iperf -c <MyComputerIpAddress>`。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-app && cargo clippy -p comtool-app --all-targets -- -D warnings`
Expected: 全部通过，无告警。

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): Cron/Iperf 接入管理窗口与四个面板（M3-WP8 T5）"
```

---

### Task 6: VM 截图与 Iperf 实测脚本

**Files:**
- Create: `comtool-rs/deploy/capture-wp8.ps1`
- Modify: `tools/vm-rust-deploy.py`

**步骤：**

1. 以 `capture-wp7.ps1` 为骨架（`WinCap`/`CompositeShot`/`StartApp`/`StopApp`/`ViewportCount`/`TestPort`），日志文件名 `vm-wp8-log`，标记 `WP8-*`。纯 ASCII + CRLF。
2. 配置目录 `wp8cfg`，写：
   ```json
   {"version":3,"servers":{
     "cron":{"cronExpression":"* * * * *","command":"echo wp8-cron-ok> D:\\Users\\zhangrui\\wp8-cron-ok.txt","startWithApp":true},
     "iperf":{"port":5201}}}
   ```
3. Cron 阶段：`COMTOOL_RS_DEMO_SERVERS=cron`，不带 `START`；等待服务器窗口；轮询 `wp8-cron-ok.txt` 最多 120 s；出现后等 2 s 截 `wp8-cron.png`；停止应用。
4. NFS 阶段：`SERVERS=nfs`、`START=nfs`；等窗口；等 1 s；截 `wp8-nfs.png`。
5. VNC 阶段：`SERVERS=vnc`、`START=vnc`；同上，截 `wp8-vnc.png`。
6. Iperf 阶段：`SERVERS=iperf`、`START=iperf`；等窗口与 5201 端口；写日志标记 `WP8-IPERF-READY`；轮询 `wp8-hold-done` 最多 180 s；等 2 s 截 `wp8-iperf.png`；停止。
7. 失败路径写 `WP8-FAIL ...`，收尾写 `WP8-DONE`。
8. `tools/vm-rust-deploy.py`：`PS1S` 增加 `capture-wp8.ps1`；新增 `step_wp8()`：
   - 先执行 `netsh advfirewall firewall add rule name=COMToolWp8Iperf dir=in action=allow protocol=TCP localport=5201`（已存在则忽略），结束后删除规则。
   - `schtasks /create ... /ru zhangrui /it /f` + `/run`，轮询 `vm-wp8-log` 到 `WP8-IPERF-READY`。
   - 本机运行 `iperf3 -c 172.16.66.163 -p 5201 -t 5`，捕获输出；要求出现 `receiver` 行，记录 sender/receiver 速率。
   - 写 `D:\Users\zhangrui\wp8-hold-done`；继续轮询到 `WP8-DONE`；删除任务。
   - 校验远端 `wp8-cron-ok.txt` 内容为 `wp8-cron-ok`。
   - 拉取四张 PNG 到 `/tmp/opencode/vm-rust-artifacts/`。
   - 任一 `WP8-FAIL`/`WP8-ERROR`、缺 receiver 行、缺 cron 文件均失败退出。

**验收判据：**
- `wp8-cron.png`：Cron 面板可见表达式 `* * * * *`、命令、自启勾选与 3600 秒；日志含 `Cron server started`、`[cron] 执行:`、`[cron] wp8-cron-ok`、`[cron] 结束 (exit 0)`。
- `wp8-nfs.png` / `wp8-vnc.png`：面板文案齐全，日志含对应「暂未实现」行，左侧行仍为未运行。
- `wp8-iperf.png`：面板说明与运行时限；日志含 `iperf 已启动: iperf3.exe -s -p 5201` 与本机客户端的连接/吞吐行。
- Linux `iperf3` 输出含 `sender` 与 `receiver` 汇总。

- [ ] **Step 1: 实现脚本与步骤，提交**

```bash
git add comtool-rs/deploy/capture-wp8.ps1 tools/vm-rust-deploy.py
git commit -m "test(rust): WP8 四面板截图与 Iperf 实测脚本（M3-WP8 T6）"
```

---

### Task 7: 本机/VM 执行、文档回填与推送

**Files:**
- Modify: `docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp8.md`（本文件）
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`

- [ ] **Step 1: 本机验证**

Run: `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`
Expected: 全部通过；记录测试目标数与通过数。

本机 Cron 冒烟：配置 `cronExpression="* * * * *"`、`command="echo local-cron-ok"`，启动 `target/debug/comtool-app`（Xvfb `:99`），等待日志出现 `[cron] local-cron-ok` 后停止。

- [ ] **Step 2: VM 验证**

Run: `python3 tools/vm-rust-deploy.py source`、`build`、`selftest`、`wp8`
Expected: release 构建成功、自检通过、四张截图与 iperf `receiver` 行齐全。

- [ ] **Step 3: 回填**

记录：提交表、本机/VM 测试数、exe 字节数、四张截图大小与 SHA-256、`iperf3` 输出摘要、Cron 文件内容、与 C# 的差异（分钟键去重、iperf3 分发）。

- [ ] **Step 4: 更新路线图**

M3 验收线的 Iperf、Cron、NFS/VNC 三条加完成备注（日期、命令、截图）。

- [ ] **Step 5: 提交并推送**

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp8.md docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md
git commit -m "docs(rust): M3-WP8 实施回填"
git push origin feature/rust-port
```

---

## 实施回填（待完成）

（执行完毕后填写提交表、测试数、截图、iperf 实测与偏差。）
