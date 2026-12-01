# M2-WP3 Telnet / TCP / Local 会话实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rust 版补齐 C# v0.01 的三种会话（Telnet 客户端、TCP 客户端/服务端、Local 终端），新建对话框与侧栏按 C# 分组展示，config.json 中的 `tcpSessions` / `telnetSessions` 与 C# 双向兼容。

**Architecture:** 会话模型与显示规则沉到 `comtool-core`（纯函数 + 现有 `session.rs` 风格）；连接层在 `comtool-conn` 新增 `tcp.rs` / `telnet_codec.rs` / `telnet_auto_login.rs` / `telnet.rs` / `local.rs`，统一走现有 `Conn` trait（读线程 → `mpsc` → UI）；Telnet 协议、自动登录、TCP 服务器客户端选择全部做成可 headless 测试的纯逻辑；UI 只做表单与分组渲染。

**Tech Stack:** Rust 2024 / egui 0.37 / `std::net::TcpStream`/`TcpListener`（阻塞读 + 写句柄克隆）/ `regex 1`（自动登录，MIT OR Apache-2.0）/ `portable-pty 0.9`（Local 终端，MIT，Windows ConPTY）。

**Spec:** `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（M2 范围第 6–9 条）。C# 语义源：`avalonia/src/COMTool.Connections/{TcpSession,TcpClientSession,TcpServerSession,TelnetConnection,TelnetStream,TelnetAutoLogin}.cs`、`COMTool.Core/Config/{TcpSessionStore,TelnetSessionStore,TcpTarget}.cs`、`COMTool.App/Views/{ConnectionSettingsWindow,MainWindow}.axaml(.cs)`。

## Global Constraints

- 依赖仅限 MIT/Apache/BSD：本 WP 新增 `regex 1`（MIT OR Apache-2.0）与 `portable-pty 0.9`（MIT）。二者及直接传递依赖记入 `LICENSES.md`。不引入异步运行时做 TCP（`tokio` 已在树中但仅 SSH 使用）。
- config.json 与 C# 双向兼容：新增 `tcpSessions` / `telnetSessions` 两个顶层数组，逐字段用 C# 的 JSON 键名（`auto_reconnect`、`auto_reconnect_interval`、`passwd_enc`）；每个会话结构体带 `#[serde(flatten)] extra`，未知键读写不丢；UDP 会话即使本轮不实现也必须原样保留。
- 端口字段用 `i32`（C# 为 `int`）：Telnet 在配置层把 `<=0`/`>65535` 归一为 23；TCP 配置端口非法则该会话在装载/新增时丢弃；客户端/服务端连接层再校验（服务端允许 `0` 表示临时端口，与 C# 一致）；不得用 `u16` 让负数在反序列化时报错。
- 用户可见文案：新建对话框类型名、字段标签、校验错误、移除确认问句一律用 C# 原文（英文）；侧栏分组标题用 C# 原文 `串口` / `SSH` / `Telnet` / `TCP`；状态栏沿用 Rust 现有中文风格（`已连接 …`、`连接中…`、`断开/失败: …`）。
- Telnet 状态机、自动登录正则、TCP 服务器选择语义必须与 C# 逐字节/逐分支一致，已知偏离只在文末登记（不静默简化）。
- Local 终端在 Windows 用 `cmd.exe`，其他平台用 `$SHELL`（缺失回落 `bash`）；`TERM=xterm-256color`、`COLORTERM=truecolor`（与 C# iciclecreek 的注入一致）。
- 启动不再预建「终端 1」tab；无 tab 时显示空状态与 `＋` 入口（WP2 遗留项）。
- VM 操作只动 `comtool-app.exe`，绝不终止 `COMTool.App.exe`；deploy `.ps1` 纯 ASCII + CRLF；VM 构建命令前设 `$env:AWS_LC_SYS_PREBUILT_NASM = '1'`。
- 中文文档措辞：严谨、去 AI 腔、数字有出处。

## Review Focus

1. **Telnet IAC 字节透明性**：协商序列被拆到两次读（如 `FF` 与 `FB 18` 分属两个 chunk）时不得把 `FF` 漏进终端；`IAC IAC` 必须还原成一个 `0xFF`；未知 `IAC <cmd>` 两字节整体丢弃。→ T6 分块测试。
2. **自动登录误触发/漏触发**：提示符必须位于已收文本末尾；ANSI 转义不得阻止匹配；用户提示前不得发密码；同一凭据只发一次；多字节字符跨 chunk 不得 panic。→ T7 单元测试。
3. **TCP 服务器选择语义**：选中某客户端后其他客户端的数据必须丢弃而非排队；向已断开的选中客户端发送不得静默改发全体；`SelectClient` 未知端点必须报错。→ T5 集成测试。
4. **Local 终端生命周期**：关闭 tab 必须结束子进程（不留孤儿 cmd.exe）；子进程退出后读线程要变 `Closed` 而不是永久阻塞；resize 要在 shell 起来前后都不 panic。→ T8 测试 + T11 实机。
5. **C# 读回 Rust 写过的 config.json**：`tcpSessions`/`telnetSessions` 内未知键、UDP 会话、其他顶层字段全部原样保留；C# 版启动后侧栏端口/目标不丢。→ T1/T3 圆转测试 + T11 用真实配置比对 SHA。

---

### Task 1: comtool-core 会话配置模型（TDD）

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`
- Modify: `comtool-rs/crates/comtool-core/src/lib.rs`（导出 `TcpSession` / `TelnetSession`）
- Modify: `comtool-rs/crates/comtool-core/src/session.rs`（仅测试：圆转用例不再借用 `telnetSessions` 顶层键）
- Modify: `comtool-rs/crates/comtool-core/tests/config_roundtrip.rs`（`unknown_top_level_fields_preserved` 移除这两个键）
- Create: `comtool-rs/crates/comtool-core/tests/network_sessions.rs`

**Interfaces:**
- Consumes: `serde`、`serde_json::Value`、`HashMap`（与本文件现有 `SshSession` 同写法）。
- Produces（`comtool_core::config`，`comtool_core::TcpSession`，`comtool_core::TelnetSession`）：

```rust
fn def_telnet_transport() -> String { "telnet".into() }
fn def_telnet_port() -> i32 { 23 }
fn def_tcp_port() -> i32 { 2345 }
fn def_tcp_protocol() -> String { "tcp".into() }
fn def_tcp_mode() -> String { "client".into() }
fn def_reconnect_interval() -> f64 { 1.0 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelnetSession {
    #[serde(default = "def_telnet_transport")] pub transport: String, // "telnet"
    #[serde(default)] pub key: String,
    #[serde(default)] pub host: String,
    #[serde(default = "def_telnet_port")] pub port: i32,
    #[serde(default)] pub user: String,
    #[serde(default)] pub alias: String,
    #[serde(rename = "passwd_enc", default)] pub passwd_enc: String,
    #[serde(default)] pub updated: i64,
    #[serde(flatten)] pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TcpSession {
    #[serde(default = "def_tcp_protocol")] pub protocol: String, // "tcp" | "udp"
    #[serde(default)] pub key: String,
    #[serde(default = "def_tcp_mode")] pub mode: String,         // "client" | "server"
    #[serde(default)] pub target: String,
    #[serde(default = "def_tcp_port")] pub port: i32,
    #[serde(default)] pub auto_reconnect: bool,
    #[serde(default = "def_reconnect_interval")] pub auto_reconnect_interval: f64,
    #[serde(default)] pub updated: i64,
    #[serde(flatten)] pub extra: HashMap<String, Value>,
}
```

- `Default` 手写 `impl`（不能 `derive`，否则 `port` 得 0、`reconnect_interval` 得 0.0、`protocol`/`mode`/`transport` 得空串）：

```rust
impl Default for TelnetSession {
    fn default() -> Self {
        Self { transport: def_telnet_transport(), key: String::new(), host: String::new(),
               port: def_telnet_port(), user: String::new(), alias: String::new(),
               passwd_enc: String::new(), updated: 0, extra: HashMap::new() }
    }
}
impl Default for TcpSession {
    fn default() -> Self {
        Self { protocol: def_tcp_protocol(), key: String::new(), mode: def_tcp_mode(),
               target: String::new(), port: def_tcp_port(), auto_reconnect: false,
               auto_reconnect_interval: def_reconnect_interval(), updated: 0, extra: HashMap::new() }
    }
}
```
- `AppConfig` 在 `ssh_sessions` 之后、`servers` 之前增加：
  `#[serde(rename = "telnetSessions", default)] pub telnet_sessions: Vec<TelnetSession>`、
  `#[serde(rename = "tcpSessions", default)] pub tcp_sessions: Vec<TcpSession>`；`Default` 同步补空 `Vec`。
- `telnetSessions` 此前作为未知顶层字段保存在 `AppConfig::extra` 里，T1 之后必须从 `extra` 中消失（`config_roundtrip.rs` 里若有断言需相应调整）。

**语义细则：**
- T1 只做「原样建模 + 默认值 + 未知字段保留」，不归一、不去重（T2/T3 负责）。
- 序列化输出键名与 C# 声明顺序无关，键名必须逐字：`protocol`、`key`、`mode`、`target`、`port`、`auto_reconnect`、`auto_reconnect_interval`、`updated`；`transport`、`key`、`host`、`port`、`user`、`alias`、`passwd_enc`、`updated`。

- [ ] **Step 1: 写失败测试** `crates/comtool-core/tests/network_sessions.rs`

```rust
use comtool_core::config::{AppConfig, TcpSession, TelnetSession};

#[test]
fn defaults_match_csharp() {
    let t = TcpSession::default();
    assert_eq!((t.protocol.as_str(), t.mode.as_str(), t.port), ("tcp", "client", 2345));
    assert!(!t.auto_reconnect);
    assert_eq!(t.auto_reconnect_interval, 1.0);
    let n = TelnetSession::default();
    assert_eq!((n.transport.as_str(), n.port), ("telnet", 23));
    assert_eq!((n.host.as_str(), n.user.as_str(), n.alias.as_str()), ("", "", ""));
}

#[test]
fn missing_keys_take_defaults() {
    let c: AppConfig = serde_json::from_str(r#"{"tcpSessions":[{}],"telnetSessions":[{}]}"#).unwrap();
    assert_eq!(c.tcp_sessions[0].port, 2345);
    assert_eq!(c.tcp_sessions[0].protocol, "tcp");
    assert_eq!(c.telnet_sessions[0].port, 23);
    assert_eq!(c.telnet_sessions[0].transport, "telnet");
}

#[test]
fn unknown_keys_survive_save() {
    let dir = std::env::temp_dir().join(format!("comtool-wp3-netcfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, r#"{
      "version": 3, "customTop": 7,
      "tcpSessions": [{ "protocol": "udp", "key": "udp:client:2345:a:53",
                        "mode": "client", "target": "a:53", "port": 2345,
                        "futureField": {"x": 1} }],
      "telnetSessions": [{ "transport": "telnet", "key": "telnet:@h:2323",
                           "host": "h", "port": 2323, "passwd_enc": "",
                           "extraX": true }]
    }"#).unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    assert_eq!(cfg.tcp_sessions[0].extra["futureField"], serde_json::json!({"x": 1}));
    assert_eq!(cfg.telnet_sessions[0].extra["extraX"], serde_json::json!(true));
    assert_eq!(cfg.telnet_sessions[0].port, 2323);
    assert!(cfg.extra.get("telnetSessions").is_none(), "已显式建模");
    cfg.save(&path).unwrap();
    let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["customTop"], 7);
    assert_eq!(raw["tcpSessions"][0]["futureField"], serde_json::json!({"x": 1}));
    assert_eq!(raw["tcpSessions"][0]["auto_reconnect"], false, "缺省键补默认值");
    assert_eq!(raw["telnetSessions"][0]["extraX"], true);
    let _ = std::fs::remove_dir_all(&dir);
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cd comtool-rs && export PATH="$HOME/.cargo/bin:$PATH" && cargo test -p comtool-core --test network_sessions
```

Expected: 编译失败（`TcpSession` 未定义 / `tcp_sessions` 字段不存在）。

- [ ] **Step 3: 实现模型**

按 Interfaces 增加两个结构体与 `Default`，在 `AppConfig` 增加两个字段并更新 `Default`；`lib.rs` 的 `pub use config::{…}` 补两个类型。

同时改两处既有测试，避免「既显式建模又当未知字段」的重复键：
- `tests/config_roundtrip.rs` 的 `unknown_top_level_fields_preserved`：从列表删除 `"telnetSessions"`、`"tcpSessions"`，并在 `load_fixture_fields` 里断言 `cfg.telnet_sessions.is_empty()`、`cfg.tcp_sessions.is_empty()`。
- `src/session.rs` 的 `remove_and_roundtrip`：把 `cfg.extra.insert("telnetSessions", …)` 换成 `cfg.extra.insert("legacyTelnetSessions", …)`，对应断言同步改名。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-core
```

Expected: 全绿（含既有 `config_roundtrip`、`real_config_roundtrip`）。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core
git commit -m "feat(rust): config 显式建模 tcpSessions / telnetSessions（未知键保留）"
```

---

### Task 2: comtool-core Telnet 会话规则 + 装载归一

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/session.rs`
- Modify: `comtool-rs/crates/comtool-core/src/cred.rs`（抽通用 `resolve_passwd_enc` / `store_passwd_enc`）
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`（`load` 末尾调用归一）
- Modify: `comtool-rs/crates/comtool-core/src/lib.rs`（导出新函数）
- Create: `comtool-rs/crates/comtool-core/tests/telnet_rules.rs`

**Interfaces:**
- Consumes: T1 的 `TelnetSession`；`natural_cmp`；`cred::{encrypt_password,decrypt_password}`。
- Produces（`comtool_core::session`，并 `pub use` 到 crate 根）：

```rust
pub fn normalize_telnet_host(host: &str) -> String;          // trim + to_lowercase
pub fn normalize_telnet_port(port: i32) -> i32;              // 1..=65535 保留，否则 23
pub fn telnet_key(host: &str, port: i32, user: &str) -> String;
    // format!("telnet:{}@{}:{}", user.trim(), normalize_telnet_host(host), normalize_telnet_port(port))
pub fn telnet_display_name(s: &TelnetSession) -> String;     // alias.trim() 非空 → alias，否则 host.trim()
pub fn telnet_detail(s: &TelnetSession) -> String;           // user 空 → "host:port"，否则 "user@host:port"（host 保持原大小写）
pub fn telnet_row_title(s: &TelnetSession) -> String;        // name == detail（忽略大小写）→ name，否则 "name (detail)"
pub fn clean_telnet_session(raw: &TelnetSession) -> Option<TelnetSession>; // host.trim() 空 → None
pub fn normalize_telnet_sessions(cfg: &mut AppConfig);       // 丢弃无效、按 key 去重（保留首次位置、末次值）
pub fn upsert_telnet_session(
    cfg: &mut AppConfig, host: &str, port: i32, user: &str, alias: &str,
    passwd_enc: Option<&str>,                                // None = 保留旧 token
) -> Option<usize>;
pub fn remove_telnet_session(cfg: &mut AppConfig, key: &str) -> bool;

// cred.rs 新增（SshSession 版本改为委托）
pub fn resolve_passwd_enc(enc: &str) -> Result<String, CredError>;
pub fn store_passwd_enc(enc: &mut String, plain: &str) -> Result<(), CredError>;
```

**语义细则（对齐 `TelnetSessionStore`）：**
- `clean`：`transport = "telnet"`；`host` 取 trim 后原大小写；`port` 归一；`user`/`alias`/`passwd_enc` 取 trim；`key` 用归一 host/port 重算；`updated`、`extra` 原样保留。
- 去重：同 key 时**保留首次出现的位置、写入末次出现的值**；无 key/空 host 丢弃。
- `upsert`：`host.trim()` 为空 → `None`；key 由归一值算；命中同 key 原地更新（`alias` 取 trim；`passwd_enc` 为 `None` 时保留旧值，`Some("")` 清空）；未命中 append；`updated = 当前 Unix 毫秒`（与现有 `upsert_ssh_session` 的 `now_ms()` 一致）；`extra` 保留（C# 会丢，这是有意修正，登记偏离）。
- `config.rs::load` 在 `serde_json::from_str` 之后调用 `crate::session::normalize_telnet_sessions(&mut cfg)`（T3 再追加 TCP 调用）。文件不存在返回默认值的路径不调用。

- [ ] **Step 1: 写失败测试** `crates/comtool-core/tests/telnet_rules.rs`

```rust
use comtool_core::config::{AppConfig, TelnetSession};
use comtool_core::session::*;

#[test]
fn key_and_port_normalization() {
    assert_eq!(telnet_key("Example.COM ", 0, " root "), "telnet:root@example.com:23");
    assert_eq!(telnet_key("h", 70000, ""), "telnet:@h:23");
    assert_eq!(telnet_key("h", 65535, "u"), "telnet:u@h:65535");
}

fn sess(host: &str, port: i32, user: &str, alias: &str) -> TelnetSession {
    TelnetSession { host: host.into(), port, user: user.into(), alias: alias.into(), ..Default::default() }
}

#[test]
fn display_detail_title() {
    let s = sess("192.168.1.12", 23, "root", "lab");
    assert_eq!(telnet_display_name(&s), "lab");
    assert_eq!(telnet_detail(&s), "root@192.168.1.12:23");
    assert_eq!(telnet_row_title(&s), "lab (root@192.168.1.12:23)");
    let s2 = sess("192.168.1.12", 23, "", "");
    assert_eq!(telnet_detail(&s2), "192.168.1.12:23");
    let s3 = TelnetSession { alias: "root@h:23".into(), ..sess("h", 23, "root", "") };
    assert_eq!(telnet_row_title(&s3), "root@h:23", "name==detail 时只出 name");
}

#[test]
fn clean_drops_empty_host_and_lowercases_key_only() {
    let raw = TelnetSession { key: String::new(), host: " Example.COM ".into(), port: 0, user: " u ".into(), ..Default::default() };
    let c = clean_telnet_session(&raw).unwrap();
    assert_eq!(c.host, "Example.COM", "显示保留原大小写");
    assert_eq!(c.key, "telnet:u@example.com:23");
    assert!(clean_telnet_session(&sess("  ", 23, "", "")).is_none());
}

#[test]
fn load_dedupes_keeping_first_position() {
    let dir = std::env::temp_dir().join(format!("comtool-wp3-telnet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, r#"{"telnetSessions":[
      {"host":"h","port":23,"user":"u","alias":"first"},
      {"host":"z","port":23,"user":"u","alias":"other"},
      {"host":"H","port":23,"user":"u","alias":"last"}
    ]}"#).unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    assert_eq!(cfg.telnet_sessions.len(), 2);
    assert_eq!(cfg.telnet_sessions[0].alias, "last", "同 key 末次值、首次位置");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn upsert_keeps_password_when_none() {
    let mut cfg = AppConfig::default();
    let i = upsert_telnet_session(&mut cfg, "h", 23, "u", "a", Some("enc1")).unwrap();
    assert_eq!(i, 0);
    assert_eq!(cfg.telnet_sessions[0].key, "telnet:u@h:23");
    upsert_telnet_session(&mut cfg, "h", 23, "u", "b", None).unwrap();
    assert_eq!(cfg.telnet_sessions.len(), 1);
    assert_eq!(cfg.telnet_sessions[0].passwd_enc, "enc1");
    assert_eq!(cfg.telnet_sessions[0].alias, "b");
    upsert_telnet_session(&mut cfg, "h", 23, "u", "b", Some("")).unwrap();
    assert_eq!(cfg.telnet_sessions[0].passwd_enc, "", "Some(\"\") 清空");
    cfg.telnet_sessions[0].extra.insert("k".into(), serde_json::json!(1));
    upsert_telnet_session(&mut cfg, "h", 23, "u", "c", None).unwrap();
    assert_eq!(cfg.telnet_sessions[0].extra["k"], 1, "upsert 保留未知键");
    assert!(upsert_telnet_session(&mut cfg, "  ", 23, "u", "", None).is_none());
    assert!(remove_telnet_session(&mut cfg, "telnet:u@h:23"));
    assert!(!remove_telnet_session(&mut cfg, "telnet:u@h:23"));
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-core --test telnet_rules
```

Expected: 编译失败（函数未定义）。

- [ ] **Step 3: 实现规则、凭据助手与 `load` 钩子**

按 Interfaces 实现。`cred.rs` 中把 `resolve_session_password` / `store_session_password` 改为调用新助手（行为不变，既有测试必须继续通过）。`session.rs` 去重用一个 `HashMap<String, usize>` 记录 key → 首次下标。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-core
```

Expected: 全绿。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core
git commit -m "feat(rust): Telnet 会话 key/显示/归一/去重规则与装载归一"
```

---

### Task 3: comtool-core TCP 规则与 `TcpTarget`

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/session.rs`
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`（`load` 追加 TCP 归一）
- Modify: `comtool-rs/crates/comtool-core/src/lib.rs`
- Create: `comtool-rs/crates/comtool-core/tests/tcp_rules.rs`

**Interfaces:**
- Consumes: T1 `TcpSession`；T2 建立的 `load` 钩子。
- Produces（`comtool_core::session` / 根导出）：

```rust
pub const TCP_DEFAULT_PORT: i32 = 2345;
pub const TCP_TARGET_DEFAULT_PORT: i32 = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcpTarget { pub host: String, pub port: i32 }
impl TcpTarget {
    pub fn parse(raw: &str) -> Option<TcpTarget>;
}
impl std::fmt::Display for TcpTarget; // "{host}:{port}"

pub fn normalize_tcp_protocol(protocol: &str) -> &'static str;  // "udp"（trim/忽略大小写）否则 "tcp"
pub fn normalize_tcp_mode(mode: &str) -> &'static str;          // "server" 否则 "client"
pub fn valid_tcp_port(port: i32) -> bool;                       // 1..=65535
pub fn normalize_reconnect_interval(v: f64) -> f64;             // 有限且 >0 → clamp(0.1,3600)，否则 1.0
pub fn tcp_key(protocol: &str, mode: &str, target: &str, port: i32) -> String;
pub fn tcp_display_name(s: &TcpSession) -> String;
pub fn tcp_detail(s: &TcpSession) -> String;
pub fn tcp_row_title(s: &TcpSession) -> String;
pub fn clean_tcp_session(raw: &TcpSession) -> Option<TcpSession>;
pub fn normalize_tcp_sessions(cfg: &mut AppConfig);
pub fn upsert_tcp_session(
    cfg: &mut AppConfig, protocol: &str, mode: &str, target: &str,
    port: i32, auto_reconnect: bool, reconnect_interval: f64,
) -> Option<usize>;
pub fn remove_tcp_session(cfg: &mut AppConfig, key: &str) -> bool;
pub fn is_udp_session(s: &TcpSession) -> bool;                  // protocol 归一后 == "udp"
```

**语义细则（逐条对齐 `TcpSessionRules` / `TcpTarget`）：**

`TcpTarget::parse`：
1. `trim()`，空 → `None`。
2. 全角 `'：'`（U+FF1A）替换为 `':'`。
3. 含 `"://"`：前缀必须是 `http` / `https`（忽略大小写），否则 `None`；截掉 `://` 及其前。
4. `trim_end_matches('/')`；结果空或含 `'/'` → `None`。
5. 按**最后一个** `':'` 切分；无冒号 → host=整串、port=80；冒号后 trim 后为空 → 80；用十进制解析（拒绝符号、内部空白）。
6. host 空、host 含 `':'`、host 含空白、port 不在 1..=65535 → `None`。

`tcp_key`：
- `port` 非法 → `""`。
- UDP：target 解析失败 → `""`；否则 `udp:{mode}:{port}:{lower(host)}:{target.port}`。
- TCP server：`tcp:server:{port}`（忽略 target）。
- TCP client：target 解析失败 → `""`；否则 `tcp:client:{lower(host)}:{target.port}`。

`clean_tcp_session`：
- 归一 protocol/mode。
- UDP：`valid_tcp_port(port)` 且 target 可解析，否则 `None`；`target = parsed.to_string()`；key 按 UDP 规则。
- TCP server：`valid_tcp_port(port)` 否则 `None`；`target = ""`。
- TCP client：target 可解析否则 `None`；`target = "{parsed.host}:{parsed.port}"`（host 保留大小写、补显式端口）；`port = parsed.port`。
- 所有分支：`auto_reconnect = protocol=="tcp" && mode=="client" && raw.auto_reconnect`；`reconnect_interval` 归一；`updated`/`extra` 原样保留。`port` 取值：UDP/server 用原 `port`，TCP client 用 `parsed.port`。

`display/detail`：UDP server `UDP server :{port}`；UDP client `UDP {target}`；TCP server `TCP server :{port}`；TCP client = `target`。detail：UDP `Local :{port} -> {target}`；TCP server `Listening on 0.0.0.0:{port}`；TCP client `TCP client`。`tcp_row_title` 与 `telnet_row_title` 同一规则。

`upsert`：归一后按分支校验（UDP 需合法本地端口 + 可解析 target；server 需合法端口且 `target=""`；client 需可解析 target 并用其端口覆盖 `port`）；key 空 → `None`；命中原地更新并**保留 `extra`**（C# 会丢，登记偏离）；`updated = now_ms()`；`auto_reconnect` 同 clean 规则压制。

`normalize_tcp_sessions`：与 Telnet 同（丢弃 `clean` 返回 `None`/空 key，按 key 去重保留首位置、末次值），UDP 会话**不得丢弃**。

- [ ] **Step 1: 写失败测试** `crates/comtool-core/tests/tcp_rules.rs`

```rust
use comtool_core::config::{AppConfig, TcpSession};
use comtool_core::session::*;

#[test]
fn target_parse_table() {
    let p = |s: &str| TcpTarget::parse(s).map(|t| (t.host, t.port));
    assert_eq!(p("example.com"), Some(("example.com".into(), 80)));
    assert_eq!(p("example.com:"), Some(("example.com".into(), 80)));
    assert_eq!(p(" host: 80 "), Some(("host".into(), 80)));
    assert_eq!(p("host:0080"), Some(("host".into(), 80)));
    assert_eq!(p("HTTP://Host/"), Some(("Host".into(), 80)));
    assert_eq!(p("h：23"), Some(("h".into(), 23)), "全角冒号");
    assert_eq!(p("h:22:23"), None, "host 含冒号");
    assert_eq!(p(":80"), None);
    assert_eq!(p("h:0"), None);
    assert_eq!(p("h:65536"), None);
    assert_eq!(p("http://h/path"), None, "带路径");
    assert_eq!(p("ftp://h"), None, "非 http(s) 方案");
    assert_eq!(p("h/path"), None);
    assert_eq!(TcpTarget::parse("H:81").unwrap().to_string(), "H:81");
}

fn tcp(protocol: &str, mode: &str, target: &str, port: i32) -> TcpSession {
    TcpSession { protocol: protocol.into(), mode: mode.into(), target: target.into(), port, ..Default::default() }
}

#[test]
fn keys_match_csharp_examples() {
    assert_eq!(tcp_key("tcp", "client", "example.com:2345", 2345), "tcp:client:example.com:2345");
    assert_eq!(tcp_key("tcp", "server", "", 2345), "tcp:server:2345");
    assert_eq!(tcp_key("udp", "client", "example.com:9000", 2345), "udp:client:2345:example.com:9000");
    assert_eq!(tcp_key("tcp", "server", "", 0), "", "端口非法 → 空 key");
    assert_eq!(tcp_key("tcp", "client", "bad host:1", 1), "");
}

#[test]
fn display_detail_rows() {
    let c = tcp("tcp", "client", "127.0.0.1:2345", 2345);
    assert_eq!(tcp_display_name(&c), "127.0.0.1:2345");
    assert_eq!(tcp_detail(&c), "TCP client");
    assert_eq!(tcp_row_title(&c), "127.0.0.1:2345 (TCP client)");
    let s = tcp("tcp", "server", "", 2345);
    assert_eq!(tcp_display_name(&s), "TCP server :2345");
    assert_eq!(tcp_row_title(&s), "TCP server :2345 (Listening on 0.0.0.0:2345)");
    let u = tcp("udp", "client", "a:53", 2345);
    assert_eq!(tcp_detail(&u), "Local :2345 -> a:53");
}

#[test]
fn clean_rules() {
    let c = clean_tcp_session(&tcp("TCP", "CLIENT", "Example.COM", 9)).unwrap();
    assert_eq!(c.mode, "client");
    assert_eq!(c.target, "Example.COM:80");
    assert_eq!(c.port, 80, "客户端端口来自 target");
    assert_eq!(c.key, "tcp:client:example.com:80");
    let s = clean_tcp_session(&tcp("tcp", "server", "ignored:1", 2345)).unwrap();
    assert_eq!(s.target, "");
    assert_eq!(s.key, "tcp:server:2345");
    assert!(clean_tcp_session(&tcp("tcp", "server", "", 0)).is_none(), "服务端端口 0 在配置层无效");
    let mut r = tcp("tcp", "client", "h:1", 1);
    r.auto_reconnect = true;
    assert!(clean_tcp_session(&r).unwrap().auto_reconnect);
    let mut srv = tcp("tcp", "server", "", 2345);
    srv.auto_reconnect = true;
    assert!(!clean_tcp_session(&srv).unwrap().auto_reconnect, "server 强制清标志");
    assert!(!clean_tcp_session(&tcp("udp", "client", "h:53", 2345)).unwrap().auto_reconnect);
    assert!((normalize_reconnect_interval(0.05) - 0.1).abs() < 1e-9);
    assert_eq!(normalize_reconnect_interval(99999.0), 3600.0);
    assert_eq!(normalize_reconnect_interval(f64::NAN), 1.0);
}

#[test]
fn upsert_and_udp_survives_load() {
    let mut cfg = AppConfig::default();
    assert!(upsert_tcp_session(&mut cfg, "tcp", "client", "127.0.0.1:2345", 1, true, 1.0).is_some());
    assert_eq!(cfg.tcp_sessions[0].target, "127.0.0.1:2345");
    assert_eq!(cfg.tcp_sessions[0].port, 2345);
    assert!(cfg.tcp_sessions[0].auto_reconnect);
    upsert_tcp_session(&mut cfg, "tcp", "server", "", 2345, true, 0.05).is_some();
    assert_eq!(cfg.tcp_sessions[1].key, "tcp:server:2345");
    assert!(!cfg.tcp_sessions[1].auto_reconnect);
    assert!((cfg.tcp_sessions[1].auto_reconnect_interval - 0.1).abs() < 1e-9);
    assert!(upsert_tcp_session(&mut cfg, "tcp", "client", "bad host:1", 1, false, 1.0).is_none());
    assert!(upsert_tcp_session(&mut cfg, "udp", "client", "a:53", 0, false, 1.0).is_none());

    let dir = std::env::temp_dir().join(format!("comtool-wp3-tcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, r#"{"tcpSessions":[
      {"protocol":"udp","mode":"client","target":"a:53","port":2345},
      {"protocol":"tcp","mode":"client","target":"h:1","port":1}
    ]}"#).unwrap();
    let loaded = AppConfig::load(&path).unwrap();
    assert_eq!(loaded.tcp_sessions.len(), 2);
    assert_eq!(loaded.tcp_sessions[0].key, "udp:client:2345:a:53");
    assert_eq!(loaded.tcp_sessions[1].key, "tcp:client:h:1");
    assert!(remove_tcp_session(&mut cfg, "tcp:server:2345"));
    let _ = std::fs::remove_dir_all(&dir);
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-core --test tcp_rules
```

Expected: 编译失败（`TcpTarget` 等未定义）。

- [ ] **Step 3: 实现 TCP 规则并在 `load` 追加归一**

`config.rs::load` 在 Telnet 归一之后追加 `crate::session::normalize_tcp_sessions(&mut cfg);`。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-core
```

Expected: 全绿。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core
git commit -m "feat(rust): TCP 会话 key/TcpTarget/归一/去重规则"
```

---

### Task 4: comtool-conn TCP 客户端

**Files:**
- Create: `comtool-rs/crates/comtool-conn/src/tcp.rs`
- Modify: `comtool-rs/crates/comtool-conn/src/lib.rs`（`pub mod tcp; pub use tcp::{open_tcp_client, TcpClientConn, TcpClientOptions};`）
- Create: `comtool-rs/crates/comtool-conn/tests/tcp_client_loopback.rs`

**Interfaces:**
- Consumes: `crate::conn::{Conn, ConnStatus}`、`comtool_core::AppError`。
- Produces：

```rust
// conn.rs：只加状态栏文案钩子，默认 None（Serial/Ssh 不变）
pub trait Conn: Send {
    // …既有方法不变…
    fn status_line(&self) -> Option<String> { None }
}

pub struct TcpClientOptions {
    pub host: String,
    pub port: i32,
    pub auto_reconnect: bool,
    pub reconnect_interval: std::time::Duration, // 默认调用方传 1s；<=0 由调用方处理
    pub timeout: std::time::Duration,            // 默认 10s
}
pub fn open_tcp_client(opts: &TcpClientOptions) -> Result<TcpClientConn, AppError>;
impl TcpClientConn { pub fn is_reconnecting(&self) -> bool; }
// 实现 Conn；status_line():
//   Open          → Some(format!("已连接 {}:{}", host, port))
//   Connecting    → Some("连接断开，重连中…".into())
```

**语义细则：**
- 校验：`host.trim()` 空 → `Err(Other("TCP target host must not be empty."))`；`port` 不在 1..=65535 → `Err(Other("TCP target port must be between 1 and 65535."))`（C# 原文）。
- 连接：`(host, port).to_socket_addrs()` 逐个尝试 `TcpStream::connect_timeout(addr, timeout)`；全部失败返回最后一个错误，文案 `TCP 连接失败: {e}`。成功后 `set_nodelay(true)`。
- 线程模型：`open_tcp_client` 同步建连并置 `Open`，然后启动读线程；写句柄为 `try_clone()` 存入 `Mutex<Option<TcpStream>>`，读线程独占原句柄。
- 读循环：8192 字节；`Ok(0)`/`Err` → 进入断线处理；读到数据直接 `tx.send`。
- 断线处理：不自动重连 → `Closed("连接已断开")` 并结束；自动重连 → 置 `Connecting`，循环「先 `sleep(interval)`，再连接」；成功则换写句柄、置 `Open`，失败继续。**有意修正**：连接超时/拒绝都继续重试（C# 的 10 s 超时会让重连循环永久退出，登记偏离）。每轮循环前检查 stop，`close()` 后立即退出（不再尝试连接）。
- `tx`：`Conn` 契约是「非 Open 静默丢弃」；取写句柄 `write_all`，失败则置 `Closed("TCP 连接已断开")` 并 `shutdown`。
- `resize`：no-op。`close`：置 stop、对当前句柄（读/写任一存在时）`shutdown(Both)` 唤醒读线程、状态 `Closed("")`。
- 状态迁移沿用 `serial.rs` 的 `AtomicU8` + `close_if_open`：读线程只在 `Open` 时改状态，`close()` 先置 `Closed` 后读线程不会覆盖消息。
- `status_line` 仅在 `Open`/`Connecting` 时被 UI 使用（`Closed` 走通用文案）。

- [ ] **Step 1: 写失败测试** `crates/comtool-conn/tests/tcp_client_loopback.rs`

```rust
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use comtool_conn::{open_tcp_client, Conn, ConnStatus, TcpClientOptions};

fn wait_rx(conn: &dyn Conn, needle: &[u8], ms: u64) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut got = Vec::new();
    while Instant::now() < deadline {
        if let Ok(chunk) = conn.rx().try_recv() {
            got.extend_from_slice(&chunk);
            if got.windows(needle.len()).any(|w| w == needle) { return got; }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    got
}

fn spawn_echo_once() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            let mut buf = [0u8; 16];
            if let Ok(n) = s.read(&mut buf) { let _ = s.write_all(&buf[..n]); }
        }
    });
    port
}

#[test]
fn echo_roundtrip_and_status() {
    let port = spawn_echo_once();
    let mut c = open_tcp_client(&TcpClientOptions {
        host: "127.0.0.1".into(), port: port as i32, auto_reconnect: false,
        reconnect_interval: Duration::from_millis(100), timeout: Duration::from_secs(2),
    }).unwrap();
    assert_eq!(c.status(), ConnStatus::Open);
    assert_eq!(c.status_line().as_deref(), Some(format!("已连接 127.0.0.1:{port}").as_str()));
    c.tx(b"PING");
    assert_eq!(wait_rx(&*c, b"PING", 2000), b"PING");
    c.close();
    assert!(matches!(c.status(), ConnStatus::Closed(_)));
}

#[test]
fn reconnects_after_server_close() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut a, _)) = l.accept() { let _ = a.write_all(b"one"); }
        if let Ok((mut b, _)) = l.accept() { let _ = b.write_all(b"two"); }
    });
    let mut c = open_tcp_client(&TcpClientOptions {
        host: "127.0.0.1".into(), port: port as i32, auto_reconnect: true,
        reconnect_interval: Duration::from_millis(100), timeout: Duration::from_secs(2),
    }).unwrap();
    let got = wait_rx(&*c, b"two", 5000);
    assert!(got.windows(3).any(|w| w == b"one"));
    assert!(got.windows(3).any(|w| w == b"two"));
    c.close();
}

#[test]
fn connect_failure_message() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let err = open_tcp_client(&TcpClientOptions {
        host: "127.0.0.1".into(), port: port as i32, auto_reconnect: false,
        reconnect_interval: Duration::from_millis(100), timeout: Duration::from_millis(500),
    }).err().unwrap().to_string();
    assert!(err.contains("TCP 连接失败"), "{err}");
    let err = open_tcp_client(&TcpClientOptions {
        host: "  ".into(), port: 1, auto_reconnect: false,
        reconnect_interval: Duration::from_millis(100), timeout: Duration::from_millis(100),
    }).err().unwrap().to_string();
    assert_eq!(err, "TCP target host must not be empty.");
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-conn --test tcp_client_loopback
```

Expected: 编译失败（模块不存在）。

- [ ] **Step 3: 实现 `tcp.rs`**

按 Interfaces 与语义实现；状态用 `AtomicU8`（0=Connecting、1=Open、2=Closed）+ `Mutex<String>`，与 `serial.rs` 同构。同时在 `conn.rs` 给 `Conn` 加 `fn status_line(&self) -> Option<String> { None }`（T5/T8 复用）。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-conn --test tcp_client_loopback
cargo test -p comtool-conn
```

Expected: 全绿（既有 serial/ssh 测试不受影响）。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-conn
git commit -m "feat(rust): TCP 客户端连接（NoDelay、10s 建连超时、固定间隔重连）"
```

---

### Task 5: comtool-conn TCP 服务端（多客户端、选择、广播）

**Files:**
- Modify: `comtool-rs/crates/comtool-conn/src/tcp.rs`
- Modify: `comtool-rs/crates/comtool-conn/src/conn.rs`（`Conn` trait 增加默认方法）
- Modify: `comtool-rs/crates/comtool-conn/src/lib.rs`
- Create: `comtool-rs/crates/comtool-conn/tests/tcp_server_loopback.rs`

**Interfaces:**
- Consumes: Task 4 的 `tcp.rs`。
- Produces：

```rust
// conn.rs：默认实现，既有 SerialConn/SshConn/TcpClientConn 无需改动
pub trait Conn: Send {
    // …既有方法不变（status_line 在 T4 已加入）…
    fn is_server(&self) -> bool { false }
    fn clients(&self) -> Vec<String> { Vec::new() }
    fn selected_client(&self) -> Option<String> { None }
    fn select_client(&self, _endpoint: Option<&str>) -> Result<(), String> { Ok(()) }
    fn disconnect_client(&self, _endpoint: Option<&str>) {}
}

pub fn open_tcp_server(port: i32) -> Result<TcpServerConn, AppError>;
impl TcpServerConn { pub fn bound_port(&self) -> u16; }
// status_line()：0 个客户端 → "监听 0.0.0.0:{port}"；
//                n>0        → "监听 0.0.0.0:{port} · {n} 个客户端"
```

**语义细则：**
- 端口：`0` 允许（测试/临时端口，C# 同）；`< 0` 或 `> 65535` → `Err(Other("TCP server port must be between 1 and 65535."))`；绑定失败 → `Err(Other(format!("TCP 服务端启动失败: {e}")))`。
- 监听 `0.0.0.0:{port}`，`set_nonblocking(true)` + 20 ms 轮询 accept，便于 `close()` 退出；接入的 socket `set_nodelay(true)`。
- 客户端 key = `peer_addr().to_string()`（`ip:port`）；`clients()` 按 key 字节序升序（`BTreeMap`，等价 C# `StringComparer.Ordinal`）。
- 入站过滤：`selected == None` 或 `selected == Some(key)` 时 `tx.send`；其他客户端的数据**丢弃**（不排队）。
- 出站：选中且仍存在 → 只发该客户端；选中但已消失 → `tx` 静默丢弃（`Conn::tx` 无返回值；C# 抛 `The selected TCP client is no longer connected.`），并清理选择；未选中 → 广播。广播中单个客户端写失败 → 关闭该客户端（C# 吞错但不关）；选中客户端写失败 → 关闭该客户端并清空选择（C# 抛 `Could not send to the selected TCP client.`）。三条差异登记偏离。
- `select_client(Some(未知))` → `Err("The selected TCP client is no longer connected.".into())`；`Some(已知)` 设置；`None` 清除。
- `disconnect_client(Some(ep))` 关闭该客户端（不存在则 no-op）；`None` 关闭全部。
- 客户端断开：从表移除、关闭 socket、若它是选中项则清空选择。
- `close()`：置 stop、`shutdown` 全部客户端、关闭监听（`drop` listener）、状态 `Closed("")`，`clients()` 变空。

- [ ] **Step 1: 写失败测试** `crates/comtool-conn/tests/tcp_server_loopback.rs`

```rust
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use comtool_conn::{open_tcp_server, Conn};

fn wait_clients(c: &dyn Conn, n: usize, ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < deadline {
        if c.clients().len() == n { return; }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("clients 数量超时: {:?}", c.clients());
}

#[test]
fn broadcast_and_selection() {
    let mut srv = open_tcp_server(0).unwrap();
    let port = srv.bound_port();
    let mut a = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut b = TcpStream::connect(("127.0.0.1", port)).unwrap();
    a.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    b.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    wait_clients(&srv, 2, 2000);
    let eps = srv.clients();
    assert!(eps[0] < eps[1], "ordinal 升序");

    a.write_all(b"AAA").unwrap();
    b.write_all(b"BBB").unwrap();
    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !(got.windows(3).any(|w| w == b"AAA") && got.windows(3).any(|w| w == b"BBB")) {
        if let Ok(chunk) = srv.rx().try_recv() { got.extend_from_slice(&chunk); }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(got.windows(3).any(|w| w == b"AAA") && got.windows(3).any(|w| w == b"BBB"));

    // 选中 a：b 的入站被丢弃，出站只到 a
    srv.select_client(Some(&eps[0])).unwrap();
    b.write_all(b"hidden").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let mut leaked = Vec::new();
    while let Ok(chunk) = srv.rx().try_recv() { leaked.extend_from_slice(&chunk); }
    assert!(!leaked.windows(6).any(|w| w == b"hidden"), "未选中客户端数据被丢弃");

    srv.tx(b"XYZ");
    let mut buf = [0u8; 8];
    let n = a.read(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"XYZ");
    assert!(b.read(&mut buf).is_err() || buf[0] == 0, "b 未收到发送");

    assert_eq!(
        srv.select_client(Some("1.2.3.4:5")).unwrap_err(),
        "The selected TCP client is no longer connected."
    );
    srv.close();
    assert!(srv.clients().is_empty());
}

#[test]
fn client_disconnect_clears_selection() {
    let srv = open_tcp_server(0).unwrap();
    let port = srv.bound_port();
    let a = TcpStream::connect(("127.0.0.1", port)).unwrap();
    wait_clients(&srv, 1, 2000);
    let ep = srv.clients()[0].clone();
    srv.select_client(Some(&ep)).unwrap();
    drop(a);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !srv.clients().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(srv.clients().is_empty());
    assert_eq!(srv.selected_client(), None, "断开时清空选择");
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-conn --test tcp_server_loopback
```

Expected: 编译失败（`open_tcp_server` 未定义）。

- [ ] **Step 3: 实现 trait 默认方法与 `open_tcp_server`**

`Conn` 新方法全部给默认实现，避免改动 Serial/Ssh。服务器内部：

```rust
struct Reg { listener: Option<TcpListener>, clients: BTreeMap<String, TcpStream>, selected: Option<String> }
```

accept 线程与每客户端读线程共享 `Arc<Mutex<Reg>>` 与 `mpsc::Sender<Vec<u8>>`。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-conn
```

Expected: 全绿。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-conn
git commit -m "feat(rust): TCP 服务端（多客户端广播、选择过滤、逐客户端断开）"
```

---

### Task 6: Telnet 编解码状态机

**Files:**
- Create: `comtool-rs/crates/comtool-conn/src/telnet_codec.rs`
- Modify: `comtool-rs/crates/comtool-conn/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-conn/Cargo.toml`（无需新依赖）
- Modify: `comtool-rs/LICENSES.md`（不新增，本任务确认无依赖）

**Interfaces:**
- Produces：

```rust
pub const IAC: u8 = 255; // 其余常量同 C#：SE 240 / SB 250 / WILL 251 / WONT 252 / DO 253 / DONT 254
pub const OPT_BINARY: u8 = 0; pub const OPT_ECHO: u8 = 1; pub const OPT_SGA: u8 = 3;
pub const OPT_TTYPE: u8 = 24; pub const OPT_NAWS: u8 = 31;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decoded { pub data: Vec<u8>, pub replies: Vec<u8> }

pub struct TelnetCodec { /* 私有状态 */ }
impl TelnetCodec {
    pub fn new(terminal_type: &str, columns: u16, rows: u16) -> Self;
    pub fn start(&mut self) -> Vec<u8>;              // 12 字节，幂等（第二次返回空）
    pub fn feed(&mut self, input: &[u8]) -> Decoded; // 解码 + 生成协商回复
    pub fn encode(&mut self, data: &[u8]) -> Vec<u8>;// 出口转义
    pub fn resize(&mut self, columns: u16, rows: u16) -> Vec<u8>; // 0 忽略；未协商 NAWS 返回空
    pub fn terminal_type(&self) -> &str;
}
```

**语义细则（逐字节对齐 `TelnetStream`）：**
- 默认值：`terminal_type` trim 后为空 → `"XTERM-256COLOR"`；`columns <= 0`→100、`rows <= 0`→30（入参 `u16`，0 视为缺省）。
- `start()`（只一次）：`FF FB 18  FF FB 1F  FF FB 03  FF FD 03`。
- 解析状态机：`Data | Iac | Negotiation{verb} | Subnegotiation | SubnegotiationIac`，状态跨 `feed` 调用保留。
  - `IAC IAC` → 输出一个 `0xFF`。
  - `IAC WILL/WONT/DO/DONT` → 下一字节为选项，按回复表处理。
  - `IAC SB` → 收集子协商；`IAC SE` 结束；子协商内 `IAC IAC` → 一个 `0xFF`；子协商内 `IAC <其他>` → 丢弃整个子协商并消费该字节。
  - `IAC <其他命令>` → 两个字节都丢弃。
- 回复表（`replies`，按出现顺序拼接）；`ECHO`/`SGA`/`BINARY` 分「对方 WILL（remote 标志）」与「对方 DO（local 标志）」两套独立标志：
  - `WILL ECHO`：remote_echo 未置位 → `FF FD 01` 并置位；已置位不回复。
  - `WILL SGA`：remote_sga 未置位 → `FF FD 03` 并置位；已置位不回复。
  - `WILL BINARY`：remote_binary 未置位 → `FF FD 00` 并置位；已置位不回复。
  - 其他 `WILL` → `FF FE <opt>`（每次都回）。
  - `DO TTYPE`：local_ttype 未置位 → `FF FB 18` 并置位；已置位不回。
  - `DO NAWS`：local_naws 未置位 → `FF FB 1F` 并置位；**无论是否首次**随后都发 NAWS 子协商（C# 的 else 分支同）。
  - `DO SGA`：local_sga 未置位 → `FF FB 03` 并置位；已置位不回。
  - `DO BINARY`：local_binary 未置位 → `FF FB 00` 并置位；已置位不回。
  - 其他 `DO` → `FF FC <opt>`（每次都回）。
  - `WONT`：清 remote_echo/sga/binary 对应标志，不回复。`DONT`：清 local_ttype/naws/sga/binary 对应标志，不回复。
- 子协商：仅 `[TTYPE, TTYPE_SEND]`（`[24,1]`）→ 回 `FF FA 18 00 <UTF-8(terminal_type)> FF F0`；其余忽略不回复。
- 子协商出口统一 `send_subnegotiation`：payload 内 `0xFF` 双写，整体 `FF FA … FF F0`。
- NAWS：`clamp(columns,1,65535)`、`clamp(rows,1,65535)` 大端 4 字节，经同一转义（255 列会变成 5 个值字节，C# 同）。
- `encode`：逐字节——`0xFF` → `FF FF` 且清 `skip_leading_lf`；`local_binary` → 原样且清标志；`\r` → `0D 0A` 且置标志；`\n` → 标志置位则吞掉并清标志，否则 `0D 0A`；其他原样并清标志。`skip_leading_lf` 跨调用保留。
- `resize`：任一为 0 → 返回空且**不**更新存储值；`!local_naws` → 更新存储值、返回空；否则返回 NAWS 字节。

- [ ] **Step 1: 写失败测试（模块内 `#[cfg(test)] mod tests`）**

至少覆盖：

```rust
#[test] fn start_bytes_exact();                 // 12 字节，二次调用为空
#[test] fn iac_iac_yields_ff();
#[test] fn unknown_will_dont_and_unknown_do_wont(); // FF FB 63 → FF FE 63；FF FD 63 → FF FC 63
#[test] fn will_echo_replied_once();
#[test] fn do_naws_sends_will_then_naws();      // 80x30 → FF FB 1F FF FA 1F 00 50 00 1E FF F0
#[test] fn naws_255_is_escaped();               // 255x30 → … 00 FF FF 00 1E …
#[test] fn ttype_send_returns_is_payload();
#[test] fn split_sequences_across_feeds();      // feed(&[0xFF]) 再 feed(&[0xFB,0x18]) 结果等于一次 feed
#[test] fn sb_invalid_terminator_drops_whole(); // FF FA 18 01 FF 99 … → data 为空
#[test] fn egress_crlf_and_skip_lf_across_calls(); // encode("x\r") 后 encode("\n") 为空
#[test] fn egress_iac_doubled_even_before_binary();
#[test] fn binary_mode_disables_crlf_translation(); // DO BINARY 后 encode("\r") == [0x0D]
#[test] fn resize_before_naws_is_silent_then_sends();
```

断言用字面字节数组，例如：

```rust
let mut c = TelnetCodec::new("XTERM-256COLOR", 80, 30);
assert_eq!(c.start(), [0xFF,0xFB,0x18,0xFF,0xFB,0x1F,0xFF,0xFB,0x03,0xFF,0xFD,0x03]);
assert_eq!(c.start(), Vec::<u8>::new());
let d = c.feed(&[0xFF,0xFD,31]);
assert_eq!(d.replies, [0xFF,0xFB,0x1F,0xFF,0xFA,0x1F,0x00,0x50,0x00,0x1E,0xFF,0xF0]);
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-conn telnet_codec
```

Expected: 编译失败（模块不存在）。

- [ ] **Step 3: 实现状态机**

按语义细则实现。`feed` 每次返回本次产生的数据与回复；子协商缓冲与状态机状态是结构体字段。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-conn telnet_codec
```

Expected: 全绿。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-conn
git commit -m "feat(rust): Telnet IAC 协商状态机与出口转义（逐字节对齐 C#）"
```

---

### Task 7: Telnet 自动登录 + Telnet 连接

**Files:**
- Create: `comtool-rs/crates/comtool-conn/src/telnet_auto_login.rs`
- Create: `comtool-rs/crates/comtool-conn/src/telnet.rs`
- Modify: `comtool-rs/crates/comtool-conn/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-conn/Cargo.toml`（`regex = "1"`）
- Modify: `comtool-rs/Cargo.toml`（workspace 依赖 `regex = "1"`）
- Modify: `comtool-rs/LICENSES.md`（`regex 1.x` MIT OR Apache-2.0；传递 `regex-syntax` MIT OR Apache-2.0、`aho-corasick`/`memchr` Unlicense OR MIT，取 MIT 选项）
- Create: `comtool-rs/crates/comtool-conn/tests/telnet_loopback.rs`

**Interfaces:**
- Produces：

```rust
pub struct TelnetAutoLogin { /* 私有 */ }
impl TelnetAutoLogin {
    pub fn new(user: &str, password: &str) -> Self;
    /// 观察已解码字节；返回需要发送的凭据行（每条以 '\r' 结尾，由调用方再 encode）。
    pub fn observe(&mut self, data: &[u8]) -> Vec<String>;
}

pub struct TelnetOpenOptions {
    pub host: String,
    pub port: i32,          // 1..=65535，否则校验失败
    pub user: String,
    pub password: String,
    pub columns: u16,       // app 传 100
    pub rows: u16,          // app 传 30
    pub timeout: std::time::Duration, // 10s
}
pub fn open_telnet(opts: &TelnetOpenOptions) -> Result<TelnetConn, AppError>;
// 实现 Conn；status_line(): Open → Some(format!("已连接 {user}@{host}:{port}"))（user 为空则省略 "@"）
```

**语义细则（对齐 `TelnetAutoLogin`）：**
- `new`：null 归一为 `""`；`user` 为空时 `observe` 永远返回空。
- `observe`：
  1. 空数据返回空。
  2. **每 chunk 独立** `String::from_utf8_lossy` 转字符串追加到 `tail`（与 C# 的分块无状态解码一致）。
  3. 保留尾部最近 8192 个字符。
  4. 去 ANSI：正则 `\x1B(?:\[[0-?]*[ -/]*[@-~]|\][^\x07]*(?:\x07|\x1B\\)|[@-Z\\-_])`，替换为空串。
  5. `!user_sent && USER_RE.is_match(text)`（正则锚定末尾）→ `user_sent = true`、清 `tail`、返回 `vec![format!("{user}\r")]`。
  6. 否则 `user_sent && !password_sent && !password.is_empty() && PASS_RE.is_match(text)` → `password_sent = true`、清 `tail`、返回 `vec![format!("{password}\r")]`。
- 两个正则逐字复制 C#（`(?i)`，`\z` 结尾，`[:：]` 后允许 `[ \x00]*`）：

```
USER: (?i)(?:^|[\r\n])[^\r\n:]{0,80}?(?:>>?\s*)?(?:(?:please|enter|input|your)\s+)*(?:login(?:\s+as)?|login\s+(?:name|id)|user(?:\s*(?:name|id))?|account(?:\s*name)?|用户名|账号|登录名|登录|用户)\s*[:：][\s\x00]*\z
PASS: (?i)(?:^|[\r\n])[^\r\n:]{0,80}?(?:>>?\s*)?(?:(?:please|enter|input|your)\s+)*(?:password|passwd|passphrase|passcode|pin|密码|口令)(?:\s+for\s+[^\r\n:]+)?\s*[:：][\s\x00]*\z
```

用 `std::sync::LazyLock<regex::Regex>` 编译一次（`regex` 不支持 `RegexOptions.Compiled` 概念，无影响）。

`open_telnet` 语义：
- 校验文案：`Telnet host must not be empty.`、`Telnet port must be between 1 and 65535.`。
- `TcpStream::connect_timeout`（同 Task 4 的 DNS 助手，抽成 `tcp::connect_host(host, port, timeout)` 供两处复用）、`set_nodelay(true)`。
- `TelnetCodec::new("XTERM-256COLOR", opts.columns, opts.rows)`；`start()` 的 12 字节在建连后、读线程启动前同步写出（C# 同顺序）。
- 线程：读循环 8192 字节 → `codec.feed` → 写 `replies` → `auto_login.observe(&decoded.data)` → 每条经 `codec.encode` 写出 → 把 `decoded.data` 送 `tx`。
- 共享写路径：`Arc<Mutex<TelnetIo { stream: TcpStream /*try_clone*/, codec: TelnetCodec }>>`；`tx` 与读线程都在该锁内完成「编码 + 写」，避免 `skip_leading_lf` 竞态。读线程的读用原句柄，不持锁。
- `tx`：未 Open 静默丢弃；`write_all` 失败 → `Closed("Telnet 连接已断开")`。
- `close`：stop + `shutdown(Both)`；状态 `Closed("")`；状态迁移同 T4（`close_if_open`，读线程不覆盖 close 设置的消息）。
- `resize` → 锁内 `codec.resize` 并写返回字节。

- [ ] **Step 1: 写失败测试** 自动登录单元测试（模块内）：

```rust
#[test] fn login_prompt_variants() {
    for p in ["User name:", "host login: ", ">>User Name: ", "Login name: ", "Login ID: ",
              "Account name: ", "Please enter your user name: ", "用户名：", "Login ID: \0"] {
        let mut a = TelnetAutoLogin::new("root", "pw");
        assert_eq!(a.observe(p.as_bytes()), vec!["root\r".to_string()], "prompt={p:?}");
        assert!(a.observe(p.as_bytes()).is_empty(), "只发一次");
    }
}
#[test] fn password_only_after_user_prompt() {
    let mut a = TelnetAutoLogin::new("root", "pw");
    assert!(a.observe(b"Password: ").is_empty(), "用户提示前不发密码");
    assert_eq!(a.observe(b"login: "), vec!["root\r".to_string()]);
    assert_eq!(a.observe(b"Password for admin: "), vec!["pw\r".to_string()]);
    assert!(a.observe(b"Password: ").is_empty());
}
#[test] fn ansi_is_stripped_and_prompt_must_end_text() {
    let mut a = TelnetAutoLogin::new("root", "pw");
    assert_eq!(a.observe(b"\x1b[1mlogin:\x1b[0m "), vec!["root\r".to_string()]);
    let mut b = TelnetAutoLogin::new("root", "pw");
    assert!(b.observe(b"login: extra text").is_empty());
}
#[test] fn empty_password_and_empty_user_never_send() {
    assert!(TelnetAutoLogin::new("root", "").observe(b"Password: ").is_empty());
    assert!(TelnetAutoLogin::new("", "pw").observe(b"login: ").is_empty());
}
#[test] fn utf8_split_between_chunks_is_lossy_not_panic() {
    let mut a = TelnetAutoLogin::new("root", "pw");
    a.observe(&[0xE7, 0x94]);          // 「用」的前两字节
    a.observe(&[0xA8]);
    a.observe(b"\xe6\x88\xb7: ");      // 「户」
    // 不要求匹配（C# 同样会失败），只要求不 panic
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-conn telnet_auto_login
```

Expected: 编译失败。

- [ ] **Step 3: 实现自动登录与 `open_telnet`**

按 Interfaces 实现；把 Task 4 的 DNS/连接助手提升为 `pub(crate) fn connect_host(host:&str, port:u16, timeout:Duration) -> std::io::Result<TcpStream>`，Task 4 改为调用它。

- [ ] **Step 4: 写集成测试** `tests/telnet_loopback.rs`

```rust
#[test]
fn handshake_then_autologin_then_output() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port() as i32;
    let srv = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut handshake = [0u8; 12];
        s.read_exact(&mut handshake).unwrap();
        assert_eq!(handshake, [0xFF,0xFB,0x18,0xFF,0xFB,0x1F,0xFF,0xFB,0x03,0xFF,0xFD,0x03]);
        s.write_all(b"login: ").unwrap();
        let mut user = [0u8; 6];
        s.read_exact(&mut user).unwrap();
        assert_eq!(&user, b"root\r\n", "自动登录的 CR 经 encode 变 CRLF");
        s.write_all(b"Password: ").unwrap();
        let mut pass = [0u8; 8];
        s.read_exact(&mut pass).unwrap();
        assert_eq!(&pass, b"secret\r\n");
        s.write_all(b"Welcome\r\n").unwrap();
    });
    let mut c = open_telnet(&TelnetOpenOptions {
        host: "127.0.0.1".into(), port, user: "root".into(), password: "secret".into(),
        columns: 100, rows: 30, timeout: Duration::from_secs(2),
    }).unwrap();
    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !got.windows(7).any(|w| w == b"Welcome") {
        if let Ok(chunk) = c.rx().try_recv() { got.extend_from_slice(&chunk); }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(got.windows(7).any(|w| w == b"Welcome"));
    srv.join().unwrap();
    c.close();
}
```

- [ ] **Step 5: 运行确认通过**

```bash
cargo test -p comtool-conn
```

Expected: 全绿。若 `regex` 版本解析在 VM 失败，先在本机 `cargo build` 确认 `Cargo.lock` 已更新并随提交。

- [ ] **Step 6: 提交**

```bash
git add comtool-rs/Cargo.toml comtool-rs/Cargo.lock comtool-rs/crates/comtool-conn comtool-rs/LICENSES.md
git commit -m "feat(rust): Telnet 连接、提示符自动登录与回环集成测试"
```

---

### Task 8: Local 终端（portable-pty）

**Files:**
- Create: `comtool-rs/crates/comtool-conn/src/local.rs`
- Modify: `comtool-rs/crates/comtool-conn/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-conn/Cargo.toml`（`portable-pty = "0.9"`）
- Modify: `comtool-rs/Cargo.toml`（workspace 依赖 `portable-pty = "0.9"`）
- Modify: `comtool-rs/LICENSES.md`（`portable-pty 0.9` MIT；传递：`nix` MIT、`filedescriptor` MIT、`serial2` BSD-2-Clause OR Apache-2.0、`shell-words`、`downcast-rs`、`anyhow`、`log`、`libc` 均 MIT/Apache-2.0；Windows 目标另含 `winapi`、`winreg`、`bitflags`、`lazy_static`、`shared_library`，均为 MIT/Apache-2.0）
- Create: `comtool-rs/crates/comtool-conn/tests/local_pty.rs`

**Interfaces:**
- Produces：

```rust
pub fn open_local(columns: u16, rows: u16) -> Result<LocalConn, AppError>;
pub fn open_local_command(program: &str, args: &[&str], columns: u16, rows: u16)
    -> Result<LocalConn, AppError>;   // 测试与将来的自定义 shell 用
// 实现 Conn；status_line(): Open → Some("本地终端")
```

**语义细则：**
- 默认 shell：Windows `"cmd.exe"` 无参数；其他平台读 `$SHELL`，空则 `"bash"`。
- `PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }`；`openpty` → `CommandBuilder`（程序 + 参数 + `TERM=xterm-256color` + `COLORTERM=truecolor` + `cwd = std::env::current_dir()`）→ `slave.spawn_command` → **立即 drop slave**（Unix 需要，否则读端永不 EOF）。
- 读线程：`master.try_clone_reader()` 8192 字节循环；`Ok(0)`/`Err` → 若 stop 未置位则 `Closed("终端进程已退出")`，并结束。
- 写：`master.take_writer()` 存入 `Mutex<Option<Box<dyn Write + Send>>>`；`tx` 直接 `write_all`（PTY 缓冲足够，失败静默）。
- 句柄存放：`master: Mutex<Option<Box<dyn MasterPty + Send>>>`（resize 用）、`child: Mutex<Option<Box<dyn Child + Send + Sync>>>`（`spawn_command` 的返回类型；`Child: ChildKiller`，`kill()` 可用）。读线程持 reader，写句柄在 `Mutex` 里，避免跨线程共享 `master`。
- `resize`：取 `master` 锁 → `master.resize(PtySize{…})`，错误忽略。
- `close`：置 stop → `child.take()` 后 `kill()`、drop master/writer、状态 `Closed("")`；子进程结束后不得留下孤儿（Windows 上 ConPTY 关闭会终止会话）。状态迁移同 T4（`close_if_open`）。
- 进程退出但用户未关 tab：状态 `Closed("终端进程已退出")`，终端保留最后输出（C# 的 stopped screen 不在本 WP 范围）。

- [ ] **Step 1: 写失败测试** `crates/comtool-conn/tests/local_pty.rs`

```rust
use std::time::{Duration, Instant};
use comtool_conn::{open_local_command, Conn, ConnStatus};

fn collect_until(c: &dyn Conn, needle: &[u8], ms: u64) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut got = Vec::new();
    while Instant::now() < deadline {
        if let Ok(chunk) = c.rx().try_recv() {
            got.extend_from_slice(&chunk);
            if got.windows(needle.len()).any(|w| w == needle) { return got; }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    got
}

#[cfg(unix)]
#[test]
fn runs_command_and_forwards_input() {
    let mut c = open_local_command("sh", &["-c", "printf READY; cat"], 80, 24).unwrap();
    assert!(collect_until(&*c, b"READY", 3000).windows(5).any(|w| w == b"READY"));
    c.tx(b"ping\n");
    assert!(collect_until(&*c, b"ping", 3000).windows(4).any(|w| w == b"ping"));
    c.resize(100, 40);
    c.close();
    assert!(matches!(c.status(), ConnStatus::Closed(_)));
}

#[cfg(windows)]
#[test]
fn runs_cmd_and_reports_exit() {
    let mut c = open_local_command("cmd.exe", &["/c", "echo READY"], 80, 24).unwrap();
    assert!(collect_until(&*c, b"READY", 5000).windows(5).any(|w| w == b"READY"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && matches!(c.status(), ConnStatus::Open) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(matches!(c.status(), ConnStatus::Closed(_)), "进程退出后状态变 Closed");
    c.close();
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-conn --test local_pty
```

Expected: 编译失败（模块不存在）。

- [ ] **Step 3: 实现 `local.rs`**

`use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};`，错误统一 `AppError::Other(format!("终端启动失败: {e}"))`。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-conn --test local_pty
cargo test -p comtool-conn
```

Expected: 全绿。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/Cargo.toml comtool-rs/Cargo.lock comtool-rs/crates/comtool-conn comtool-rs/LICENSES.md
git commit -m "feat(rust): Local 终端（portable-pty，Windows ConPTY / Unix PTY）"
```

---

### Task 9: 应用层 —— 新建对话框 5 类型、打开/编辑/移除、空状态

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/tabs.rs`（`pub fn status_text`）
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`（仅 `SessionKind` 扩展，渲染在 T10）
- Modify: `comtool-rs/crates/comtool-app/Cargo.toml`（无新依赖）

**Interfaces:**
- Consumes: T2/T3 的 core 规则；T4/T5/T7/T8 的 `open_*`。
- Produces：

```rust
// app.rs
pub enum DialogMode { Serial, Ssh, Telnet, Tcp }

pub struct NewTabDialog {
    // …既有 serial/ssh 字段…
    pub telnet_port: String,        // "23"
    pub tcp_mode: String,           // "client" | "server"
    pub tcp_target: String,         // "127.0.0.1:2345"
    pub tcp_port: String,           // "2345"
    pub tcp_auto_reconnect: bool,   // false
    pub tcp_interval: String,       // "1.0"
}
// Telnet 分支复用 host/user/alias/password/remember_password，只新增 telnet_port；
// TCP 用独立的 tcp_* 字段（串口的 `port` 是端口名字符串，不复用）。

pub fn validate_telnet(host: &str, port: &str) -> Option<String>;
pub fn validate_tcp(mode: &str, target: &str, port: &str, interval: &str) -> Option<String>;

/// 侧栏头部与空状态共用：5 项 Serial / SSH / Telnet / TCP / Local terminal。
pub fn show_new_session_menu(app: &mut ComtoolApp, ui: &mut egui::Ui);

impl ComtoolApp {
    /// 下一次写盘的 passwd_enc（T9 抽出，SSH 的 next_passwd_enc 改为调用它）：
    /// remember 且密码非空 → 新密码（Windows DPAPI / 非 Windows 明文，失败沿用旧值）；
    /// 否则沿用旧值。
    pub(crate) fn next_enc(existing: &str, remember: bool, password: &str) -> String;
    pub fn add_telnet_session(&mut self, host: &str, port: i32, user: &str, alias: &str,
                              remember_password: bool, password: &str) -> Option<TelnetSession>;
    pub fn add_tcp_session(&mut self, mode: &str, target: &str, port: i32,
                           auto_reconnect: bool, interval: f64) -> Option<TcpSession>;
    pub fn open_telnet_session(&mut self, s: &TelnetSession);
    pub fn open_tcp_session(&mut self, s: &TcpSession);
    pub fn open_local_terminal(&mut self);
    pub fn open_session(&mut self, kind: SessionKind, id: &str);   // 扩展
    pub fn edit_session(&mut self, kind: SessionKind, id: &str);   // 扩展
    pub fn remove_session(&mut self, kind: SessionKind, id: &str) -> bool; // 扩展
}

// tabs.rs
pub fn status_text(status: &ConnStatus) -> String;
```

- `status_text`：`Open` → `已连接`，`Connecting` → `连接中…`，`Closed("")` → `未连接`，其余 → `断开/失败: {m}`。`app.rs` 的状态栏文案：`conn.status_line()` 返回 `Some` 时直接用它（Open 带端点细节、Connecting 为「连接断开，重连中…」），否则用 `status_text(&tab.status)`。

**语义细则：**
- `validate_telnet`：host trim 空 → `Host must not be empty.`；port 解析失败或不在 1..=65535 → `Telnet port must be between 1 and 65535.`。
- `validate_tcp`：server 只校验端口（不在 1..=65535 → `Port must be between 1 and 65535.`），不校验 target/interval；client 的 target 不可解析 → `Target must be host[:port].`，interval 解析失败/非有限/`<= 0` → `Reconnect interval must be a positive number of seconds.`。
- 对话框类型下拉只列 `Serial` / `SSH` / `Telnet` / `TCP`（C# 顺序，无 Local；Local 只从 `＋` 菜单进入）。
- Telnet 面板：`Host` / `Port` / `User` / `Alias` / `Password`（掩码）/ `Remember password`（默认勾选）/ 提示行 `Auto-login sends credentials only when a login prompt appears.`。
- TCP 面板：`Mode` 选择 `Client` / `Server`；client 显示 `Target`、`Auto reconnect` + `Enable`、`Interval (s)`；server 显示 `Port`。**不显示 Protocol 下拉**（UDP 未实现，登记偏离）。
- `do_connect` 新增两个分支：
  - Telnet：`add_telnet_session` 保存会话；`remember || password.trim().is_empty()` → 直接用返回会话，否则克隆并用 `store_passwd_enc` 写入一次性密码后连接（与既有 SSH 分支同结构）。
  - TCP：`add_tcp_session` + `open_tcp_session`；`add_*` 返回 `None` 时错误文案 `Could not save the Telnet session.` / `Could not save the TCP session.`。
- 打开会话：
  - Telnet/TCP client：每次点击开新 tab（C# 同）。
  - TCP server：同 key 的 tab 若仍是活动连接 → 只切到该 tab；若是已断开（`Closed`）的残留 tab → 先关掉再开新监听（C# 同）。
  - tab `session_id`：Telnet = `key`；TCP = `key`；Local = `None`。
  - tab 标题：Telnet = `telnet_display_name`；TCP = `tcp_display_name`（client 即 target，server 即 `TCP server :{port}`）；Local = `terminal`。
  - Telnet 连接参数 `columns=100, rows=30`（C# 建连默认），首次绘制时 resize 会补 NAWS。
- `edit_session`：Telnet 预填 host/port/user/alias（密码从 `resolve_passwd_enc` 取，失败留空；`remember_password = true`，与 SSH 编辑一致）；TCP 预填 mode/target/port/auto_reconnect/interval（`format!("{v}")` 即 C# `ToString("0.###")` 的等价输出：1.0 → `"1"`，0.5 → `"0.5"`）。
- `remove_session`：Telnet/TCP 调 core 的 remove 并写盘；关闭该 key 的全部 tab（现有 `close_tabs_for_session`）。
- 启动：`ComtoolApp::new` 不再 `new_tab_plain("终端 1")`；`close_tab` 允许 tabs 为空（`active = 0`）。中央面板无 tab 时显示空状态文本 `Select a session from the left` / `or click + to add a session` 与 `＋` 菜单；`show_new_session_menu` 本任务实现在 `app.rs`，T10 的侧栏头部复用同一函数（避免两处菜单分叉）。
- 调试钩子（T11 用）：`COMTOOL_RS_DEMO_OPEN=telnet:<key>,tcp:<key>,local`，首帧按顺序打开；`COMTOOL_RS_DEMO_DIALOG` 增加 `telnet|tcp` 取值。
- 现有测试调整（`app.rs` 模块内，均为「启动不再预建 tab」的连带修改）：
  - `close_tab` 去掉「tabs 为空则 `new_tab_plain("终端")`」兜底，改为 `if self.tabs.is_empty() { self.active = 0 }`，其余分支保持不变。
  - `tab_states_maps_session_id`、`close_tabs_for_session`、`remove_session_updates_cfg_and_tabs` 开头补 `app.new_tab_plain("t")`（原 `app.tabs[0]` 依赖启动 tab）。
  - `close_tabs_for_session` 末尾「关掉最后一个 tab → 兜底建本地空 tab」断言改为「`app.tabs.is_empty()` 且 `app.active == 0`」；`remove_session_updates_cfg_and_tabs` 的「剩本地空 tab」断言同步改为 `app.tabs.is_empty()`。
  - `open_serial_session_sets_id_and_title` 只断言 `tabs.last()`，无需改动。
  - `next_passwd_enc` 改名为 `next_enc`（`pub(crate)`），内部改用 `comtool_core::store_passwd_enc(&mut String, password)`，不再借道临时 `SshSession`；`add_ssh_session` 与三个既有测试（`next_passwd_enc_remember_false_keeps_existing` 等）调用点同步改名。

- [ ] **Step 1: 写失败测试**（`app.rs` 的 `#[cfg(test)] mod tests` 内追加）

```rust
#[test]
fn validate_telnet_cases() {
    assert_eq!(validate_telnet("", "23").as_deref(), Some("Host must not be empty."));
    assert_eq!(validate_telnet("h", "0").as_deref(), Some("Telnet port must be between 1 and 65535."));
    assert_eq!(validate_telnet("h", "65536").as_deref(), Some("Telnet port must be between 1 and 65535."));
    assert_eq!(validate_telnet("h", "abc").as_deref(), Some("Telnet port must be between 1 and 65535."));
    assert_eq!(validate_telnet(" h ", " 23 "), None);
}

#[test]
fn validate_tcp_cases() {
    assert_eq!(validate_tcp("server", "", "0", "1").as_deref(), Some("Port must be between 1 and 65535."));
    assert_eq!(validate_tcp("client", "bad host:1", "2345", "1").as_deref(), Some("Target must be host[:port]."));
    assert_eq!(validate_tcp("client", "h:1", "1", "0").as_deref(),
               Some("Reconnect interval must be a positive number of seconds."));
    assert_eq!(validate_tcp("client", "h:1", "1", "abc").as_deref(),
               Some("Reconnect interval must be a positive number of seconds."));
    assert_eq!(validate_tcp("client", "h", "1", "1.5"), None);
    assert_eq!(validate_tcp("server", "", "2345", ""), None, "server 不校验 interval");
}

#[test]
fn add_telnet_session_does_not_persist_unremembered_password() {
    let (mut app, path) = test_app();
    let s = app.add_telnet_session("10.0.0.9", 23, "root", "lab", false, "pw").unwrap();
    assert_eq!(s.key, "telnet:root@10.0.0.9:23");
    assert_eq!(app.cfg.telnet_sessions.len(), 1);
    let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["telnetSessions"][0]["alias"], "lab");
    assert_eq!(raw["telnetSessions"][0]["passwd_enc"], "", "不记住 → 不写盘");
}

#[test]
fn add_tcp_sessions_normalize() {
    let (mut app, _p) = test_app();
    let c = app.add_tcp_session("client", "127.0.0.1:2345", 1, true, 1.0).unwrap();
    assert_eq!(c.key, "tcp:client:127.0.0.1:2345");
    assert_eq!(c.port, 2345);
    let s = app.add_tcp_session("server", "", 2345, false, 1.0).unwrap();
    assert_eq!(s.key, "tcp:server:2345");
    assert_eq!(app.cfg.tcp_sessions.len(), 2);
}

#[test]
fn fresh_app_has_no_tabs() {
    let (app, _p) = test_app();
    assert!(app.tabs.is_empty(), "启动不再预建终端 1");
}

#[test]
fn status_text_variants() {
    assert_eq!(status_text(&ConnStatus::Open), "已连接");
    assert_eq!(status_text(&ConnStatus::Connecting), "连接中…");
    assert_eq!(status_text(&ConnStatus::Closed(String::new())), "未连接");
    assert_eq!(status_text(&ConnStatus::Closed("x".into())), "断开/失败: x");
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-app --lib
```

Expected: 编译失败（`validate_telnet` 等未定义）。

- [ ] **Step 3: 实现对话框与打开逻辑**

在 `app.rs` 的对话框 `match self.dialog.mode` 中追加 `Telnet` / `Tcp` 两个面板，字段宽度仍用 `FIELD_W`，蓝色 `OPEN` 与 `✕  Close` 沿用现有布局。`do_connect` 按上文分支实现。空状态渲染改到无 tab 分支（与 T10 共用菜单函数）。把 `ComtoolApp::status_text(tab)` 搬到 `tabs.rs` 为 `status_text(&ConnStatus)`，状态栏调用点（`ui()` 中 `ui.label(... Self::status_text(tab))`）改为先取 `tab.conn.as_ref().and_then(|c| c.status_line())`，`None` 时用 `status_text(&tab.status)`。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-app --lib
```

Expected: 全绿（注意 `test_app()` 相关旧测试需按新行为补 tab）。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): 新建对话框增至 5 类型（Telnet/TCP/Local）与空状态"
```

---

### Task 10: 侧栏分组、`＋` 菜单、TCP 服务端客户端条

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（中央面板上方的客户端条、`＋` 菜单函数）

**Interfaces:**
- Consumes: T2/T3 规则；T5 的 `Conn::{clients,selected_client,select_client,disconnect_client,is_server}`。
- Produces：

```rust
// sidebar.rs
pub enum SessionKind { Serial, Ssh, Telnet, Tcp }
// build_sections 签名不变，输出组序：串口 → SSH → Telnet → TCP
// 菜单函数在 T9 已落在 app.rs：crate::app::show_new_session_menu(app, ui)
```

**语义细则：**
- Telnet 组：`cfg.telnet_sessions`，按 `telnet_display_name` 小写自然序，再按 `key`；行标题 `telnet_row_title`；`sub = None`；`id = key`。
- TCP 组：过滤 `!is_udp_session`，按 `tcp_display_name` 小写自然序，再按 `key`；行标题 `tcp_row_title`；`sub = None`；`id = key`。
- UDP 会话不进侧栏（未实现，登记偏离），但保留在配置中。
- 状态点沿用 `state_of`（同 key 多 tab 取最高）。
- `＋` 菜单（侧栏头部与空状态共用；替换现有中文项「串口会话」「SSH 会话」为 C# 原文）：
  - `Serial` → `DialogMode::Serial`；
  - `SSH` → `DialogMode::Ssh`；
  - `Telnet` → `DialogMode::Telnet`，`telnet_port = "23"`；
  - `TCP` → `DialogMode::Tcp`，`tcp_mode="client"`、`tcp_target="127.0.0.1:2345"`、`tcp_port="2345"`、`tcp_interval="1.0"`；
  - `Local terminal` → 直接 `app.open_local_terminal()`（无对话框，C# 同）。
- 右键菜单问句：Telnet `Remove this Telnet session?`，TCP `Remove this TCP session?`；`detail = row.title`。
- TCP 服务端客户端条（仅在活动 tab 的 `conn.is_server()` 为真时显示，位于中央面板顶部、终端之前）：
  - 标签 `Clients`；
  - 下拉：`All clients` + `conn.clients()`，当前选中由 `conn.selected_client()` 决定；
  - 选择变化 → `conn.select_client(...)`，`Err` 用 egui 内联红字显示；
  - 按钮 `Disconnect` → `conn.disconnect_client(选中项或 None)`。
  - 这是 C# 放在会话设置对话框里的同一组控件，Rust 移到 tab 内（登记偏离）；不改变服务器语义。
- 表头仍为 `User sessions`；组标题 `串口` / `SSH` / `Telnet` / `TCP`。
- 空状态（无 tab）：`Select a session from the left`、`or click + to add a session`、`＋` 按钮。

- [ ] **Step 1: 写失败测试**（`sidebar.rs` 模块内）

```rust
#[test]
fn telnet_and_tcp_groups_and_order() {
    let mut cfg = AppConfig::default();
    cfg.serial_sessions = vec![ssp("COM2", 9600, "")];
    cfg.ssh_sessions = vec![ssh("10.0.0.1", "root", "")];
    cfg.telnet_sessions = vec![
        TelnetSession { host: "b".into(), port: 23, user: "u".into(), alias: "zeta".into(), ..Default::default() },
        TelnetSession { host: "a".into(), port: 23, user: "u".into(), alias: "alpha".into(), ..Default::default() },
    ];
    cfg.tcp_sessions = vec![
        TcpSession { protocol: "tcp".into(), mode: "server".into(), port: 2345, ..Default::default() },
        TcpSession { protocol: "tcp".into(), mode: "client".into(), target: "127.0.0.1:2345".into(), port: 2345, ..Default::default() },
        TcpSession { protocol: "udp".into(), mode: "client".into(), target: "a:53".into(), port: 2345, ..Default::default() },
    ];
    let secs = build_sections(&cfg, &[], &[]);
    let titles: Vec<&str> = secs.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["串口", "SSH", "Telnet", "TCP"]);
    assert_eq!(secs[2].rows[0].title, "alpha (u@a:23)");
    assert_eq!(secs[2].rows[1].title, "zeta (u@b:23)");
    assert_eq!(secs[3].rows.len(), 2, "UDP 不显示");
    assert_eq!(secs[3].rows[0].title, "127.0.0.1:2345 (TCP client)");
    assert_eq!(secs[3].rows[1].title, "TCP server :2345 (Listening on 0.0.0.0:2345)");
    assert_eq!(secs[3].rows[0].kind, SessionKind::Tcp);
}

#[test]
fn telnet_state_dot_follows_tabs() {
    let mut cfg = AppConfig::default();
    cfg.telnet_sessions = vec![TelnetSession { host: "h".into(), port: 23, user: "u".into(), key: "telnet:u@h:23".into(), ..Default::default() }];
    let states = vec![("telnet:u@h:23".to_string(), ConnState::Connecting)];
    let secs = build_sections(&cfg, &[], &states);
    assert_eq!(secs[0].rows[0].state, ConnState::Connecting);
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-app --lib sidebar
```

Expected: 编译失败（`TelnetSession`/`TcpSession` 字段与 `SessionKind::Tcp` 未就绪）。

- [ ] **Step 3: 实现分组与菜单**

替换 `draw_sessions` 头部的内联菜单为 `show_new_session_menu`；`draw_sessions`/右键菜单按新 `SessionKind` 补臂。中央面板无 tab 时复用同一菜单。实现客户端条（读取前三元组后执行动作，避免借用冲突，写法同侧栏）。

- [ ] **Step 4: 运行确认通过**

```bash
cargo test -p comtool-app
cargo test --workspace
```

Expected: 全绿。

- [ ] **Step 5: 本地手工冒烟（无显示环境可跳过）**

```bash
cargo run -p comtool-app -- --config /tmp/opencode/wp3-smoke.json
```

Expected: 空状态可见；`＋` 菜单 5 项；Telnet/TCP 对话框字段与 C# 标签一致。

- [ ] **Step 6: 提交**

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): 侧栏 Telnet/TCP 分组、＋ 菜单 5 类型、TCP 服务端客户端条"
```

---

### Task 11: VM 构建 + 端到端验证 + 截图 + 回填

**Files:**
- Create: `comtool-rs/deploy/verify-wp3.ps1`（纯 ASCII + CRLF，不入库前先确认先例：deploy 下脚本按 WP2 惯例忽略）
- Create: `/tmp/opencode/run-wp3-verify.py`（不入库，paramiko + schtasks 编排）
- Modify: `docs/superpowers/plans/2026-12-01-comtool-rust-m2-wp3.md`（回填〔实际〕）

**验证内容（全部 VM 本机回环）：**
1. VM 上 `cargo test --workspace`（先设 `$env:AWS_LC_SYS_PREBUILT_NASM='1'`），记录各 crate 通过数。
2. `cargo build --release`，部署 exe，记录耗时与字节数。
3. 临时配置目录 `D:\Users\zhangrui\wp3cfg`（`COMTOOL_AVALONIA_CONFIG_DIR` 指向它），其中：
   - `telnetSessions`: `{"transport":"telnet","key":"telnet:root@127.0.0.1:2323","host":"127.0.0.1","port":2323,"user":"root","alias":"mock-telnet"}`；
   - `tcpSessions`: client `127.0.0.1:2399`（`tcp:client:127.0.0.1:2399`，`auto_reconnect=false`）与 server `tcp:server:2398`；
   - 另放 1 条串口（`COM3`）与 1 条 SSH（`root@127.0.0.1:22`）会话，只为让侧栏截图出现 4 个分组。
4. `verify-wp3.ps1` 启动两个 mock 服务（PowerShell `TcpListener` 后台 job）：
   - 2323 Telnet：读满 12 字节握手并校验、发 `login: `、读一行记日志、发 `Password: `、读一行记日志、发 `Welcome to mock telnet`，保持连接；
   - 2399 TCP：accept 后发 `TCP-ECHO-OK`，随后把收到的字节回写。
   - 另从 VM 执行 `Test-NetConnection 172.16.66.48 -Port 23`（路线图 M2 验收线）。2026-12-01 从开发机实测该端口拒绝连接（22 端口开放）；若 VM 上同样不可达，记录为环境限制，Telnet 验收以 mock 服务 + 回环集成测试为准。
5. 分四次启动应用，每次 `COMTOOL_RS_DEMO_OPEN` 只开一个会话，截图后关闭：
   - `telnet:telnet:root@127.0.0.1:2323` → 断言 mock 日志收到 `root` 与 `secret` 两行（自动登录生效），截图可见 `Welcome to mock telnet`；
   - `tcp:tcp:client:127.0.0.1:2399` → 截图可见 `TCP-ECHO-OK`；
   - `tcp:tcp:server:2398` + 一个 PowerShell 客户端连入并发送 `CLIENT-1` → 截图可见 `CLIENT-1` 与状态 `监听 0.0.0.0:2398 · 1 个客户端`；
   - `local` → 截图可见 `cmd.exe` 提示符（如 `C:\Users\zhangrui>`）。
   另启动一次 `COMTOOL_RS_DEMO_DIALOG=telnet` 截新建对话框（字段与 C# 标签一致）；再启动一次（不打开会话）截侧栏 4 组列表。
6. 配置安全与真实配置兼容：跑前记录真实 `%APPDATA%\COMTool-Avalonia\config.json` 的 SHA-256，跑后比对一致；临时目录配置在四次启动前后 SHA 不变（打开会话不写盘）。另取真实配置副本（`192.168.1.12:23` 的 Telnet 会话，带 DPAPI token）跑 `COMTOOL_REAL_CONFIG=<副本> cargo test -p comtool-core --test real_config_roundtrip`，确认装载归一后字段不丢。
7. 截图产出到 `/tmp/opencode/vm-rust-artifacts/`：`win-wp3-telnet.png`、`win-wp3-tcp-client.png`、`win-wp3-tcp-server.png`、`win-wp3-local.png`、`win-wp3-sidebar.png`（临时配置的 4 个分组）、`win-wp3-dialog-telnet.png`。
8. 回填：提交哈希、各测试通过数、四条验证结论、截图文件名、发现的问题与修复、已知偏离。

**截图链路（沿用 WP2 已验证做法）：** dev 机 `DISPLAY=:99 ./freerdp/usr/bin/xfreerdp /v:172.16.66.163 /u:zhangrui /p:… /cert:ignore /size:1024x768 +auto-reconnect` 保持会话 1；schtasks 不带 `/RU /RP`；脚本 `SetForegroundWindow` + `SetWindowPos` 后 `CopyFromScreen`。

- [ ] **Step 1: 本地全量测试**

```bash
cd comtool-rs && export PATH="$HOME/.cargo/bin:$PATH" && cargo test --workspace
```

Expected: 全绿。

- [ ] **Step 2: VM 构建与测试**

```bash
cd /tmp/opencode/COMTool && python3 tools/vm-rust-deploy.py source && python3 tools/vm-rust-deploy.py build
```

Expected: 构建成功，记录耗时与 exe 字节数；VM `cargo test --workspace` 全绿（Local 测试在 Windows 走 `cmd.exe` 分支）。TCP 服务端测试绑定 `0.0.0.0` 可能弹 Windows 防火墙提示，回环测试不受影响，不放行也可通过。Local 的 ConPTY 测试在无交互桌面的计划任务里可能失败；若失败，记录错误并以 T11 的 `cmd.exe` 截图作为该平台证据。

- [ ] **Step 3: 端到端 + 截图**

执行 `python3 /tmp/opencode/run-wp3-verify.py`。预期：Telnet mock 日志含 `root`/`secret`，三张网络会话截图内容正确，Local 截图有命令提示符，config SHA 前后一致。

- [ ] **Step 4: 回填并提交**

在 T1–T10 的 Step 后追加〔实际〕（提交哈希、测试数、偏差修正），文末「实施回填」写验证结果与截图。

```bash
git add docs/superpowers/plans/2026-12-01-comtool-rust-m2-wp3.md
git commit -m "docs(rust): M2-WP3 实施回填（Telnet/TCP/Local 验证结果与已知偏离）"
git push origin feature/rust-port
```

---

## 已知偏离（开工前确认，收尾时重申）

1. **UDP 未实现**：配置中的 UDP 会话原样保留但不进侧栏；TCP 对话框不显示 `Protocol` 下拉。C# 支持 UDP 客户端/服务端。排 M3 或后续 WP。
2. **TCP 客户端重连**：保留「固定间隔、先等待再连接、无次数上限」，但修正 C# 「10 s 建连超时导致重连循环永久退出、终端读永不返回」的行为；超时与拒绝都继续重试。
3. **TCP 服务端发送失败与选中丢失**：广播/定向发送写失败的客户端会被关闭，选中客户端已断开时静默丢弃并清理选择；C# 广播模式吞错不关，定向失败抛 `Could not send to the selected TCP client.`，选中已断开抛 `The selected TCP client is no longer connected.`。`Conn::tx` 无返回值，Rust 无法把错误抛回终端写路径。
4. **TCP 服务端客户端控件位置**：C# 在会话设置对话框，Rust 放在 tab 内终端上方；能力（列表/选择/断开）一致。
5. **对话框简化**：不显示 C# 只读的 `Local` 字段（本地端点），不显示 TCP `Protocol`（见第 1 条）。
6. **Telnet 停止屏**：C# 的 `Session stopped` + `R` 重启 + `S` 保存不在本 WP；断线只改状态栏，重开走侧栏。TCP/SSH 的对应行为同样留待后续。
7. **ZMODEM 拦截、行尾隐式转换（implicitCrInLf/implicitLfInCr）、语法高亮**：Telnet/TCP 与 C# 一样挂在终端管道上。ZMODEM 已在 WP4 完成（串口/TCP/Telnet/SSH/Local 共用 `TabZmodem`）；行尾转换与语法高亮属 M4，本 WP 直通字节。
8. **密码存储**：Telnet 复用 SSH 的 `passwd_enc` 语义；非 Windows 明文（开发环境约定），Windows DPAPI。
9. **`upsert` 保留 `extra`**：C# 编辑会话会丢未知键，Rust 保留（避免数据丢失）。
10. **状态栏文案**：沿用 Rust 中文（`已连接 …`、`监听 0.0.0.0:{port} · {n} 个客户端`），C# 为英文（`Connected …` / `Listening on …` / `{n} client(s): …`）。
11. **侧栏图标**：仍用状态圆点，不引入 FontAwesome 字形（与 WP1/WP2 一致）。
12. **`updated` 单位**：Rust 的 `upsert_*`（含本 WP）写 Unix 毫秒，C# 写 Unix 秒。C# 不按该字段做逻辑判断，不影响往返功能，仅数值不同（M1 起已如此）。
13. **路线图 Telnet 验收主机**：`172.16.66.48:23` 当前无监听（2026-12-01 实测拒绝连接）；验收改用 VM 上的 mock Telnet 服务验证握手、自动登录与输出，真实主机待其启用 telnetd 后补测。
14. **新建按钮字形**：侧栏头部与空状态的 `+` 用 ASCII，C# 用 FontAwesome `fa-plus` 图标；全角 `＋` 在 16px 方形按钮内被裁切。

## 执行顺序与依赖

- T1 → T2 → T3 严格串行（同一 crate，`load` 钩子逐次追加）。
- T4、T6、T8 互不依赖，可在 T1 之后并行；T5 依赖 T4（复用 `tcp.rs`）；T7 依赖 T6 与 T4 的连接助手。
- T9 依赖 T2、T3、T4、T5、T7、T8；T10 依赖 T9（`SessionKind` 扩展）。
- T11 依赖 T1–T10。每个 Task 单独提交；T11 推送前跑 `cargo test --workspace` 与 VM 构建。
- LICENSES 更新随 T7（regex）与 T8（portable-pty）提交，不要留到最后。

## 实施回填（2026-12-01）

### 提交

| 提交 | 内容 |
|---|---|
| `f9ba902` | Task 1：`telnetSessions` / `tcpSessions` 配置模型，未知字段原样保留 |
| `5f23eed` | Task 2：Telnet key、显示名、归一、去重与装载归一 |
| `6664713` | Task 3：TCP 会话 key、`TcpTarget`、模式与端口规则 |
| `cc92715` | Task 4：TCP 客户端连接（自动重连、状态文案） |
| `d7f8d2d` | Task 5：TCP 服务端（多客户端广播、选择过滤、逐客户端断开） |
| `34a2f02` | Task 6：Telnet IAC 协商状态机与出口转义 |
| `f843391` | Task 6 补充：codec 断言改用 `is_empty` |
| `48bd4fe` | Task 7：Telnet 连接、提示符自动登录、回环集成测试 |
| `328d3e5` | Task 8：Local 终端（portable-pty，Windows ConPTY / Unix PTY） |
| `7f2b183` | Task 9：新建对话框 5 类型与空状态 |
| `fd15a6d` | Task 10：侧栏分组、`+` 菜单、TCP 服务端客户端条 |
| `3ef9a72` | 修复：DPAPI `DATA_BLOB` 布局、终端应答 ConPTY 光标查询、Windows 测试门控 |
| `656ca29` | 修复：TCP 服务端 accept 后改回阻塞；新增 app 级服务端数据面测试 |
| `36c8a6a` | 修复：本地终端退出轮询子进程；mock Telnet 回显用户名 |
| `576924e` | 修复：raw4 像素门限（M1.3 遗留断言不可达） |

### Task 1–10 实测

`cargo test --workspace`（开发机 Linux）：31 个测试目标、162 项全部通过。

| crate | 测试项 |
|---|---|
| `comtool-app` | 33（lib）+ 4（`config_ui`）+ 3（`servers_ui`） |
| `comtool-conn` | 18（lib）+ 2（`local_pty`）+ 1（`serial_loopback`）+ 1（`ssh_local`）+ 3（`tcp_client_loopback`）+ 2（`tcp_server_loopback`）+ 2（`telnet_loopback`） |
| `comtool-core` | 12（lib）+ 8（`config_roundtrip`）+ 3（`network_sessions`）+ 1（`real_config_roundtrip`）+ 4（`server_settings`）+ 5（`tcp_rules`）+ 5（`telnet_rules`） |
| `comtool-servers` | 32（lib） |
| `comtool-term` | 4（`cjk_offset`）+ 5（`draw`）+ 2（`dsr`）+ 6（`keys`）+ 4（`raw4_replay`）+ 2（`replay_pixel`） |

### Task 11 实测

- **VM 构建**：`cargo build --release` 全量 2 分 24 秒；后续增量 5–40 秒（按改动范围）。产物 `comtool-app.exe` 23,721,984 字节，部署到 `C:\Users\zhangrui\COMTool-Rust\`。
- **VM 工作区测试**：31 个测试目标、159 项全部通过（0 失败、无挂起）。Linux 上的 3 个 Unix-only 用例（`local_pty` 2 项、`ssh_local` 1 项）在 Windows 跳过。
- **mock Telnet**：`HANDSHAKE OK`、`user root`、`pass secret`（12 字节握手逐字节匹配 C# 固定序列）；终端显示 `login: root`、`Password:`、`Welcome to mock telnet`，顶部状态 `已连接 root@127.0.0.1:2323`。
- **TCP 客户端**：连接 2399 后显示 `TCP-ECHO-OK`。
- **TCP 服务端**：外部客户端 14:20:29 连入，终端显示 `CLIENT-1`，状态栏 `监听 0.0.0.0:2398 · 1 个客户端`。
- **Local 终端**：Windows 版本横幅与 `cmd.exe` 提示符 `C:\Users\zhangrui\COMTool-Rust>`。
- **配置**：临时目录 `D:\Users\zhangrui\wp3cfg` 的 `config.json` 在本轮前后 SHA-256 一致（本次 `dad4abad66719f069721e030e9bd5b57e09e2fdfedbf25b912b2f60fa5a9d968`），打开四个会话未写盘；真实配置 `%APPDATA%\COMTool-Avalonia\config.json` 前后一致（本轮 `520c04d8…42270`）。真实配置在 12 月 1 日白天多次变化，来源是用户正在运行的 C# 客户端自动保存（`updated` 为秒级），验证脚本只记录、不再把它当失败条件。
- **路线图验收线**：`172.16.66.48:23` 从开发机实测拒绝连接（22 端口开放），VM 上同样不可用；Telnet 验收按上条 mock 服务执行，真实主机待其启用 telnetd 后补测。

### 截图（`/tmp/opencode/vm-rust-artifacts/`，1920×1080 全屏，应用窗口最大化）

- `win-wp3-telnet.png`：Telnet 自动登录后的三段输出与状态栏。
- `win-wp3-tcp-client.png`：回声服务端 banner。
- `win-wp3-tcp-server.png`：客户端数据 `CLIENT-1` 与客户端计数。
- `win-wp3-local.png`：`cmd.exe` 提示符。
- `win-wp3-sidebar.png`：串口 / SSH / Telnet / TCP 四个分组，空状态提示与 `+`。
- `win-wp3-dialog-telnet.png`：新建对话框 Telnet 面板（Host / Port / User / Alias / Password / Remember password）。

### 发现的问题与修复

1. **DPAPI `DATA_BLOB`**：输出参数声明成 `*mut *mut Blob`（8 字节），而 `CryptProtectData` / `CryptUnprotectData` 会写入 16 字节结构，越界覆盖调用栈；Windows 上表现为密码解密失败、空密码，测试进程崩溃。改为按值传入/传出 `DataBlob`，并校验 `cb_data`。
2. **Windows 测试无法编译**：`ssh_local` 集成测试引用 Unix 专用 API，`cargo test --workspace` 在 VM 上直接编译失败。测试入口按 `cfg!(unix)` 跳过。
3. **侧栏新建按钮字形**：全角 `＋` 在 17px 方形按钮内被裁切，改 ASCII `+`（C# 用 FontAwesome）。见偏离 14。
4. **ConPTY 光标查询**：Server 2019 的 ConPTY 启动 `cmd.exe` 前发 `ESC[6n` 并阻塞等待 `ESC[row;colR`；终端把 `PtyWrite` 事件丢弃，表现为 Local 终端空白、`local_pty` 测试永久挂起。改为收集 `Event::PtyWrite`，由 `pump_rx` 每帧回写连接；新增 `comtool-term/tests/dsr.rs` 与 `tabs::tests::pump_rx_replies_to_cursor_query`。
5. **TCP 服务端连上即断**：Windows 上 `accept` 出的 socket 继承监听端的非阻塞状态，`client_loop` 第一次 `read` 得到 `WouldBlock` 被当作断开，netstat 可见服务端 `FIN_WAIT_2`。改为 accept 后 `set_nonblocking(false)`，并把 `WouldBlock` 当作重试。新增 app 级测试 `tcp_server_tab_receives_client_data`（VM 上先复现、修复后通过），覆盖 accept → rx → 终端与客户端计数。
6. **Local 退出状态不更新**：ConPTY 在子进程退出后不让 master 读端返回 EOF，读线程收不到结束事件。`status()` 增加 `child.try_wait()` 轮询。
7. **M1.3 遗留断言**：`replay_pixel` 的 Windows 门限 `aligned >= 12` 与末屏只有 8 个 CJK 行矛盾，任何实现都不可能通过；VM 首次全量运行即暴露。改为 `aligned >= cjk_rows.len() - 1`，硬门（无 Native、中心偏差 ≤ 1.5px）不变。
8. **验证脚本**：读到上一轮 `WP3-DONE` 就提前收尾并拉回旧截图；改为先删日志与 PNG、要求本轮日志非空后才认完成。
9. **终端首列被裁切**：第 0 列字形（`C`、`W`、`l`）贴单元格左缘，被面板裁剪切掉数像素，全屏截图可见首字母缺半。`draw_term` 增加 4px 左内边距，列数按剩余宽度计算，命中测试与绘制坐标同步。

### 已知偏离（收尾确认）

开工前列的 13 条继续有效；本 WP 收尾追加第 14 条（`+` 字形）。
