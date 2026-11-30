# M2-WP2 网络服务器（TFTP / FTP / HTTP）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rust 版新增 `comtool-servers` crate，实现与 C# `TftpServer` / `FtpServer` / `HttpFileServer` 行为一致的三个文件服务器；在应用内提供 `Servers management` 窗口（9 行服务器列表、启动/停止/配置、500 行输出、运行时限倒计时），配置读写与 C# 同一份 `config.json` 双向兼容。

**Architecture:** 协议引擎全部用 `std`（`UdpSocket` / `TcpListener`）手写，独立 crate `comtool-servers`，每个服务器一个后台线程，`start()` 同步绑定（绑定失败立即返回错误），`stop()` 置停止标志后线程在 250 ms 内退出。配置模型（`servers.{http,tftp,ftp}`）沉到 `comtool-core`，未知字段经 `#[serde(flatten)] extra` 原样保留。宿主状态机（行模型、日志时间戳与 500 行上限、运行时限）放在 `comtool-app/src/servers_ui.rs`，不依赖 egui，可 headless 测试；窗口绘制放在 `comtool-app/src/servers_view.rs`。

**Tech Stack:** Rust 2024 / egui(eframe) 0.37 / serde / `std::net` + `std::thread`。协议引擎不新增依赖（C# 三个引擎同样只用 BCL；`tiny_http`/`tftp`/`ftp` 等 crate 不引入）。UI 仅在 Windows 目标新增 `rfd 0.18`（MIT）用于文件夹选择；其他平台不引入该依赖，浏览按钮不可用。

**Spec:** `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（M2 范围第 1–3 条；§2.4 服务器列表；M3 依赖本 WP 的「服务器宿主框架 + 配置存储 + 日志组件」）

## Global Constraints

- 依赖仅限 MIT/Apache/BSD。协议引擎用 `std` 实现（TFTP UDP、FTP/HTTP TCP、路径守卫、时间戳）；唯一新增依赖是 Windows 目标的 `rfd 0.18`（MIT，文件夹选择），记入 `LICENSES.md`。
- config.json 与 C# 双向兼容：`servers` 由「未知字段原样透传」改为显式建模 `http/tftp/ftp`，其余 `ssh/telnet/nfs/vnc/cron/iperf` 仍经 `ServerSettings.extra` 原样保留；三个已知段内的未知键经各自 `extra` 保留。写盘不得丢字段、不得改其他值。
- 默认值、JSON 键名、字段类型逐一按 C# `ServerSettings.cs`：`http{port:80,rootDirectory:"",allowDirectoryListing:true,enableRuntimeLimit:true,runtimeSeconds:3600}`、`tftp{port:69,rootDirectory:"",showDownloadInfo:true,showUploadInfo:true,…}`、`ftp{port:21,rootDirectory:"",username:"",password:"",allowAnonymous:true,useUtf8:false,promptOnConnect:true,…}`。
- 协议行为以 C# 源码为准（详见各 Task 的「语义」小节），包括**已知的简化**：TFTP 只支持 octet（netascii 当 octet）、无选项协商；FTP 仅被动模式、LIST 用 ASCII；HTTP 无 Range/keep-alive/上传。
- 用户可见文案一律用 C# 原文（中英混排）：窗口标题 `Servers management`，行名 `TFTP 服务器`/`FTP 服务器`/`HTTP 服务器`/`SSH/SFTP 服务器`/`Telnet 服务器`/`NFS 服务器`/`VNC 服务器`/`Cron 服务器`/`Iperf 服务器`，面板标题与字段见 Task 7。
- 服务器日志由引擎产生（英文，C# 原文），UI 加 `[HH:mm:ss] ` 前缀并保留最近 500 行（超出丢最旧）。
- 运行时限只在 UI 层计时，与 C# 相同；到点日志 `服务器运行时间到，服务器已停止` 并停止该服务器。
- 关闭服务器窗口**不停止**服务器；应用退出时停止全部（`Drop`）。
- deploy `.ps1` 一律纯 ASCII（PS 5.1 CP936 陷阱）；VM 操作只动 `comtool-app.exe`，绝不碰 `COMTool.App.exe`；VM 上 C# 版可能占用 COM2/COM210，与本 WP 无关但不得终止。
- 中文文档措辞：严谨、去 AI 味、数字有出处。

## Review Focus

1. **C# 读回 Rust 写过的 config.json**：新增 `servers` 显式模型后，`servers.ssh/telnet/…` 与各段未知键不得丢，C# 版启动后端口/根目录/允许匿名等设置保持原值。→ T1 圆转测试 + T8 用真实配置。
2. **TFTP 下载/上传**：700 字节文件分 512+188 两块；正好 1024 字节时补一个 0 字节块；上传覆盖同名文件；`../` 拒绝。→ T3 集成测试 + T8 VM 实跑。
3. **HTTP 目录列表与穿越**：`/dir` 无尾斜杠 301；列表开关；`/../secret` 与 `/%2e%2e/secret` 均 403 且不泄露内容；HEAD 有头无体。→ T5 测试 + T8 `Invoke-WebRequest`。
4. **FTP 匿名为默认**：`allowAnonymous=true` 时任意用户名密码可登录；关闭后用户名大小写不敏感、密码大小写敏感；`CWD ..` 在根目录被拒（550）。→ T4 测试 + T8 `FtpWebRequest`。
5. **配置编辑与持久化**：启动服务器时保存、关闭窗口时保存；改端口后重启监听新端口；根目录为空时回落到「文档」目录，目录不存在时日志 `根目录不存在：{path}` 且不启动。→ T6 单测 + T8 截图。

---

### Task 1: comtool-core 服务器配置模型（TDD）

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`
- Modify: `comtool-rs/crates/comtool-core/src/lib.rs`（导出四个新结构体）
- Modify: `comtool-rs/crates/comtool-core/tests/config_roundtrip.rs`（`servers` 不再属于 unknown 顶层字段）
- Create: `comtool-rs/crates/comtool-core/tests/server_settings.rs`

**Interfaces:**
- Consumes: `serde::{Serialize, Deserialize}`、`serde_json::Value`、`HashMap`。
- Produces（`comtool_core::config`）：

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpServerSettings {
    pub port: u16,                       // 默认 80
    pub root_directory: String,          // 默认 ""
    pub allow_directory_listing: bool,   // 默认 true
    pub enable_runtime_limit: bool,      // 默认 true
    pub runtime_seconds: u32,            // 默认 3600
    #[serde(flatten)] pub extra: HashMap<String, Value>,
}
impl Default for HttpServerSettings { /* 上述默认值 */ }

pub struct TftpServerSettings {
    pub port: u16,                 // 默认 69
    pub root_directory: String,
    pub show_download_info: bool,  // 默认 true
    pub show_upload_info: bool,    // 默认 true
    pub enable_runtime_limit: bool,
    pub runtime_seconds: u32,
    #[serde(flatten)] pub extra: HashMap<String, Value>,
}

pub struct FtpServerSettings {
    pub port: u16,                 // 默认 21
    pub root_directory: String,
    pub username: String,
    pub password: String,
    pub allow_anonymous: bool,     // 默认 true
    pub use_utf8: bool,            // 默认 false
    pub prompt_on_connect: bool,   // 默认 true
    pub enable_runtime_limit: bool,
    pub runtime_seconds: u32,
    #[serde(flatten)] pub extra: HashMap<String, Value>,
}

pub struct ServerSettings {
    #[serde(default)] pub http: HttpServerSettings,
    #[serde(default)] pub tftp: TftpServerSettings,
    #[serde(default)] pub ftp: FtpServerSettings,
    /// ssh / telnet / nfs / vnc / cron / iperf 及未来新增段，原样保留。
    #[serde(flatten)] pub extra: HashMap<String, Value>,
}
```

- `AppConfig` 增加 `#[serde(default)] pub servers: ServerSettings`（放在 `ssh_sessions` 之后、`extra` 之前），`Default` 同步补 `servers: ServerSettings::default()`。
- 每个字段必须带 `#[serde(default)]` 或具名默认函数：配置里只出现部分键时，其余键取 C# 默认值，而不是反序列化失败。

**语义细则：**
- `port: u16`；配置值 `0` 允许（测试绑定 0 端口用引擎 API，不经配置），`>65535` 由 serde 报错（C# 为 int，实际 UI 限制 1–65535）。
- `runtime_seconds: u32`，C# UI 限制 1–86400；反序列化不做范围校验。
- `username` 为空时**不**在 core 里填系统用户名（保持纯函数）；由 UI 打开 FTP 面板时填 `USERNAME`（Windows）/`USER`（其他）环境变量值，与 C# `Environment.UserName` 对应。

- [ ] **Step 1: 写失败测试** `comtool-core/tests/server_settings.rs`

```rust
use comtool_core::config::{AppConfig, FtpServerSettings, HttpServerSettings, TftpServerSettings};
use std::path::Path;

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config-sample.json")
}

#[test]
fn defaults_match_csharp() {
    let h = HttpServerSettings::default();
    assert_eq!((h.port, h.root_directory.as_str(), h.allow_directory_listing), (80, "", true));
    assert!(h.enable_runtime_limit);
    assert_eq!(h.runtime_seconds, 3600);
    let t = TftpServerSettings::default();
    assert_eq!(t.port, 69);
    assert!(t.show_download_info && t.show_upload_info);
    let f = FtpServerSettings::default();
    assert_eq!(f.port, 21);
    assert!(f.allow_anonymous);
    assert!(!f.use_utf8);
    assert!(f.prompt_on_connect);
}

#[test]
fn fixture_servers_are_typed() {
    let cfg = AppConfig::load(&fixture()).unwrap();
    assert_eq!(cfg.servers.http.port, 80);
    assert!(cfg.servers.http.allow_directory_listing);
    assert_eq!(cfg.servers.http.runtime_seconds, 3600);
    assert_eq!(cfg.servers.tftp.port, 69);
    assert_eq!(cfg.servers.ftp.port, 21);
    assert!(cfg.servers.ftp.allow_anonymous);
    for key in ["ssh", "telnet", "nfs", "vnc", "cron", "iperf"] {
        assert!(cfg.servers.extra.contains_key(key), "missing servers.{key}");
    }
}

#[test]
fn servers_roundtrip_keeps_unknown_inner_and_sibling() {
    let raw = r#"{
      "servers": {
        "http": {"port": 8080, "customInner": {"a": 1}},
        "tftp": {"showDownloadInfo": false},
        "ftp": {},
        "customServer": {"port": 9999}
      }
    }"#;
    let cfg: AppConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.servers.http.port, 8080);
    assert_eq!(cfg.servers.http.allow_directory_listing, true); // 缺省取 C# 默认
    assert!(!cfg.servers.tftp.show_download_info);
    assert!(cfg.servers.http.extra.contains_key("customInner"));
    assert!(cfg.servers.extra.contains_key("customServer"));

    let text = serde_json::to_string(&cfg).unwrap();
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
    assert!(text.contains("customInner"));
    assert!(text.contains("customServer"));
    assert!(text.contains("\"allowDirectoryListing\":true"));
}

#[test]
fn real_fixture_roundtrip_is_stable() {
    let cfg = AppConfig::load(&fixture()).unwrap();
    let mut p = std::env::temp_dir();
    p.push("comtool-rust-servers-roundtrip.json");
    cfg.save(&p).unwrap();
    let back = AppConfig::load(&p).unwrap();
    assert_eq!(cfg, back);
    let _ = std::fs::remove_file(&p);
}
```

同时把 `config_roundtrip.rs` 的 `unknown_top_level_fields_preserved` 列表去掉 `"servers"`，并加断言 `cfg.servers.http.port == 80`。

- [ ] **Step 2: 运行确认失败**

```bash
cd comtool-rs && export PATH="$HOME/.cargo/bin:$PATH" && cargo test -p comtool-core --test server_settings
```

Expected: 编译失败（`HttpServerSettings` 未定义）。

- [ ] **Step 3: 实现**

按上面结构体与默认值实现；`ServerSettings` 的 `Default` 手写（三个字段 `Default::default()` + 空 `extra`）。`lib.rs` 增加：

```rust
pub use config::{AppConfig, FtpServerSettings, HttpServerSettings, SerialParams,
                 SerialSession, ServerSettings, SshSession, TftpServerSettings};
```

- [ ] **Step 4: 运行全部 core 测试**

```bash
cargo test -p comtool-core
```

Expected: 全绿，含原有 `unknown_top_level_fields_preserved`（`servers` 已从列表移除）与 `real_config_roundtrip`（opt-in 不变）。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core
git commit -m "feat(rust): comtool-core 显式建模 servers.{http,tftp,ftp}，未知段/未知键原样保留"
```

---

### Task 2: comtool-servers crate 骨架 + 路径守卫 + 日志队列（TDD）

**Files:**
- Create: `comtool-rs/crates/comtool-servers/Cargo.toml`
- Create: `comtool-rs/crates/comtool-servers/src/lib.rs`
- Create: `comtool-rs/crates/comtool-servers/src/pathguard.rs`
- Modify: `comtool-rs/Cargo.toml`（members + `[workspace.dependencies]`）
- Modify: `comtool-rs/crates/comtool-app/Cargo.toml`（依赖 `comtool-servers`）

**Interfaces:**
- Consumes: `std::net`、`std::sync::{Arc, Mutex, atomic}`、`thiserror`（工作区已有）。
- Produces：

```rust
pub struct LogQueue(Arc<Mutex<VecDeque<String>>>);
impl LogQueue {
    pub fn new() -> Self;
    pub fn push(&self, line: impl Into<String>);
    pub fn drain(&self) -> Vec<String>;      // 取走当前全部待处理行，供 UI 加时间戳
}

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("bind failed: {0}")]
    Bind(#[from] std::io::Error),
    #[error("invalid root: {0}")]
    Root(String),
}

/// 服务器统一接口（对应 C# IServerHost）。
pub trait ServerHost: Send {
    fn name(&self) -> &'static str;   // "TFTP server" / "FTP server" / "HTTP server"
    fn port(&self) -> u16;            // start 后为实际端口（支持 0）
    fn is_running(&self) -> bool;
    fn start(&mut self) -> Result<(), ServerError>;
    fn stop(&mut self);
}

/// 把客户端给的相对路径解析到 root 内。
pub enum JoinMode {
    /// HTTP/TFTP：去掉前导 '/'，任何 ".." 段直接拒绝（TFTP 语义），
    /// HTTP 允许 ".." 归约但结果必须在 root 内（见下）
    StripLeadingSlash,
    /// FTP：绝对路径（前导 '/' 或盘符）拒绝；".." 允许归约但不越过 root
    RejectAbsolute,
}
pub fn join_under_root(root: &Path, rel: &str, mode: JoinMode) -> Option<PathBuf>;
```

**路径语义（逐条对齐 C#）：**
- 先把 `\` 统一成 `/`；NUL 字符 → `None`。
- `StripLeadingSlash`：去掉所有前导 `/`；`join_under_root` **允许 `..` 归约**，但栈永远不能弹出 root 之外的段；结果等于 root 时由调用方决定是否允许（TFTP 拒绝，HTTP 允许）。
- `RejectAbsolute`：`rel` 以 `/` 或 `\` 开头，或第一段匹配 `[A-Za-z]:` → `None`。
- 任何段包含 `:`（Windows 备用数据流/盘符）→ `None`。
- 用 `Path::components` 词法归约，不要求路径存在（上传目标可能不存在）。
- 比较是否在 root 内用词法前缀比较；Windows 下大小写不敏感（`cfg!(windows)` 时把两边转小写再比），与 C# `OrdinalIgnoreCase` 一致。

- [ ] **Step 1: 写失败测试**（`pathguard.rs` 文件内 `#[cfg(test)] mod tests`）

```rust
#[test]
fn rejects_parent_escape() {
    let root = Path::new("/srv/root");
    assert_eq!(join_under_root(root, "../etc/passwd", JoinMode::StripLeadingSlash), None);
    assert_eq!(join_under_root(root, "a/../../etc", JoinMode::StripLeadingSlash), None);
    assert_eq!(join_under_root(root, "a/../../etc", JoinMode::RejectAbsolute), None);
}

#[test]
fn normalizes_inner_parent() {
    let root = Path::new("/srv/root");
    assert_eq!(
        join_under_root(root, "a/../b.txt", JoinMode::StripLeadingSlash),
        Some(PathBuf::from("/srv/root/b.txt"))
    );
    assert_eq!(
        join_under_root(root, "/sub/./x.txt", JoinMode::StripLeadingSlash),
        Some(PathBuf::from("/srv/root/sub/x.txt"))
    );
}

#[test]
fn ftp_rejects_absolute_and_backslash_absolute() {
    let root = Path::new("/srv/root");
    assert_eq!(join_under_root(root, "/etc/passwd", JoinMode::RejectAbsolute), None);
    assert_eq!(join_under_root(root, "\\windows\\x", JoinMode::RejectAbsolute), None);
}

#[test]
fn root_itself_is_returned_for_empty_relative() {
    let root = Path::new("/srv/root");
    assert_eq!(join_under_root(root, "", JoinMode::StripLeadingSlash), Some(root.to_path_buf()));
    assert_eq!(join_under_root(root, ".", JoinMode::RejectAbsolute), Some(root.to_path_buf()));
}
```

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-servers
```

Expected: 包不存在/编译失败。

- [ ] **Step 3: 实现 crate 骨架与守卫**

`Cargo.toml`：

```toml
[package]
name = "comtool-servers"
version.workspace = true
edition.workspace = true
license.workspace = true

[dependencies]
thiserror = { workspace = true }
```

根 `Cargo.toml`：members 加 `"crates/comtool-servers"`；`[workspace.dependencies]` 加 `comtool-servers = { path = "crates/comtool-servers" }`。`comtool-app/Cargo.toml` 依赖加 `comtool-servers = { workspace = true }`。

`lib.rs` 先声明 `pub mod pathguard;` 与 `pub use pathguard::{join_under_root, JoinMode};`，`LogQueue` / `ServerError` / `ServerHost` 同时建好。

- [ ] **Step 4: 测试 + 提交**

```bash
cargo test -p comtool-servers
git add comtool-rs/Cargo.toml comtool-rs/crates/comtool-servers comtool-rs/crates/comtool-app/Cargo.toml
git commit -m "feat(rust): 新建 comtool-servers（宿主接口/日志队列/路径守卫）"
```

---

### Task 3: TFTP 服务器（TDD）

**Files:**
- Create: `comtool-rs/crates/comtool-servers/src/tftp.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`（`pub mod tftp; pub use tftp::TftpServer;`）

**Interfaces:**

```rust
pub struct TftpConfig {
    pub port: u16,          // 0 = 系统分配
    pub root: PathBuf,      // 必须已存在
    pub show_download: bool,
    pub show_upload: bool,
}
impl TftpServer {
    pub fn new(cfg: TftpConfig, logs: LogQueue) -> Self;
}
impl ServerHost for TftpServer { /* name() = "TFTP server" */ }
```

**语义（对齐 `TftpServer.cs`）：**
- 主 socket `UdpSocket::bind(("0.0.0.0", port))`，`set_read_timeout(200ms)`；循环 `recv_from`，超时检查停止标志。
- `start()` 绑定成功后记录实际端口、打印 `Starting TFTP server, please wait...` 与 `TFTP server started`，再起线程；绑定失败返回 `ServerError::Bind`（不打印 started）。
- 请求 `<2 字节 opcode><filename\0><mode\0>[options…]`；opcode 非 1/2 → 错误码 4 `Illegal TFTP operation`；文件名为空 → 同上。
- 路径：`join_under_root(root, name, StripLeadingSlash)`，`None` 或结果 == root → 错误码 2 `Access violation`。任何 `..` 段拒绝（调用前检查 `name` 的 `/` 或 `\` 分割段）。
- 新开 `UdpSocket::bind(("0.0.0.0", 0))` 并 `connect(remote)` 做传输（C# 同样使用新 TID）。
- **RRQ**：文件不存在 → 错误码 1 `File not found`；读失败 → 错误码 2 `Access violation`；整文件读入内存；按 512 字节分块，块号从 1；每块发送后等 ACK（同块号），1000 ms 超时、最多重发 3 次（共 4 次）；文件为 512 整数倍时补一个 0 字节块；结束且 `show_download` → `Download: {fileName} ({bytes} bytes)`。
- **WRQ**：父目录不存在 → 错误码 2 `Access violation`；先发 ACK 0；循环收 DATA（10 s 超时），重复的上一块重新 ACK 并继续，块号不符则终止；写入（`File::create` 覆盖）；收到 `<512` 字节块结束；`show_upload` → `Upload: {fileName} ({total} bytes)`。
- 错误包：opcode 5 + 错误码 + ASCII 文本 + `\0`。
- `stop()`：置标志，多等一个读超时周期关闭 socket；打印 `TFTP server stopped`（只打印一次）。
- 不做选项协商；`mode` 忽略。

- [ ] **Step 1: 写失败测试**（`tftp.rs` 内 `#[cfg(test)] mod tests`，临时目录用 `std::env::temp_dir()` + 进程号 + 计数器，`Drop` 清理）

必测用例：
1. `read_request_sends_700_bytes_in_two_blocks`：写 700 字节文件；客户端发 RRQ；收 DATA(1)=512、DATA(2)=188，重组等于原文；客户端逐块 ACK。
2. `read_exact_multiple_gets_zero_length_final_block`：1024 字节 → 收到块 1(512)、2(512)、3(0)。
3. `missing_file_returns_error_1`。
4. `write_request_stores_uploaded_bytes`：客户端收 ACK0，发 DATA(1) 600 字节、DATA(2) 88 字节，收 ACK1/ACK2；磁盘内容一致。
5. `traversal_is_rejected_with_error_2`：文件名 `../evil.txt`。
6. `log_flags_suppress_messages`：`show_download=false` 时下载后 `logs.drain()` 为空。
7. `stop_releases_port`：port 0 启动，记录端口，stop 后同一端口可再次 bind。
8. `bind_failure_returns_error`：先占用端口，再构造 TFTP 同端口，`start()` 返回 `Err`。

客户端辅助函数（测试内）：`send_rrq(sock, name)`、`recv_block(sock)`、`send_ack(sock, block)`，超时 2 s。

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-servers tftp
```

- [ ] **Step 3: 实现**

线程模型：`start()` 绑定主 socket 后 `thread::spawn`；每个请求在循环内直接处理或再 `spawn`（C# 是每请求 `Task.Run`；为避免阻塞主循环，采用每请求 `spawn`，线程持有 `Arc<AtomicBool>` 停止标志，传输循环每轮检查）。

- [ ] **Step 4: 测试 + 提交**

```bash
cargo test -p comtool-servers
git add comtool-rs/crates/comtool-servers
git commit -m "feat(rust): comtool-servers TFTP（RRQ/WRQ/512 块/重传/路径守卫）"
```

---

### Task 4: FTP 服务器（TDD）

**Files:**
- Create: `comtool-rs/crates/comtool-servers/src/ftp.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`（`pub mod ftp; pub use ftp::FtpServer;`）

**Interfaces:**

```rust
pub struct FtpConfig {
    pub port: u16,
    pub root: PathBuf,
    pub username: String,
    pub password: String,
    pub allow_anonymous: bool,
}
impl FtpServer { pub fn new(cfg: FtpConfig, logs: LogQueue) -> Self; }
impl ServerHost for FtpServer { /* name() = "FTP server" */ }
```

**语义（对齐 `FtpServer.cs`）：**
- 控制连接 `TcpListener` 阻塞 accept；每客户端一线程；`start()` 后日志 `FTP server started on port {port}`；`stop()` 日志 `FTP server stopped`。
- 控制连接按 UTF-8（lossy）逐行读；每条回复以 `\r\n` 结尾，用 ASCII 写出（与 C# `Encoding.ASCII` 一致）。
- 连接建立：`220 COMTool FTP server ready`；日志 `Client {ip} connected` / 断开时 `Client {ip} disconnected`。
- 命令（大小写不敏感，参数保留原样）：
  - `USER` → 记用户名，`331 Password required`。
  - `PASS` → `allow_anonymous` 为真则任意（含未发 USER）成功；否则用户名与配置（空则 `USERNAME`/`USER` 环境变量）不区分大小写比较、密码**区分大小写**精确比较；成功 `230 Login successful.`，失败清空已提供用户名并 `530 Login incorrect.`。
  - `SYST` → `215 UNIX Type: L8`。
  - `FEAT` → 一次写出 `211-Features:\r\n PASV\r\n UTF8\r\n211 End\r\n`。
  - `TYPE` → `200 Type set to I`；`NOOP` → `200 OK`。
  - `PWD` → `257 "{/当前路径}" is the current directory.`（根为 `/`；路径分隔符输出 `/`）。
  - `CWD arg` → 解析到 root 内且目录存在 → 更新当前路径 + `250 Directory changed.`；否则 `550 Directory not available.`；`CWD ..` 在根 → 550。
  - `CDUP` → 根目录保持根，回复 `250 Directory changed.`。
  - `PASV` → 新建 `TcpListener::bind(("0.0.0.0", 0))`，记录；回复 `227 Entering Passive Mode ({a},{b},{c},{d},{p1},{p2}).`（a–d 取控制连接本地 IPv4，p1/p2 为端口高低字节）。
  - `LIST [path]` / `NLST` → 解析目录；不存在 → `550 Directory not available.`；否则 `150 Opening data connection for directory list.`，等待数据连接 15 s（超时 `426 Data connection timeout.`；未先 PASV 则 `150` 后 `425 Use PASV first.`）；`NLST` 每行一个名字 + `\n`；`LIST` 每行 `drwxr-xr-x` 或 `-rw-r--r--` + `    1 ftp      ftp      ` + 12 列右对齐大小（目录 4096）+ ` Oct 26 12:00 ` + 名字 + `\n`；ASCII 编码写出；完成后 `226 Directory send OK.`。
  - `RETR arg` → 文件不存在 `550 File not found.`；否则 150/数据连接/81920 字节分块写出/`226 Transfer complete ({bytes} bytes).`；日志 `RETR {arg}`。
  - `STOR arg` → 路径越界 `550 Path not allowed.`；父目录不存在按 C# 行为：`File::create` 失败 → 数据连接建立后写失败，回复 `426`/关闭（实现为：父目录不存在时先回 `550 Path not allowed.`，并在注释中记录该差异；测试不覆盖父目录不存在的具体回复码）；正常：150/接收/覆盖写/`226 Transfer complete ({bytes} bytes).`；日志 `STOR {arg} ({bytes} bytes)`。
  - `SIZE arg` → 文件存在 `213 {len}`，否则 `550 File not found.`。
  - `MKD arg` → 创建（允许中间目录）→ `257 "{arg}" created.`。
  - `RMD arg` → 仅空目录 → `250 Directory deleted.`，否则 `550 Path not allowed.`。
  - `DELE arg` → 文件存在删除 `250 Delete operation successful.`；否则 `550 File not found.`；日志 `DELE {arg}`。
  - `QUIT` → `221 Goodbye.` 后关闭。
  - 其他 → `502 Command not implemented.`。
- 路径解析：`RejectAbsolute`；`CWD`/`RETR`/`STOR`/`SIZE`/`MKD`/`RMD`/`DELE` 均相对当前目录；结果必须严格在 root 内或等于 root。
- 不做 TLS、主动模式、`APPE/REST/RNFR/RNTO/MDTM/MLSD`；`use_utf8`/`prompt_on_connect` 不在引擎内消费（与 C# 相同）。

- [ ] **Step 1: 写失败测试**（`ftp.rs` 内 `#[cfg(test)] mod tests`）

客户端辅助：`FtpTestClient { stream: TcpStream, reader: BufReader<TcpStream> }`，`cmd(&str) -> String`（写一行、读一行），`pasv() -> TcpStream`（发 PASV、解析 227、连接），`read_all()`。

必测用例：
1. `anonymous_login_and_pwd`：`USER x` → 331；`PASS y` → 230；`PWD` → `257 "/" is the current directory.`。
2. `list_and_retr`：临时 root 放 `hello.txt`（内容 `hello ftp`）与子目录 `sub`；PASV + LIST 含两行且格式前缀正确；PASV + RETR 得原文，随后 226。
3. `stor_writes_file`：PASV + STOR 上传 `uploaded.txt`，磁盘内容一致。
4. `non_anonymous_requires_credentials`：`allow_anonymous=false`、`alice/s3cret`；错误用户名/密码均 530；正确 230。
5. `traversal_rejected`：`RETR ../../etc/passwd` → 550；`CWD ..` → 550。
6. `unknown_command_502`；`QUIT` → 221。
7. `nlst_one_name_per_line`。
8. `cwd_and_pwd_roundtrip`：`CWD sub` → 250，`PWD` → `257 "/sub" …`。

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-servers ftp
```

- [ ] **Step 3: 实现**

数据连接：`accept` 用 `set_nonblocking(true)` + 50 ms 轮询 + 15 s 截止，以便停止标志生效；或先 `set_nonblocking(false)` 并依赖 15 s 超时（`stop()` 最多等 15 s，不符合「250 ms 内退出」的约束）。采用轮询实现。

- [ ] **Step 4: 测试 + 提交**

```bash
cargo test -p comtool-servers
git add comtool-rs/crates/comtool-servers
git commit -m "feat(rust): comtool-servers FTP（被动模式/匿名登录/LIST/RETR/STOR/路径守卫）"
```

---

### Task 5: HTTP 服务器（TDD）

**Files:**
- Create: `comtool-rs/crates/comtool-servers/src/http.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`（`pub mod http; pub use http::HttpFileServer;`）

**Interfaces:**

```rust
pub struct HttpConfig {
    pub port: u16,
    pub root: PathBuf,
    pub allow_directory_listing: bool,
}
impl HttpFileServer { pub fn new(cfg: HttpConfig, logs: LogQueue) -> Self; }
impl ServerHost for HttpFileServer { /* name() = "HTTP server" */ }
```

**语义（对齐 `HttpFileServer.cs`）：**
- 原始 `TcpListener`，不引入 HTTP 库；每连接一线程；`start()` 日志 `Starting HTTP server, please wait...` / `HTTP server started`；`stop()` 日志 `Stopping HTTP server, please wait...` / `HTTP server stopped`。
- 读请求行：最多 8192 字节，10 s 超时，按 `\r\n` 截断；只解析 `METHOD TARGET`；方法大小写不敏感，仅 `GET`/`HEAD`，其他 → `405 Method Not Allowed`，主体 `Method not allowed`，日志 `{method} {target} 405`。
- 响应头顺序固定：`HTTP/1.1 {code} {reason}\r\n`、`Content-Type: …`、`Content-Length: …`、`Connection: close\r\n`、可选 `Location: …\r\n`、空行；`HEAD` 不发主体；无 `Server`/`Date` 头。
- 目标处理：截掉 `?…`；百分号解码（`%XX`，非法序列 → 400）；含 NUL → 400；`join_under_root(StripLeadingSlash)`；结果不在 root 内 → 403；`/../secret` 与 `/%2e%2e/secret` 都必须 403。
- 目录：无尾斜杠 → `301 Moved Permanently`，`Location: {target}/`，空主体，日志 301；列出开关关 → `403 Forbidden`，主体 `403 Forbidden`；开 → 200 `text/html; charset=utf-8`，HTML 见下。
- 文件不存在 → `404 Not Found`；读失败 → `500 Internal Server Error`；成功 → 200 + MIME，日志 `{method} {target} 200`。
- MIME 表（扩展名不区分大小写，逐项抄 `HttpFileServer.cs:15-41`）：

```text
.html .htm            text/html; charset=utf-8
.css                  text/css; charset=utf-8
.js                   application/javascript; charset=utf-8
.json                 application/json; charset=utf-8
.txt .log .md         text/plain; charset=utf-8
.csv                  text/csv; charset=utf-8
.xml                  application/xml; charset=utf-8
.png                  image/png
.jpg .jpeg            image/jpeg
.gif                  image/gif
.svg                  image/svg+xml
.ico                  image/x-icon
.pdf                  application/pdf
.zip                  application/zip
.gz                   application/gzip
.7z                   application/x-7z-compressed
.bin .hex .elf        application/octet-stream
其他                   application/octet-stream
```
- 目录列表 HTML（逐字符对齐 C#）：

```html
<!DOCTYPE html><html><head><meta charset="utf-8"><title>Index of {urlPath}</title></head><body><h1>Index of {urlPath}</h1><hr><ul>
[<li><a href="../">../</a></li>]            // urlPath != "/" 时
<li><a href="{escaped}/">{name}/</a></li>    // 目录，名字不区分大小写排序
<li><a href="{escaped}">{name}</a></li>      // 文件，名字不区分大小写排序
</ul><hr></body></html>
```

  `{urlPath}` 与 `{name}` 做 HTML 转义（`& < > " '`），`href` 用百分号编码（RFC 3986 unreserved 不编码）。
- 整个文件读入内存后发送；不支持 Range、keep-alive、gzip、上传。

- [ ] **Step 1: 写失败测试**（`http.rs` 内 `#[cfg(test)] mod tests`）

辅助：`get(port, path) -> (status_line, headers, body)` 用 `TcpStream` 手写请求 `GET {path} HTTP/1.1\r\nHost: x\r\n\r\n`，读到 EOF。

必测用例：
1. `serves_file_with_content_type`：`hello.txt` 内容 `hello` → 200、`text/plain`、body `hello`。
2. `directory_listing_enabled_and_disabled`：开 → 200 且 body 含 `hello.txt`；关 → 403。
3. `directory_without_slash_redirects`：`/sub` → 301、`Location: /sub/`。
4. `traversal_rejected`：`/../secret.txt` 与 `/%2e%2e/secret.txt` → 403，body 不含 secret 内容。
5. `missing_file_404`、`unknown_mime_octet_stream`、`post_405`。
6. `head_has_headers_no_body`：`Content-Length: 5`，body 为空。
7. `listing_dirs_before_files_and_parent_link`。
8. `stop_closes_listener`；`busy_port_returns_error`。

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-servers http
```

- [ ] **Step 3: 实现**

请求行超时用 `set_read_timeout(10s)`；连接线程不 join（与 C# 一致），但检查停止标志后再写响应。

- [ ] **Step 4: 测试 + 提交**

```bash
cargo test -p comtool-servers
git add comtool-rs/crates/comtool-servers
git commit -m "feat(rust): comtool-servers HTTP（GET/HEAD、目录列表、301/403/404/405/500、MIME 表）"
```

---

### Task 6: 应用侧服务器宿主状态机（headless 可测）

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/servers_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`（`pub mod servers_ui;`）
- Create: `comtool-rs/crates/comtool-app/tests/servers_ui.rs`

**Interfaces:**

```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ServerKind { Tftp, Ftp, Http, Ssh, Telnet, Nfs, Vnc, Cron, Iperf }
impl ServerKind {
    pub const ALL: [ServerKind; 9];
    pub fn label(self) -> &'static str;          // 中文行名，见 Global Constraints
    pub fn panel_title(self) -> &'static str;    // "TFTP 服务器设置" 等
    pub fn is_implemented(self) -> bool;         // 仅 Tftp/Ftp/Http
    pub fn engine_name(self) -> &'static str;    // "TFTP server" 等
    pub fn placeholder_message(self) -> Option<&'static str>; // 见下
}

/// 根目录解析（C# ServersManagementViewModel.ResolveRoot）：
/// configured.trim() 非空 → 用它；空且 Ssh → 用户主目录；其余 → 文档目录。
pub fn resolve_root(kind: ServerKind, configured: &str) -> std::path::PathBuf;
pub fn ftp_default_username() -> String;   // USERNAME（Windows）/ USER，空则 ""

pub struct ServerRowState {
    pub kind: ServerKind,
    pub lines: std::collections::VecDeque<String>,  // 已加时间戳，≤500
    pub deadline: Option<std::time::Instant>,
    pub last_error: Option<String>,
    pub running: bool,
    // 私有：host Option<Box<dyn ServerHost>>, logs LogQueue
}

pub struct ServerManager {
    pub rows: Vec<ServerRowState>,
    // 私有：瞬时/时钟注入点
}
impl ServerManager {
    pub fn new() -> Self;                                  // 9 行，按 ALL 顺序
    pub fn row(&self, kind: ServerKind) -> &ServerRowState;
    pub fn start(&mut self, kind: ServerKind, cfg: &AppConfig) -> bool;
    pub fn stop(&mut self, kind: ServerKind);
    pub fn stop_all(&mut self);
    pub fn tick(&mut self, now: Instant);                   // 运行时限到点停止
    pub fn pump_logs(&mut self);                           // 引擎日志加时间戳入行，500 行截断
    pub fn countdown(&self, kind: ServerKind, now: Instant) -> Option<u64>;
    pub fn clear_log(&mut self, kind: ServerKind);
    pub fn any_running(&self) -> bool;
}
pub fn format_log_line(now: SystemTime, line: &str) -> String; // "[HH:mm:ss] line"
```

**语义细则：**
- `start`：若已运行直接返回 true；`resolve_root`；`!root.is_dir()` → 行日志 `根目录不存在：{root}`，返回 false；按 kind 构造引擎（TFTP/FTP/HTTP），`start()` 失败 → 行日志 `{err}`（原始错误文本，对应 C# `ex.Message`），返回 false；成功 → `deadline = enable_runtime_limit.then(runtime_seconds)`，`running = true`。
- `tick`：对每个运行中且 `deadline <= now` 的行调用 `stop`，写 `服务器运行时间到，服务器已停止`。
- `pump_logs`：把每个引擎 `LogQueue` 的待处理行加 `format_log_line(SystemTime::now(), …)` 后 push；总行数 > 500 时 `pop_front`。`engine` 的 start/stop 文本由引擎自己写，manager 不重复。
- `countdown`：`deadline` 存在时返回 `ceil(剩余秒数)`（向上取整，最小 0）；否则 `None`。
- 未实现的行（SSH/Telnet/NFS/VNC/Cron/Iperf）：`start` 写一行占位文案并返回 false。文案按 C# 对齐：NFS/VNC 用 C# 原文——
  - `NFS 服务器暂未实现：真实 NFS 服务需要系统级组件（portmapper/mountd/NFSd），本版本仅预留界面`
  - `VNC 服务器暂未实现：需要 RFB 协议与虚拟画面，本版本仅预留界面`
  
  SSH/Telnet/Cron/Iperf 在 C# 有真实引擎、本 WP 未实现，统一写 `暂未实现（M3）`。以上由 `ServerKind::placeholder_message() -> Option<&'static str>` 提供（Tftp/Ftp/Http 返回 `None`）。
- `format_log_line`：Windows 用 `GetLocalTime`（`extern "system"` 声明，`SYSTEMTIME` 结构体），非 Windows 用 UTC（`UNIX_EPOCH` 秒数 `% 86400` 换算），格式 `[{HH:02}:{MM:02}:{SS:02}] {line}`；无 chrono 依赖。
- `ServerRowState` 的 `Drop` 不停止服务器（manager 在 `stop_all`/`Drop for ServerManager` 中统一停）。

- [ ] **Step 1: 写失败测试** `comtool-app/tests/servers_ui.rs`

用 `comtool_core::config::AppConfig` 默认值改 `servers.http.port = 0`、`root_directory = temp_dir`；仅启动 HTTP（避免固定端口冲突）：

1. `start_http_port_zero_reports_running`：`manager.start(Http, &cfg)` 为 true；`pump_logs` 后行内含 `HTTP server started`；`manager.row(Http).running`。
2. `missing_root_is_logged_and_not_started`：root 指向不存在的路径 → start false；日志含 `根目录不存在：`。
3. `stop_writes_stopped_line`：start → stop → pump → 含 `HTTP server stopped`。
4. `log_cap_is_500`：直接向 `row.lines` 推 600 条？字段公开，可测；但 500 截断在 `pump_logs` 内。改为向引擎 LogQueue 推 600 条不便访问；测试改用 `ServerRowState::push_line` 辅助（private → pub(crate) 不可跨 crate 测试）。**调整**：测试放在 `servers_ui.rs` 内 `#[cfg(test)] mod tests`（可访问私有），验证 `push_line` 后长度 500、首条为第 101 条。集成测试文件只覆盖 1–3。
5. `runtime_limit_stops_server`（单元测试内）：start 后手动把 `deadline` 设为 `now`，`tick(now+1s)` → 停止且日志含 `服务器运行时间到，服务器已停止`。
6. `countdown_formats_ceil_seconds`：deadline = now+1.2s → `Some(2)`。
7. `unimplemented_kinds_log_placeholder`：`start(Nfs, &cfg)` false，日志含 `NFS 服务器暂未实现`；`start(Ssh, &cfg)` false，日志含 `暂未实现（M3）`。

- [ ] **Step 2: 运行确认失败**

```bash
cargo test -p comtool-app --test servers_ui
```

- [ ] **Step 3: 实现**

- [ ] **Step 4: 测试 + 提交**

```bash
cargo test -p comtool-app --test servers_ui
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): 服务器宿主状态机（根目录解析/启动停止/日志/运行时限）"
```

---

### Task 7: Servers management 窗口 + 侧栏工具入口

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/servers_view.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`（`pub mod servers_view;`）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（字段 + `ui()` 调用 + 调试钩子）
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`（40 px 侧栏轨：会话 / 工具）
- Modify: `comtool-rs/crates/comtool-app/Cargo.toml`（Windows 目标新增 `rfd`）
- Modify: `comtool-rs/LICENSES.md`（登记 rfd 0.18 / MIT）

**Interfaces:**
- `ComtoolApp` 新增字段：

```rust
pub servers_open: bool,
pub servers_selected: crate::servers_ui::ServerKind,
pub servers: crate::servers_ui::ServerManager,
pub sidebar_tab: crate::sidebar::SidebarTab,   // Sessions | Tools
```

- `sidebar.rs` 新增：

```rust
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab { Sessions, Tools }
```

- `servers_view.rs`：

```rust
pub fn draw_servers_window(app: &mut ComtoolApp, ctx: &egui::Context);
```

**窗口形态（用户已选：独立系统窗口）：**

```toml
# comtool-app/Cargo.toml
[target.'cfg(windows)'.dependencies]
rfd = { version = "0.18", default-features = false }
```

```rust
// servers_view.rs：每个主窗口帧调用；servers_open=false 时不再 show → 子窗口消失
pub fn draw_servers_window(app: &mut ComtoolApp, ctx: &egui::Context) {
    if !app.servers_open { return; }
    let id = egui::ViewportId::from_hash_of("comtool_servers");
    let builder = egui::ViewportBuilder::default()
        .with_title("Servers management")
        .with_inner_size([740.0, 472.0])
        .with_min_inner_size([740.0, 472.0])
        .with_resizable(true);
    ctx.show_viewport_immediate(id, builder, |ctx, _class| {
        if ctx.input(|i| i.viewport().close_requested()) {
            app.servers_open = false;
            app.save_servers_config();     // 关窗保存（C# 同）
            return;
        }
        egui::CentralPanel::default().show(ctx, |ui| { draw_body(app, ui); });
    });
}
```

- 使用 `show_viewport_immediate`（eframe 桌面端 `embed_viewports=false`，glow 后端会创建真正的顶层窗口；若运行时报无多窗口能力，函数会自动退化为内嵌 Window，UI 仍可用）。**T8 必须截图确认是独立顶层窗口**。
- 标题 `Servers management`；初始 740×472，最小同尺寸，可缩放；关闭（标题栏 ✕）只置 `servers_open=false` 并保存配置，停止逻辑不触发。
- 文件夹选择：`pick_folder(title, current) -> Option<PathBuf>`。Windows 下调用 `rfd::FileDialog::new().set_title(title).set_directory(current).pick_folder()`（阻塞式原生对话框）；非 Windows 返回 `None`，按钮禁用。`根目录` 行右侧加 `浏览…` 按钮，三个面板的标题分别为 `选择 TFTP 服务器根目录` / `选择 FTP 服务器根目录` / `选择 HTTP 服务器根目录`（与 C# 一致）。
- 左侧 9 行（顺序固定 `ServerKind::ALL`）：行名 + `▶`（未运行可点）、`■`（运行中可点）、`⚙`（选中该行），右侧倒计时 `(N)`；选中行高亮。
- 右侧：未选中时 `欢迎使用` / `COMTool 网络服务器`；选中后按类型：
  - **TFTP**：标题 `TFTP 服务器设置`；`根目录` 文本框；`下载成功后显示信息` 复选框；`上传成功后显示信息`；`监听端口` DragValue 1–65535；`服务器运行时间` DragValue 1–86400 + `秒`；`服务器输出` + 日志。
  - **FTP**：标题 `FTP 服务器设置`；`根目录`；`用户`；`密码`（普通文本框，非掩码，同 C#）；`端口`；`允许匿名连接`；`使用 UTF-8 字节集`；`在接受任何传入的连接前提示我`；`服务器运行时间` + `秒`；`服务器输出` + 日志。
  - **HTTP**：标题 `HTTP 服务器设置`；`根目录`；`允许用户列出文件夹内容`；`监听端口`；`服务器运行时间` + `秒`；`服务器输出` + 日志。
  - 其余 6 行：标题用 C# 原文（`SSH/SFTP 服务器设置`、`Telnet 服务器设置`、`NFS 服务器设置 (实验性)`、`VNC 服务器设置`、`Cron 服务器设置`、`IPERF 服务器设置`），正文一行 `暂未实现（M3）`（NFS/VNC 启动时日志用 C# 原文长句），底部日志区可显示占位启动日志。
- 底部 `确定` 按钮（绿色勾可选）关闭窗口；关闭前保存配置。
- 日志区：`egui::ScrollArea` + 等宽 11 px，自动滚到底部（`stick_to_bottom(true)`）；无列头。
- 编辑即写回 `app.cfg.servers.*`（内存）；`确定`/关窗与「启动成功」时 `app.cfg.save(&app.cfg_path)`（失败写一行日志，不 panic）。
- FTP 面板首次打开且 `username` 为空时，用 `ftp_default_username()` 填充内存值（C# 构造 VM 时同语义）。
- 启动/停止后保持窗口打开；主窗口与子窗口运行中每 1 s 重绘（`ctx.request_repaint_after(Duration::from_secs(1))`），并调用 `servers.pump_logs()` / `servers.tick(now)`；应用退出（`Drop for ComtoolApp` 或 `eframe::App::on_exit`）调用 `servers.stop_all()`。
- 调试钩子（T8 截图用，首帧生效）：`COMTOOL_RS_DEMO_SERVERS=1` 打开窗口；`=tftp|ftp|http|ssh|…` 打开并选中对应行；`COMTOOL_RS_DEMO_SERVERS_START=tftp,ftp,http` 在窗口打开后启动列出的服务器（每项只启动一次）。

**侧栏入口：**
- 侧栏最左加 40 px 宽的竖向轨道（`egui::Panel::left` 内先画一列按钮，宽 40）：
  - `☰` 会话（选中态高亮），提示 `会话（保存的会话列表）`；
  - `⚙` 工具，提示 `工具（网络服务器/扫描仪）`。
- `SidebarTab::Tools` 时，右列显示标题 `工具` 与按钮 `网络服务器`；点击置 `servers_open=true` 并保持工具页。其余会话列表内容仅在 `Sessions` 显示。
- 文案 `网络服务器` 与 C# `ToolDescriptor` 一致；图标用文本字符替代 FontAwesome（已知偏离）。

- [ ] **Step 1: 先接骨架（不写 UI 细节）**

在 `app.rs` 的 `ui()` 顶部（tab 条之前）加：

```rust
let now = std::time::Instant::now();
self.servers.pump_logs();
self.servers.tick(now);
```

在中央面板之后调用 `crate::servers_view::draw_servers_window(self, &ctx);`，先用 `show_viewport_immediate` 实现空窗口 + 标题栏关闭，保证可编译；`cargo check` 后立即在 VM 上跑一次构建，确认 rfd 依赖可解析、独立窗口能创建（早发现平台问题）。

- [ ] **Step 2: 编译**

```bash
cargo check -p comtool-app
```

Expected: 无错误。

- [ ] **Step 3: 实现行列表 / 三个面板 / 日志 / 确定按钮 / 侧栏轨道**

- [ ] **Step 4: 本地回归**

```bash
cargo test --workspace
```

Expected: 全绿（含既有 19 组 + 新增）。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): Servers management 窗口（9 行/启停/配置/输出/倒计时）与侧栏工具入口"
```

---

### Task 8: VM 构建 + 端到端验证 + 截图 + 回填

**Files:**
- Create: `comtool-rs/deploy/capture-servers.ps1`（纯 ASCII + CRLF）
- Create: `/tmp/opencode/run-servers-verify.py`（不入库，沿用 paramiko + schtasks 模式）
- Modify: `docs/superpowers/plans/2026-11-30-comtool-rust-m2-wp2.md`（回填〔实际〕）

**验证内容（全部在 VM 本机回环，规避防火墙/端口占用）：**
1. 在 VM 上跑 `cargo test -p comtool-servers` 与 `cargo test -p comtool-core --test server_settings`（Windows 语义：路径守卫大小写、反斜杠、FTP/FTP/HTTP 端口绑定）。
2. 临时配置目录 `D:\Users\zhangrui\srvcfg`（`COMTOOL_AVALONIA_CONFIG_DIR` 指向它），`config.json` 设：HTTP 端口 18080、FTP 2121、TFTP 16969，根目录 `D:\Users\zhangrui\srvroot`（内含 `hello.txt` = `hello from rust server`、子目录 `sub\a.txt`）；`enableRuntimeLimit=false`（避免 1 小时后自停）。
3. 启动 `comtool-app.exe`（env：`COMTOOL_RS_DEMO_SERVERS=http`、`COMTOOL_RS_DEMO_SERVERS_START=http,ftp,tftp`），等 3 s。
4. PowerShell 验证：
   - HTTP：`Invoke-WebRequest http://127.0.0.1:18080/hello.txt` 内容等于文件；`/` 返回 200 且含 `sub`；`/../secret` 返回 403。
   - FTP：`System.Net.FtpWebRequest` 匿名登录（`ftp://127.0.0.1:2121/hello.txt`）取回内容；`ListDirectory` 含 `sub`。
   - TFTP：脚本内联 UDP 客户端（RRQ `hello.txt`、收块、写临时文件、比对），并做 WRQ 上传 `up.txt` 后比对磁盘。
5. 截图：`EnumWindows` 按 pid 找到标题 `Servers management` 的独立窗口（子 viewport），`SetWindowPos` 到固定位置后选中 HTTP 行（运行中、日志有 `GET /hello.txt 200`）与 TFTP 行各一张，拉回 `/tmp/opencode/vm-rust-artifacts/win-servers-*.png`；同时截一张主窗口 + 子窗口同屏图，证明是独立顶层窗口。
6. 关闭应用后检查临时 `config.json`：端口/根目录为保存值；再恢复 VM 原 `config.json`（脚本开始前快照，结束后比对 sha256 还原）。**注意**：临时配置目录与真实配置目录分离，不动用户真实 `%APPDATA%` 配置。

**截图链路（沿用已验证做法）：**
- dev 机 `xfreerdp` 连 VM 会话 1（保持连接，否则 framebuffer 不渲染、截图全黑）；schtasks **不带 `/RU /RP`** 执行 `capture-servers.ps1`；脚本 `SetWindowPos` 到 1024×640、合成点击选行/截图。
- 若端口被占用（如 80/21/69 的系统服务），一律用临时配置里的高位端口，不改系统服务。

- [ ] **Step 1: 本地全量测试**

```bash
cd comtool-rs && export PATH="$HOME/.cargo/bin:$PATH" && cargo test --workspace
```

Expected: 全绿。

- [ ] **Step 2: VM 构建**

```bash
cd /tmp/opencode/COMTool && python3 tools/vm-rust-deploy.py source && python3 tools/vm-rust-deploy.py build
```

Expected: `BUILD FAILED` 不出现；`deployed: … bytes`。

- [ ] **Step 3: VM 测试**

```bash
python3 tools/vm-rust-deploy.py selftest
```

（若 deploy 脚本无「跑 cargo test」步骤，手工 SSH 执行 `cd D:\Users\zhangrui\comtool-rs && cargo test -p comtool-servers -p comtool-core --test server_settings`，日志落盘后拉回。）

- [ ] **Step 4: 端到端 + 截图**

执行 `run-servers-verify.py`；产出：HTTP/FTP/TFTP 三项通过日志、两张窗口截图、config 还原校验。

- [ ] **Step 5: 回填本 plan 并提交**

在对应 Step 后加〔实际〕：构建耗时、测试通过数、三项协议验证结果、截图文件名、发现的问题与修复、已知偏离（最终清单见文末「实施回填」）。

```bash
git add docs/superpowers/plans/2026-11-30-comtool-rust-m2-wp2.md
git commit -m "docs(rust): M2-WP2 实施回填（TFTP/FTP/HTTP 验证结果与已知偏离）"
git push origin feature/rust-port
```

---

## 已知偏离（本 WP 结束时需在回填中重申）

1. 侧栏轨道图标用 `≡`/`⚙` 文本（无 FontAwesome），C# 用字体图标；Macros 与 SSH 浏览器轨道项未实现（M4 / WP5）。
2. 9 行中 SSH/Telnet/NFS/VNC/Cron/Iperf 为占位：可选中、可看到 C# 面板标题，启动写占位日志（SSH/Telnet/Cron/Iperf 为 `暂未实现（M3）`，NFS/VNC 为 C# 原文长句）；C# v0.01 这 6 行有真实引擎（NFS/VNC 为占位）。M3 补齐。
3. 非 Windows 平台日志时间戳为 UTC；Windows（交付目标）为本地时间；非 Windows 平台 `浏览…` 按钮点击后提示不可用（rfd 仅 Windows 目标引入）。
4. FTP `useUtf8`、`promptOnConnect` 与 C# 引擎一样只持久化、不消费；FTP 列表固定 ASCII（同 C#）。
5. FTP `STOR` 在父目录不存在时直接回 `550 Path not allowed.`；C# 是先建立数据连接再写失败。客户端可见结果均为失败，未纳入测试。
6. 应用启动仍默认建一个「终端 1」tab（M1 遗留，WP3 处理）。

## 执行顺序与依赖

- Task 1 独立；Task 2 依赖 Task 1（app 依赖 servers 前需 workspace 成员）；Task 3/4/5 依赖 Task 2，可并行（不同文件）；Task 6 依赖 3/4/5；Task 7 依赖 6；Task 8 依赖 7。
- 每个 Task 结束提交一次；T8 推送前跑 `cargo test --workspace` 与 VM 构建。

## 实施回填（2026-12-01）

### 提交

| 提交 | 内容 |
|---|---|
| `afbe289` | Task 1：`comtool-core` 显式建模 `servers.{http,tftp,ftp}`，未知段/未知键原样保留 |
| `3914657` | Task 2：新建 `comtool-servers`（`ServerHost`/`LogQueue`/`pathguard`） |
| `d3ec30a` | Task 3：TFTP（RRQ/WRQ、512 字节块、1 s 超时重传 3 次、0 字节收尾块） |
| `89e53d7` | Task 4：FTP（匿名登录、PASV、LIST/NLST/RETR/STOR/SIZE/MKD/RMD/DELE） |
| `5dc4964` | Task 5：HTTP（GET/HEAD、目录列表、301/403/404/405/500、MIME、百分号解码） |
| `33fd707` | Task 6：`servers_ui.rs` 宿主状态机与集成测试 |
| `f352a0e` | Task 7：`Servers management` 窗口、三面板、倒计时、日志，侧栏工具入口 |
| `177e593` | 修复：测试二进制显式链接 `crypt32`；TFTP 端口释放重试 |
| `31083db` | 修复：侧栏图标字形；截图脚本置顶独立窗口 |

### Task 1–7 实测

- `cargo test --workspace`（Linux）：全绿；`comtool-servers` 32 个测试（TFTP 8、FTP 9、HTTP 9、路径守卫 6）。
- VM（Windows Server 2019）`cargo test --release -p comtool-servers`：32 passed；`-p comtool-core --test server_settings`：4 passed；`-p comtool-app --lib servers_ui`：4 passed；`--test servers_ui`：3 passed。
- VM 构建：`cargo build --release` 1 分 37 秒，exe 21,550,080 字节，部署到 `C:\Users\zhangrui\COMTool-Rust\`。

### Task 8 实测

临时配置目录 `D:\Users\zhangrui\srvcfg`，根目录 `D:\Users\zhangrui\srvroot`（`hello.txt`、`sub\a.txt`、`secret.txt`），端口 HTTP 18080 / FTP 2121 / TFTP 16969，运行时限关闭。应用以 `COMTOOL_RS_DEMO_SERVERS=http`、`COMTOOL_RS_DEMO_SERVERS_START=http,ftp,tftp` 启动。

回环检查 20 项全部通过（脚本 `verify-servers.ps1`，日志 `D:\Users\zhangrui\srv-verify.log`）：

- HTTP 12 项：`/hello.txt` 200 且正文与 Content-Type 正确；`/` 200 且列出 `sub` 与 `hello.txt`；`/sub` 301；`/../secret.txt` 403 且正文不含文件内容；`/%2e%2e/secret.txt` 403；`/nope.txt` 404。
- FTP 3 项：匿名下载 `hello.txt` 内容一致；`LIST` 含 `sub` 与 `hello.txt`。
- TFTP 5 项：RRQ 下载字节一致；WRQ 上传 `up.txt` 后磁盘内容一致（含块 0/块 1 ACK）。

配置写回：关闭窗口保存后 `srvcfg\config.json` 中三个端口与根目录均为设定值。真实 C# 配置 `%APPDATA%\COMTool-Avalonia\config.json` 全程未被改写（操作前后 SHA-256 均为 `77F3D7757AD41E3039A1FA648E3E0DF6DD1C3D3B4F14854B408C1C83517F22A6`，备份文件未启用还原）。

截图（`/tmp/opencode/vm-rust-artifacts/`，1024×768 全屏）：

- `win-servers-http.png`：主窗口与 `Servers management` 子窗口同屏；子窗口带自己的标题栏与最小化/最大化/关闭按钮，HTTP 行选中，输出为 `GET /hello.txt 200`、`GET / 200`、`GET /sub 301`、`GET /../secret.txt 403`、`GET /%2e%2e/secret.txt 403`、`GET /nope.txt 404`。
- `win-servers-tftp.png`：TFTP 行选中，输出为 `TFTP server started`、`Download: hello.txt (22 bytes)`、`Upload: up.txt (21 bytes)`。

独立顶层窗口的判定：`EnumWindows` 按进程 ID 与标题 `Servers management` 能找到独立 HWND，`GetWindowRect`/`SetWindowPos` 可单独移动，截图可见独立标题栏。`show_viewport_immediate` 不可用时退化为内嵌面板的代码路径保留，未在本次验证中触发。

### 发现的问题与修复

1. egui 0.37 没有 `SelectableLabel`：改用 `egui::Button::selected(bool)`。
2. `comtool-core` 测试二进制未链接 `crypt32`（库构建时由其他依赖间接引入，测试构建没有）：`extern` 块加 `#[link(name = "crypt32")]`。
3. Windows 上关闭 TFTP UDP 端点后端口释放有延迟，`stop_releases_port` 偶发 10048：断言前重试绑定最多 1 s。
4. `☰`（U+2630）在默认字体下渲染为缺字方框：改用 `≡`（U+2261，Hack/Ubuntu 均覆盖）。
5. 首次截图子窗口被主窗口遮挡：`SetWindowPos` 去掉 `SWP_NOZORDER`，并先 `SetForegroundWindow`。
6. 验证脚本用 `TcpClient` 读 HTTP 响应时，服务器直接关闭套接字导致 `IOException`：脚本按流结束处理（服务器行为不变）。

### 已知偏离（收尾确认）

- 侧栏轨道图标为文本 `≡`/`⚙`，非 FontAwesome。
- 9 行中 SSH/Telnet/NFS/VNC/Cron/Iperf 为占位，启动写 `暂未实现（M3）`（NFS/VNC 为 C# 原文长句）；M3 补齐。
- FTP `useUtf8`/`promptOnConnect` 只持久化不消费；列表固定 ASCII（同 C#）。
- FTP `STOR` 在父目录不存在时直接回 `550 Path not allowed.`。
- 非 Windows 平台无系统文件夹选择（`浏览…` 提示不可用）。
- 应用启动仍默认建「终端 1」tab（WP3 处理）。
