# M3-WP7 SSH/SFTP 与 Telnet 服务端实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 `comtool-servers` 中实现 SSH/SFTP 服务端与 Telnet 回显服务端，接入服务器管理窗口的启动/停止/运行时限/日志链路，并与 C# `SshServerHost.cs`、`TelnetServer.cs` 行为对齐。

**Architecture:** 两个引擎都实现现有 `ServerHost` trait，由 `ServerManager` 统一管理。Telnet 用 `std::net::TcpListener` + 线程（与 TFTP/FTP/HTTP 同构）。SSH 用 russh 0.65 服务端 + `russh-sftp 4.0` 服务端：每个服务器实例在独立线程内跑 current-thread tokio runtime，启动时同步绑定端口以快速报错，停止时调用 `RunningServerHandle::shutdown` 并 join。SFTP 文件操作由本仓库实现的 `SftpFsServer` 完成，根目录外路径一律拒绝。

**Tech Stack:** Rust 2024 / russh 0.65（Apache-2.0）/ russh-sftp 4.0（MIT）/ tokio（已有）/ rand 0.10（MIT OR Apache-2.0）/ sha2 0.11（MIT OR Apache-2.0）/ base64（已有）。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m3-design.md`（§5.4、§5.5、§5.9）。C# 行为源：`avalonia/src/COMTool.Connections/Servers/SshServerHost.cs`、`TelnetServer.cs`、`avalonia/src/COMTool.App/ViewModels/Tools/ServersManagementViewModel.cs`、`avalonia/src/COMTool.App/Views/ServersManagementWindow.axaml`。

## Global Constraints

- 依赖仅限 MIT/Apache-2.0/BSD；本 WP 新增 `rand 0.10`、`sha2 0.11`，其余复用工作区已有依赖。
- 用户可见文案照 C# 原文（含英文说明、全角冒号与换行），见 Task 5。
- `config.json` 与 C# 双向兼容：`servers.ssh`、`servers.telnet` 显式建模后，未知键与其他段仍原样保留。
- SSH 只接受 password 认证；用户名与当前系统用户比较（忽略大小写），密码任意。不接受 shell/exec/pty，仅接受 `subsystem sftp`。
- SFTP 根目录：配置 `rootDirectory` 非空用配置值，空则当前用户主目录；根目录不存在时不启动并记录 `根目录不存在：{root}`。
- 主机密钥每次启动新生成 Ed25519；日志输出 `host key SHA256:{base64}`。
- 不碰 10.0.9.2；不启动/终止 VM 上的 C# 进程。
- 新增代码 `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- 中文注释；提交信息用 `feat(rust):` / `test(rust):` / `docs(rust):`。

## Review Focus

1. **SFTP 越界**：`..` 不得越过根；符号链接不得把读写带到根外（实现按字面路径拼接，不跟随链接目标；如系统允许，`lstat` 用 `symlink_metadata`）。
2. **认证语义**：错误用户名拒绝、正确用户名任意密码通过；公钥/none 认证不通过。
3. **仅 SFTP**：`shell`/`exec`/`pty-req` 必须拒绝并关闭通道，不能挂起客户端。
4. **停止及时**：`stop()` 后监听端口在 1 s 内释放；重复 `start()`/`stop()` 安全。
5. **日志不串行**：引擎只向 `LogQueue` 写不带时间戳的行，UI 统一加 `[HH:mm:ss] `。
6. **端口冲突**：SSH 同步绑定失败必须让 `start()` 返回错误，由 UI 写入行日志；不能后台线程静默失败。

---

### Task 1: `servers.ssh` / `servers.telnet` 配置显式建模

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`
- Modify: `comtool-rs/crates/comtool-core/tests/server_settings.rs`

**Interfaces:**
- Produces: `SshServerSettings { port: u16, root_directory: String, enable_runtime_limit: bool, runtime_seconds: u32, extra: HashMap<String, Value> }`；`TelnetServerSettings { port: u16, password: String, prompt_on_connect: bool, enable_runtime_limit: bool, runtime_seconds: u32, extra }`；`ServerSettings { http, tftp, ftp, ssh, telnet, extra }`。
- Defaults 对齐 C#：SSH port 22、`root_directory` 空、运行时限开、3600 s；Telnet port 23、密码空、`prompt_on_connect` true、运行时限开、3600 s。

- [ ] **Step 1: 写失败测试**

在 `server_settings.rs` 的 `defaults_match_csharp` 追加：

```rust
let s = comtool_core::config::SshServerSettings::default();
assert_eq!(s.port, 22);
assert_eq!(s.root_directory, "");
assert!(s.enable_runtime_limit);
assert_eq!(s.runtime_seconds, 3600);

let t = comtool_core::config::TelnetServerSettings::default();
assert_eq!(t.port, 23);
assert_eq!(t.password, "");
assert!(t.prompt_on_connect);
assert!(t.enable_runtime_limit);
assert_eq!(t.runtime_seconds, 3600);
```

把 `fixture_servers_are_typed` 的循环改为只检查未建模段：

```rust
assert_eq!(cfg.servers.ssh.port, 22);
assert_eq!(cfg.servers.ssh.root_directory, "");
assert_eq!(cfg.servers.telnet.port, 23);
for key in ["nfs", "vnc", "cron", "iperf"] {
    assert!(cfg.servers.extra.contains_key(key), "missing servers.{key}");
}
```

新增测试，验证未知键与 camelCase：

```rust
#[test]
fn ssh_telnet_typed_and_keep_unknown_keys() {
    let raw = r#"{
      "servers": {
        "ssh": {"port": 2222, "rootDirectory": "D:/share", "extraSsh": 1},
        "telnet": {"port": 2323, "password": "p", "promptOnConnect": false},
        "nfs": {"port": 2049}
      }
    }"#;
    let cfg: AppConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.servers.ssh.port, 2222);
    assert_eq!(cfg.servers.ssh.root_directory, "D:/share");
    assert!(cfg.servers.ssh.extra.contains_key("extraSsh"));
    assert_eq!(cfg.servers.telnet.port, 2323);
    assert!(!cfg.servers.telnet.prompt_on_connect);
    assert!(cfg.servers.extra.contains_key("nfs"));

    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains("\"rootDirectory\":\"D:/share\""));
    assert!(text.contains("extraSsh"));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
}
```

- [ ] **Step 2: 运行确认失败**

Run: `export PATH="$HOME/.cargo/bin:$PATH"; cargo test -p comtool-core --test server_settings`
Expected: 编译失败（`ssh`/`telnet` 字段不存在）。

- [ ] **Step 3: 实现**

仿照 `FtpServerSettings`：

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshServerSettings {
    #[serde(default = "def_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub root_directory: String,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}
```

`TelnetServerSettings` 用 `def_telnet_port`、`password`（空）、`prompt_on_connect`（true）。实现 `Default`。`ServerSettings` 追加 `#[serde(default)] pub ssh`、`pub telnet`。新增 `def_ssh_port() -> u16 { 22 }`、`def_telnet_port() -> u16 { 23 }`。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-core`
Expected: 全部通过。

```bash
git add comtool-rs/crates/comtool-core
git commit -m "feat(rust): 显式建模 SSH/Telnet 服务器配置（M3-WP7 T1）"
```

---

### Task 2: Telnet 回显服务端

**Files:**
- Create: `comtool-rs/crates/comtool-servers/src/telnet.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`

**Interfaces:**
- Produces: `TelnetConfig { port: u16 }`；`TelnetServer::new(cfg, logs: LogQueue) -> Self`；`TelnetServer` 实现 `ServerHost`；`TelnetLineBuffer::push(&mut self, chunk: &[u8]) -> Vec<String>`（供测试与服务端共用）。

- [ ] **Step 1: 写失败的解析测试**

在 `telnet.rs` 尾部：

```rust
#[cfg(test)]
mod tests {
    use super::TelnetLineBuffer;

    #[test]
    fn crlf_logs_once() {
        let mut b = TelnetLineBuffer::default();
        assert_eq!(b.push(b"hello\r\n"), vec!["hello".to_string()]);
        assert!(b.push(b"world\n").is_empty());
        assert_eq!(b.push(b"\r"), vec!["world".to_string()]);
    }

    #[test]
    fn skips_iac_and_option_byte() {
        let mut b = TelnetLineBuffer::default();
        assert_eq!(b.push(b"ab\xff\xfb\x01cd\n"), vec!["abcd".to_string()]);
    }

    #[test]
    fn control_bytes_clear_line_and_spaces_trim() {
        let mut b = TelnetLineBuffer::default();
        assert!(b.push(b"abc\x07def\n").is_empty());
        assert_eq!(b.push(b"tail   \r\n"), vec!["tail".to_string()]);
    }

    #[test]
    fn long_line_is_dropped() {
        let mut b = TelnetLineBuffer::default();
        let long = vec![b'a'; 201];
        assert!(b.push(&long).is_empty()); // 超过 200 清空
        assert!(b.push(b"\r\n").is_empty());
    }
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-servers telnet`
Expected: 编译失败（模块不存在）。

- [ ] **Step 3: 实现**

`lib.rs` 增加 `pub mod telnet;` 与 `pub use telnet::{TelnetConfig, TelnetServer};`。

实现要点：
- `start()`：`TcpListener::bind(("0.0.0.0", cfg.port))`，`set_nonblocking(true)`，记录实际端口；启动 accept 线程。
- accept 线程：`accept()`；`WouldBlock` 时 `sleep(50ms)` 并检查 `AtomicBool`；每个连接起独立线程。
- 连接线程：`set_read_timeout(Some(200ms))`；读到数据立即原样写回；`TelnetLineBuffer` 解析行并 `logs.push(line)`；超时/中断检查停止标志；退出时 `logs.push(format!("Client {remote} disconnected"))`。
- 日志（C# 原文）：启动 `Telnet server started on port {port}`；连接 `Client {remote} connected`；停止 `Telnet server stopped`。
- `stop()`：置停止标志、join accept 线程（客户端线程自行退出，不 join）；`Drop` 调 `stop()`。
- 解析规则逐字节对齐 C#：跳过 `0xFF` 及其后一个字节；`\r`/`\n` 时 `trim_end_matches(' ')`，非空则产出；可打印 ASCII（`0x20..=0x7E`）追加，超过 200 清空；其他字节清空。
- 配置中的 `password`、`prompt_on_connect` 仅界面项，引擎不校验（与 C# 注释一致）。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-servers`
Expected: 4 个新测试通过。

```bash
git add comtool-rs/crates/comtool-servers
git commit -m "feat(rust): Telnet 回显服务端（M3-WP7 T2）"
```

---

### Task 3: SSH 服务端宿主（认证、主机密钥、SFTP 路由）

**Files:**
- Modify: `comtool-rs/Cargo.toml`
- Modify: `comtool-rs/crates/comtool-servers/Cargo.toml`
- Create: `comtool-rs/crates/comtool-servers/src/ssh.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`

**Interfaces:**
- Produces: `SshConfig { port: u16, root: PathBuf }`；`SshServer::new(cfg, logs) -> Self`；`SshServer` 实现 `ServerHost`；`pub fn current_username() -> String`；`pub fn user_matches(expected: &str, supplied: &str) -> bool`；`pub fn fingerprint_base64(key: &russh::keys::PrivateKey) -> Result<String, ServerError>`。

- [ ] **Step 1: 写失败测试**

在 `ssh.rs` 尾部：

```rust
#[cfg(test)]
mod tests {
    use super::{fingerprint_base64, user_matches};
    use russh::keys::{Algorithm, PrivateKey};

    #[test]
    fn user_match_is_ascii_case_insensitive() {
        assert!(user_matches("ZhangRui", "zhangrui"));
        assert!(!user_matches("zhangrui", "root"));
        assert!(!user_matches("", ""));
    }

    #[test]
    fn fingerprint_is_sha256_base64() {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fp = fingerprint_base64(&key).unwrap();
        assert_eq!(fp.len(), 44, "SHA-256 的 Base64 固定 44 字符");
        assert!(fp.ends_with('='));
    }
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-servers ssh`
Expected: 编译失败。

- [ ] **Step 3: 添加依赖与实现**

工作区 `Cargo.toml` 追加：

```toml
rand = "0.10"
sha2 = "0.11"
```

`comtool-servers/Cargo.toml`：

```toml
rand = { workspace = true }
russh = { workspace = true }
russh-sftp = { workspace = true }
sha2 = { workspace = true }
base64 = { workspace = true }
tokio = { workspace = true }
```

`current_username()`：依次读 `USERNAME`、`USER`，去空白，空则返回空串。
`user_matches`：双方 `trim()` 后 `eq_ignore_ascii_case`，任一方为空返回 false。
`fingerprint_base64`：`key.public_key().to_bytes()` → `Sha256::digest` → `base64::engine::general_purpose::STANDARD.encode`。

服务器实现：
- `start()`：先 `std::net::TcpListener::bind(("0.0.0.0", cfg.port))`（同步失败即返回 `ServerError`），`set_nonblocking(true)`，取实际端口。
- 每次启动生成新 Ed25519 主机密钥；`russh::server::Config { keys: vec![key], methods: MethodSet::from(&[MethodKind::Password][..]), auth_rejection_time: 1s, ..Default::default() }`。
- 生成密钥后先写三条启动日志（C# 原文顺序）：
  `SSH/SFTP server started on port {port}`、
  `host key SHA256:{fingerprint}`、
  `connect e.g.: sftp -o StrictHostKeyChecking=no {user}@<ip> (any password)`。
- 线程内建 current-thread runtime，`TcpListener::from_std`，`run_on_socket` 拿 `RunningServerHandle`，经 `std::sync::mpsc` 回传给 `start()`；`start()` 等 handle（5 s 超时）后返回。线程随后 `running.await`，`Err` 时写一行错误。
- `stop()`：`handle.shutdown("server stopping".into())`，join 线程，写 `SSH/SFTP server stopped`；`Drop` 调 `stop()`。
- Handler：
  - `auth_password`：用户匹配返回 `Auth::Accept`，否则 `Auth::Reject { proceed_with_methods: Some(password set), partial_success: false }`；接受时日志 `client authenticated as '{user}'`。
  - `channel_open_session`：把 `Channel<Msg>` 存入 `HashMap<ChannelId, Channel<Msg>>`，`reply.accept().await`。
  - `subsystem_request`：`name == "sftp"` 时取出 channel，`session.channel_success(id)?`，`russh_sftp::server::run(channel.into_stream(), SftpFsServer::new(root))`，日志 `sftp session started`；其他名称 `session.channel_failure(id)?`。
  - `pty_request`、`shell_request`、`exec_request`：`session.channel_failure(id)?; session.close(id)?;`，日志 `session ended: unsupported request`（C# 由库拒绝并关闭通道）。
  - `channel_close`：移除 map 项；若该通道走过 sftp，日志 `sftp session ended`。
- `Server` trait 的 `new_client` 返回带 `root`、`user`、`logs`、通道表的 handler。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-servers`
Expected: 新增 2 个测试通过（本任务尚不能启动完整 SFTP，Task 4 补齐）。

```bash
git add comtool-rs/Cargo.toml comtool-rs/Cargo.lock comtool-rs/crates/comtool-servers
git commit -m "feat(rust): SSH 服务端宿主与认证/主机密钥（M3-WP7 T3）"
```

---

### Task 4: SFTP 文件系统处理器

**Files:**
- Create: `comtool-rs/crates/comtool-servers/src/sftp_fs.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-servers/src/ssh.rs`（`SftpFsServer::new(cfg.root.clone())`）

**Interfaces:**
- Produces: `SftpFsServer::new(root: PathBuf) -> Self`；实现 `russh_sftp::server::Handler`，`type Error = russh_sftp::server::StatusReply`。

- [ ] **Step 1: 写失败的单元测试**

在 `sftp_fs.rs` 的 `#[cfg(test)]` 中用临时目录直接调 Handler：

```rust
#[tokio::test]
async fn realpath_and_listing_are_rooted() {
    let dir = temp_dir();
    std::fs::write(dir.join("hello.txt"), b"hi").unwrap();
    let mut fs = SftpFsServer::new(dir.clone());

    let name = fs.realpath(1, ".".into()).await.unwrap();
    assert_eq!(name.files[0].filename, "/");

    let h = fs.opendir(2, "/".into()).await.unwrap();
    let listing = fs.readdir(3, h.handle).await.unwrap();
    assert!(listing.files.iter().any(|f| f.filename == "hello.txt"));
    assert!(fs.readdir(4, SftpHandle::from(&[0u8; 8])).await.is_err());
}

#[tokio::test]
async fn write_read_rename_remove() {
    let dir = temp_dir();
    let mut fs = SftpFsServer::new(dir.clone());
    let h = fs
        .open(1, "/a.txt".into(), OpenFlags::CREATE | OpenFlags::WRITE, FileAttributes::default())
        .await
        .unwrap();
    fs.write(2, h.handle.clone(), 0, b"hello".to_vec()).await.unwrap();
    fs.close(3, h.handle.clone()).await.unwrap();

    let read = fs
        .open(4, "/a.txt".into(), OpenFlags::READ, FileAttributes::default())
        .await
        .unwrap();
    let data = fs.read(5, read.handle.clone(), 0, 1024).await.unwrap();
    assert_eq!(data.data, b"hello");

    assert!(fs.read(6, read.handle, 100, 1024).await.is_err()); // EOF
    fs.rename(7, "/a.txt".into(), "/b.txt".into()).await.unwrap();
    assert!(dir.join("b.txt").exists());
    fs.remove(8, "/b.txt".into()).await.unwrap();
    assert!(!dir.join("b.txt").exists());
}

#[tokio::test]
async fn parent_segments_cannot_escape_root() {
    let dir = temp_dir();
    let mut fs = SftpFsServer::new(dir);
    let err = fs.realpath(1, "../../etc/passwd".into()).await.unwrap_err();
    assert_eq!(err.status_code, StatusCode::PermissionDenied);
    assert!(fs.realpath(2, "/ok/../x".into()).await.is_ok());
}

#[tokio::test]
async fn mkdir_rmdir_and_stat() {
    let dir = temp_dir();
    let mut fs = SftpFsServer::new(dir.clone());
    fs.mkdir(1, "/sub".into(), FileAttributes::default()).await.unwrap();
    let attrs = fs.stat(2, "/sub".into()).await.unwrap();
    assert!(attrs.attrs.is_dir());
    fs.rmdir(3, "/sub".into()).await.unwrap();
    assert!(!dir.join("sub").exists());
}
```

（`temp_dir()` 用 `AtomicUsize` 计数，`Drop` 清理，参照 `servers_ui.rs` 测试的 `TempDir`。）

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-servers sftp_fs`
Expected: 编译失败。

- [ ] **Step 3: 实现**

- 结构：`root: PathBuf`、`handles: HashMap<Vec<u8>, OpenHandle>`、`next_id: u64`；`OpenHandle::File(std::fs::File)`、`OpenHandle::Dir(Vec<File>)`。
- 句柄：8 字节大端 id，`SftpHandle::from(&bytes)`。
- `resolve(path)`：只按 `/` 分段；空段与 `.` 跳过；`..` 弹栈，栈空时返回 `StatusCode::PermissionDenied.with_message("path escapes sftp root")`；拼接 `root.join`。
- `virtual_path(path)`：同一套分词，返回 `/` 或 `/a/b`，用于 `realpath`。
- `realpath`：不要求存在，返回 `Name { id, files: vec![File::dummy(virtual_path)] }`。
- `stat`/`lstat`：`metadata`/`symlink_metadata` → `Attrs { id, attrs: FileAttributes::from(&meta) }`；IO 错误经 `status(e)` 映射（`NotFound→NoSuchFile`、`PermissionDenied→PermissionDenied`、其余 `Failure`，消息带 `e.to_string()`）。
- `open`：`let mut opts: std::fs::OpenOptions = pflags.into();` + `opts.open(path)`，插入句柄。
- `read`：seek 到 offset，`by_ref().take(len).read_to_end`；读到 0 字节返回 `Err(StatusCode::Eof.with_message("EOF"))`。
- `write`：seek 到 offset，`write_all`，返回 `Status{status_code: Ok, error_message:"Ok", language_tag:"en-US"}`。
- `close`：移除句柄；不存在也返回 Ok（幂等）。
- `opendir`：`read_dir` 收集 `File::new(name, FileAttributes::from(&meta))`，按文件名排序；跳过 `.`/`..`；存入 `OpenHandle::Dir`。
- `readdir`：取出 `Dir` 中全部剩余项一次返回；下一次对同一句柄返回 `Err(StatusCode::Eof)`；句柄不存在返回 Failure。
- `fstat`：`File::metadata` → `Attrs`。
- `setstat`/`fsetstat`：`size` 用 `OpenOptions::new().write(true).open(...).set_len(n)`；`permissions` 在 Unix 用 `PermissionsExt::from_mode`，Windows 用 `set_readonly(mode & 0o200 == 0)`；`mtime`/`atime` 接受但忽略；其余返回 Ok。
- `remove` → `remove_file`；`mkdir` → `create_dir`；`rmdir` → `remove_dir`（非空自然失败）；`rename`：目标存在且为文件时先删目标，再 `rename`。
- `readlink`/`symlink`/`extended`：`Err(StatusCode::OpUnsupported)`；`unimplemented()` 返回 `StatusCode::OpUnsupported`。
- `lib.rs` 增加 `mod sftp_fs;`（crate 内使用即可；如测试需要可见则 `pub mod`）。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-servers`
Expected: 4 个 SFTP 测试 + 既有测试全部通过。

```bash
git add comtool-rs/crates/comtool-servers
git commit -m "feat(rust): 根目录受限的 SFTP 文件系统处理器（M3-WP7 T4）"
```

---

### Task 5: 接入服务器管理窗口

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/servers_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/servers_view.rs`

**Interfaces:**
- Consumes: `TelnetServer`、`SshServer`、`current_username()`、`SshServerSettings`、`TelnetServerSettings`。
- Produces: `ServerKind::Ssh` / `Telnet` 可启动；两个设置面板。

- [ ] **Step 1: 写失败的状态机测试**

改 `unimplemented_kinds_log_placeholder`：把 SSH 换成 Cron：

```rust
assert!(!manager.start(ServerKind::Cron, &cfg));
assert!(manager.row(ServerKind::Cron).lines.front().unwrap().contains("暂未实现（M3）"));
```

新增：

```rust
#[test]
fn ssh_and_telnet_start_on_ephemeral_port() {
    let mut cfg = AppConfig::default();
    cfg.servers.ssh.port = 0;
    cfg.servers.telnet.port = 0;
    let mut manager = ServerManager::new();

    assert!(manager.start(ServerKind::Ssh, &cfg), "{:?}", manager.row(ServerKind::Ssh).lines);
    assert!(manager.row(ServerKind::Ssh).running);
    manager.stop(ServerKind::Ssh);
    assert!(!manager.row(ServerKind::Ssh).running);

    assert!(manager.start(ServerKind::Telnet, &cfg), "{:?}", manager.row(ServerKind::Telnet).lines);
    assert!(manager.row(ServerKind::Telnet).running);
    manager.pump_logs();
    assert!(manager.row(ServerKind::Telnet).lines.iter().any(|l| l.contains("Telnet server started")));
    manager.stop(ServerKind::Telnet);
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-app ssh_and_telnet_start`
Expected: 失败（仍写占位日志，start 返回 false）。

- [ ] **Step 3: 实现**

`servers_ui.rs`：
- 导入 `SshConfig, SshServer, TelnetConfig, TelnetServer`。
- `is_implemented` 改为 5 项（TFTP/FTP/HTTP/SSH/Telnet）。
- `placeholder_message` 中 SSH/Telnet 返回 `None`，Cron/Iperf 仍返回 `Some("暂未实现（M3）")`。
- `start()`：
  - 根目录分支增加 `ServerKind::Ssh => (cfg.servers.ssh.root_directory.as_str(), ...)`；`Telnet` 不需要根目录。把根目录检查改为 `matches!(kind, Tftp | Ftp | Http | Ssh)`；Telnet 不做 `is_dir` 检查。
  - host 分支：
    `ServerKind::Ssh => Box::new(SshServer::new(SshConfig { port: cfg.servers.ssh.port, root }, logs))`
    `ServerKind::Telnet => Box::new(TelnetServer::new(TelnetConfig { port: cfg.servers.telnet.port }, logs))`
- 导出 `pub use comtool_servers::ssh::current_username;` 或在 `servers_ui` 里 `pub fn ssh_default_user()` 转调，供面板文案使用。
- `engine_name` 已为 `SSH server`/`Telnet server`，不改。

`servers_view.rs`：
- `draw_panel` 的 match 增加 `ServerKind::Ssh => draw_ssh_settings(app, ui)`、`Telnet`。
- `draw_ssh_settings`：说明文字两行（首行含当前系统用户名）：

```rust
let user = crate::servers_ui::current_username();
ui.label(format!(
    "This is a simple SSH/SFTP server: you can only log on using your current Windows login (\"{user}\") and the associated password."
));
ui.label("如需完整的 Windows SSH 服务器，请下载 MobaSSH。");
ui.hyperlink_to("https://mobash.mobatek.net", "https://mobash.mobatek.net");
draw_port_row(ui, "监听端口", &mut settings.port);
draw_runtime_row(ui, &mut settings.enable_runtime_limit, &mut settings.runtime_seconds);
```

- `draw_telnet_settings`：说明 `这是一个简单的 Telnet 服务器。` + `- 远程用户只能登录当前的 COMTool 会话` + `- 没有可用的高级选项`；一行「监听端口 + 密码」；勾选 `在接受任何传入的连接前提示我`；运行时限行。
- SSH 面板不提供根目录输入（C# 同）。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-app && cargo clippy -p comtool-app --all-targets -- -D warnings`
Expected: 通过，无告警。

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): SSH/Telnet 服务器接入管理窗口（M3-WP7 T5）"
```

---

### Task 6: 端到端测试（russh 客户端 + Telnet TCP）

**Files:**
- Create: `comtool-rs/crates/comtool-servers/tests/ssh_sftp_server.rs`
- Create: `comtool-rs/crates/comtool-servers/tests/telnet_server.rs`

**Interfaces:**
- Consumes: `SshServer`、`TelnetServer`、`ServerHost`、`current_username`。

- [ ] **Step 1: 写失败的 SSH/SFTP 测试**

`ssh_sftp_server.rs`：

```rust
use std::sync::Arc;
use comtool_servers::ssh::{SshConfig, SshServer, current_username};
use comtool_servers::{LogQueue, ServerHost};
use russh::client;
use russh_sftp::client::SftpSession;

struct Client;
impl client::Handler for Client {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self, _key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> { Ok(true) }
}

#[tokio::test(flavor = "multi_thread")]
async fn ssh_sftp_roundtrip_and_auth_rules() {
    let dir = std::env::temp_dir().join(format!("comtool-ssh-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let logs = LogQueue::new();
    let mut server = SshServer::new(SshConfig { port: 0, root: dir.clone() }, logs.clone());
    server.start().unwrap();
    let port = server.port();

    let config = Arc::new(client::Config::default());
    let mut handle = client::connect(config, ("127.0.0.1", port), Client).await.unwrap();
    assert!(!handle.authenticate_password("definitely-wrong-user", "x").await.unwrap().success());
    assert!(handle.authenticate_password(current_username(), "anything").await.unwrap().success());

    let channel = handle.channel_open_session().await.unwrap();
    assert!(channel.request_subsystem(true, "sftp").await.unwrap());
    let sftp = SftpSession::new(channel.into_stream()).await.unwrap();

    assert_eq!(sftp.canonicalize(".").await.unwrap(), "/");
    sftp.write("/hello.txt", b"hello sftp").await.unwrap();
    assert_eq!(sftp.read("/hello.txt").await.unwrap(), b"hello sftp");
    sftp.create_dir("/sub").await.unwrap();
    let names: Vec<String> = sftp.read_dir("/").await.unwrap().map(|e| e.file_name()).collect();
    assert!(names.contains(&"hello.txt".to_string()));
    sftp.rename("/hello.txt", "/renamed.txt").await.unwrap();
    assert!(dir.join("renamed.txt").exists());
    sftp.remove_file("/renamed.txt").await.unwrap();
    sftp.remove_dir("/sub").await.unwrap();

    server.stop();
    assert!(!dir.join("renamed.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
```

- [ ] **Step 2: 写失败的 Telnet 测试**

`telnet_server.rs`：启动 `TelnetServer`（端口 0），`TcpStream::connect`，写 `hello\r\n`，读回相同字节；轮询 2 s 等 `logs.drain()` 出现 `hello`，并确认包含 `Client ` 与 `connected`；`stop()` 后再连接应失败。

- [ ] **Step 3: 运行确认失败**

Run: `cargo test -p comtool-servers --test ssh_sftp_server --test telnet_server`
Expected: 编译失败（接口未就绪）。

- [ ] **Step 4: 通过并提交**

Run: `cargo test -p comtool-servers`
Expected: 两个集成测试 + 单元测试全部通过；SSH 测试耗时 < 10 s。

```bash
git add comtool-rs/crates/comtool-servers/tests
git commit -m "test(rust): SSH/SFTP 与 Telnet 服务端端到端测试（M3-WP7 T6）"
```

---

### Task 7: VM 截图与外部客户端验收

**Files:**
- Create: `comtool-rs/deploy/capture-wp7.ps1`
- Modify: `tools/vm-rust-deploy.py`

**步骤：**
1. 复制 `capture-wp6.ps1` 的 `WinCap`/`CompositeShot`/`StartApp`/`StopApp` 骨架（保持纯 ASCII + CRLF）。
2. 配置目录 `wp7cfg`，写 `config.json`（仅 `{"version":3,"servers":{"ssh":{"port":2222},"telnet":{"port":23}}}`）；启动环境 `COMTOOL_AVALONIA_CONFIG_DIR`、`COMTOOL_RS_DEMO_SERVERS_START=ssh,telnet`、`COMTOOL_RS_DEMO_SERVERS=ssh`。
3. 等待主窗与服务器窗口（结构同 WP6 的多 viewport 判定），等待日志出现 `SSH/SFTP server started on port 2222`；截图 `wp7-ssh.png`（1920×1080）。
4. SSH 截图后不立即退出：写日志行 `WP7-SSH-READY`，轮询 `D:\Users\zhangrui\wp7-hold-done`（最多 180 s），再停止应用。
5. Telnet 阶段：启动环境 `..._START=telnet`、`..._SERVERS=telnet`；等待 `Telnet server started on port 23`；用 `System.Net.Sockets.TcpClient` 连 `127.0.0.1:23`，发送 `hello wp7\r\n`，等 1 s；截图 `wp7-telnet.png`。
6. 日志收尾写 `WP7-DONE`；失败路径写 `WP7-FAIL ...` 后仍写 `WP7-DONE`。
7. `tools/vm-rust-deploy.py` 增加 `wp7` 步骤：上传脚本→`schtasks /create /tn COMToolCaptureWp7 ... /ru zhangrui /it /f`→`/run`→轮询 `vm-wp7-log` 到 `WP7-SSH-READY`→本机 paramiko 连 `172.16.66.163:2222`（用户 `zhangrui`，任意密码）执行：`canonicalize('.')`、上传/读回 `wp7-sftp-test.txt`、列 home、删除→再用管理 SSH 写 `D:\Users\zhangrui\wp7-hold-done`→继续轮询到 `WP7-DONE`→拉取两张 PNG→`schtasks /delete /f`。

**验收判据：**
- `wp7-ssh.png` 可见 SSH 面板、端口 2222、运行时限、日志含 `host key SHA256:` 与 `sftp session started`。
- `wp7-telnet.png` 可见 Telnet 面板、端口 23、密码框、提示勾选、日志含 `Client 127.0.0.1 connected` 与 `hello wp7`。
- paramiko SFTP 上传/读回字节一致，home 为 `D:/Users/zhangrui` 或等价绝对路径。

- [ ] **Step 1: 实现脚本与步骤，提交**

```bash
git add comtool-rs/deploy/capture-wp7.ps1 tools/vm-rust-deploy.py
git commit -m "test(rust): WP7 服务器截图与外部客户端验收脚本（M3-WP7 T7）"
```

---

### Task 8: 本机/VM 执行、文档回填与推送

**Files:**
- Modify: `docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp7.md`（本文件）
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`

**步骤：**
1. 本机：`cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`，记录测试目标数与通过数。
2. 本机可选冒烟：`COMTOOL_RS_DEMO_SERVERS_START=ssh,telnet` 启动 `target/debug/comtool-app`（Xvfb `:99`），用 paramiko 连 `127.0.0.1:2222` 完成一次 SFTP 上传/读回；记录实际结果。
3. VM：release 构建（`cargo build --release -p comtool-app`）→ 部署 `comtool-app.exe` → `--selftest-smoke`、`--selftest-replay-raw4` → `python3 tools/vm-rust-deploy.py wp7`。
4. 记录：提交表、本机与 VM 测试数、exe 字节数、两张截图大小与 SHA-256、paramiko 结果、与 C# 同参对比的偏差（沿用偏离 2：不操作 10.0.9.2，改以独立客户端 + 源码行为核对）。
5. 回填本文件「实施回填」并勾选全部步骤；路线图 M3 的 SSH 服务器/Telnet 服务器两条验收线加完成备注（日期、客户端、截图）。
6. 提交并推送：

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp7.md docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md
git commit -m "docs(rust): M3-WP7 实施回填"
git push origin feature/rust-port
```

---

## 实施回填（待完成）

（执行完毕后填写提交表、测试数、截图与偏差。）
