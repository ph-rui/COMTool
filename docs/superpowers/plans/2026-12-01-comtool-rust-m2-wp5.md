# M2-WP5 SFTP 文件浏览器实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rust 版补齐 C# v0.01 的 SFTP 文件浏览器：SSH 会话侧栏可浏览远端目录、排序/过滤、上传/下载（含目录递归）、冲突处理、权限/属性、内建图片与文本查看器，行为与 C# `COMTool.Sftp` + `SftpPane` 对齐。

**Architecture:** 新建 `comtool-sftp` crate，放纯领域逻辑与传输引擎（路径、权限、冲突命名、分类、缓存路径、passwd 映射、`FileSystem` trait、本地实现、扫描/复制引擎），引擎用 `async-trait` 泛化，测试用内存文件系统。`comtool-conn::sftp` 负责协议：独立 SSH 连接 → `russh-sftp 4.0` 子系统 → 常驻 `sftp-io` 工作线程（tokio current-thread），UI 用标准 `mpsc` 收发命令/结果，传输也在该线程内跑引擎。`comtool-app` 新增侧栏轨道页 `SshBrowser` 与 `SftpPane` 状态机/渲染，查看器、属性、权限用 egui 独立 viewport（系统级子窗口）。

**Tech Stack:** Rust 2024 / `russh 0.65` / `russh-sftp 4.0`（Apache-2.0）/ `async-trait 0.1`（MIT OR Apache-2.0）/ `tokio`（`fs`、`io-util` 特性）/ `image 0.25`（增开 jpeg/gif/bmp/tiff/webp）/ egui 0.37 / `rfd 0.18`（Windows 文件对话框）。时间显示用平台调用（Unix `localtime_r`、Windows `FileTimeToLocalFileTime`），不引入日期库。

**Spec:** `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（§2.3 SFTP 文件浏览器、M2 范围第 4 条、验收线「浏览 172.16.66.48 的 /home，上传/下载各一文件，图片/文本查看器打开成功」）。C# 语义源：`avalonia/src/COMTool.Sftp/*.cs`、`COMTool.Connections/SshSftpFileSystem.cs`、`COMTool.App/ViewModels/SftpPaneViewModel.cs`、`COMTool.App/Views/SftpPane.axaml(.cs)`、`Sftp{Image,Text}ViewerWindow`、`SftpPropertiesWindow`、`SftpPermissionsWindow`、`SessionSidebar.axaml`、`MainWindow.axaml.cs`（侧栏宽度）。Python/Rust 无参考实现，冲突时以 C# 为准。

## Global Constraints

- 依赖仅限 MIT/Apache/BSD。新增 `russh-sftp 4.0.0`（Apache-2.0）、`async-trait 0.1`（MIT OR Apache-2.0）；`cargo deny` 口径不变。`LICENSES.md` 在真正引入依赖的 T2/T3 补记。
- 协议连接与 C# 相同：SFTP 不使用终端 tab 上的 shell 通道，而是用同一份凭据另开一条 SSH 连接（密码优先，失败试私钥）；主机密钥仍接受任意（M1 口径）。
- 文件列表五列：名称 / 大小 (KB，向上取整，目录空) / 最后修改 (`yyyy-MM-dd HH:mm`，本地时区) / 权限 (`rwxr-xr-x`) / 所有者（`/etc/passwd` 解析 uid，读不到保留数字）。符号链接名称追加 `@`。
- 排序：目录与符号链接同组在前，文件在后；组内按选定列；再点同列反转。名称不区分大小写，权限按八进制文本比较。隐藏文件默认不显示（`.` 开头），可切换。
- 路径一律 POSIX：`Normalize` 折叠重复 `/`、去掉 `.`、`..` 不越过根；根是 `/`。本地缓存路径按 `SftpPathCache` 规则保留远端 home 下的相对结构，非法字符换 `_`。
- 传输引擎两阶段：扫描（收集文件、目录、跳过项）→ 复制（64 KiB 缓冲、逐文件冲突询问、进度）。上限 `max_depth=16`、`max_files=100_000`；超深分支的文件计入 skipped。取消时删除当前半成品文件。
- 冲突四选一：Overwrite / Skip / Rename / Cancel；Rename 建议名 `a.txt` → `a (1).txt`，无扩展名 `a` → `a (1)`，最多试 1000 个。`Apply to all` 本次传输后续同决策，`Never ask again` 本会话后续同决策；两者都不记入 config。
- 查看器上限：文本 1 MiB、图片 10 MiB；超过时状态栏 `Too large for the built-in viewer: {name}` 并回退系统默认程序。图片支持 jpg/jpeg/png/gif/bmp/webp/tiff/tif；svg/ico 与 C# 一样无法解码，回退系统默认程序（登记偏离）。
- UI 文案照 C#：状态/按钮英文（`Retry`、`Cancel`、`Overwrite`、`Skip`、`Rename`、`Apply to all`、`Never ask again`），工具提示、右键菜单、权限窗口中文。状态句逐字对齐 C#（见各任务）。
- `远程监控` 底栏属 M4 状态栏监控，本 WP 不实现（登记偏离）。
- 不碰 10.0.9.2；VM 上绝不终止 `COMTool.App.exe`；VM 操作只动 `comtool-app.exe`、`peer.exe`（如用）与测试脚本。
- `deploy/*.ps1` 纯 ASCII + CRLF；VM 构建前设 `$env:AWS_LC_SYS_PREBUILT_NASM = '1'`；截图需在 session 1 运行；会话锁屏时用 `PrintWindow` 逐窗口合成。
- 中文文档与提交信息：严谨、去 AI 腔、数字有出处。

## Review Focus

1. **符号链接语义**：列表按链接本身显示（`@`），进入链接目录、下载跟随/跳过链接、重命名/删除只作用于链接本身（不误删目标）。→ T2 / T3 / T6 测试。
2. **冲突与半成品**：Overwrite/Skip/Rename/Cancel 四条路径、建议名去重、Apply to all / Never ask again、取消删除当前半成品。→ T2 / T6。
3. **路径安全**：远端 `..` 不越根；本地缓存路径不能借远端文件名逃出缓存目录；上传目录时相对结构保持。→ T1 / T2。
4. **连接失败与重连**：SSH/SFTP 连接失败时面板仍可操作（Retry），不阻塞 UI；tab 关闭后工作线程退出、连接释放。→ T3 / T5。
5. **大/小文件与目录**：0 字节、单文件、多文件、嵌套目录、5000 项目录、1 GiB 级进度与取消；进度不得回退或越过 100%。→ T2 / T6。
6. **UI 与终端互不干扰**：SFTP 传输期间终端仍可输入；切 tab 不丢面板状态；中键送路径不回车；查看器/权限窗口不锁主窗口。→ T6 / T7 / T8。

---

### Task 1: 新建 comtool-sftp crate：路径、权限、条目、冲突命名、分类、缓存、passwd

**Files:**
- Create: `comtool-rs/crates/comtool-sftp/Cargo.toml`
- Create: `comtool-rs/crates/comtool-sftp/src/lib.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/path.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/permission.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/entry.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/conflict.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/classifier.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/cache.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/passwd.rs`
- Modify: `comtool-rs/Cargo.toml`（members 加 crate；workspace.dependencies 加 `comtool-sftp`）
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（§4.1 crate 树新增 `comtool-sftp` 行）

**Interfaces:**
- Produces（`comtool_sftp`，后续任务只依赖这些名字）：

```rust
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    /// Unix 秒；None = 服务端未提供。
    pub modified: Option<i64>,
    pub permission: Permission,
    pub owner: String,
}

pub struct Permission { pub owner_read: bool, /* …9 个 bool… */ }
impl Permission {
    pub fn from_octal(mode: u32) -> Self;      // 只取低 9 位
    pub fn to_octal(&self) -> u32;
    pub fn to_octal_text(&self) -> String;     // 3 位，如 "644"
    pub fn to_rwx(&self) -> String;            // "rw-r--r--"
    pub fn from_rwx(text: &str) -> Option<Self>;      // 非 9 字符或非法字符 → None
    pub fn from_octal_text(text: &str) -> Option<Self>; // 1–4 位八进制 → Some
}

pub fn normalize(path: &str) -> String;
pub fn combine(base: &str, name: &str) -> String;
pub fn parent(path: &str) -> String;          // 根是根
pub fn file_name(path: &str) -> &str;         // 根 → ""
pub fn is_root(path: &str) -> bool;

pub enum ConflictAction { Overwrite, Skip, Rename, Cancel }
pub struct ConflictDecision { pub action: ConflictAction, pub new_name: Option<String> }
pub struct ConflictContext {
    pub source_path: String,
    pub target_path: String,
    pub target_size: u64,
    pub target_modified: Option<i64>,
    pub suggested_rename: String,
}
pub fn suggest_rename(name: &str, index: usize) -> String;

pub enum FileKind { Image, Text, Other }
pub fn classify(name: &str) -> FileKind;

pub fn cache_path(cache_root: &std::path::Path, home: &str, remote: &str) -> std::path::PathBuf;
pub fn sanitize_segment(segment: &str) -> String;

pub fn parse_passwd(content: &str) -> std::collections::HashMap<u32, String>;
```

- 分类表逐字照 `RemoteFileClassifier.cs`：图片 `jpg jpeg png gif bmp webp tiff tif svg ico`；文本 `txt log md c h cpp hpp cs py sh bash zsh json xml yaml yml ini conf cfg properties csv tsv html css js ts java go rs rb pl php sql toml tf`；无扩展名整名 `makefile gitignore .gitignore .env cmakelists.txt license readme`。大小写不敏感。
- `cache_path`：`normalize(remote)` 若在 `normalize(home).trim_end('/')` 之下则保留相对段；home 为 `/` 时保留根下全部；否则只取文件名；每段 `sanitize_segment`（`\ : * ? " < > |` → `_`）。
- `parse_passwd`：按 `\n` 切，`\r` 去掉；空行/`#` 跳过；至少 3 段且第一段非空；uid 十进制；重复 uid 保留第一个。

- [x] **Step 1: 写失败测试**（各模块 `#[cfg(test)]`）

必测断言：
```rust
assert_eq!(normalize("/a//b/../c/./d"), "/a/c/d");
assert_eq!(normalize("/../../x"), "/x");
assert_eq!(normalize(""), "/");
assert_eq!(combine("/home/u", "a"), "/home/u/a");
assert_eq!(combine("/", "a"), "/a");
assert_eq!(parent("/"), "/");
assert_eq!(parent("/a"), "/");
assert_eq!(file_name("/a/b.txt"), "b.txt");
assert_eq!(Permission::from_octal(0o640).to_rwx(), "rw-r-----");
assert_eq!(Permission::from_rwx("rwx--x---").unwrap().to_octal(), 0o710);
assert_eq!(Permission::from_octal_text("0755").unwrap().to_octal(), 0o755);
assert!(Permission::from_rwx("rw-r--r-").is_none());
assert_eq!(suggest_rename("a.txt", 1), "a (1).txt");
assert_eq!(suggest_rename("a", 1), "a (1)");
assert_eq!(suggest_rename(".bashrc", 2), ".bashrc (2)"); // C# LastIndexOf('.')<=0 的边界
assert_eq!(classify("README"), FileKind::Text);
assert_eq!(classify(".gitignore"), FileKind::Text);
assert_eq!(classify("x.SVG"), FileKind::Image); // 扩展名表含 svg，解码另说
assert_eq!(classify("x.bin"), FileKind::Other);
assert_eq!(cache_path(Path::new("/cache"), "/home/u", "/home/u/a/b c.txt"), PathBuf::from("/cache/a/b c.txt"));
assert_eq!(cache_path(Path::new("/cache"), "/home/u", "/etc/x:y"), PathBuf::from("/cache/x_y"));
assert_eq!(parse_passwd("root:x:0:0::/root:/bin/sh\nu:x:1000:1000::/home/u:/bin/sh\n").get(&1000).map(String::as_str), Some("u"));
```

注意 `.bashrc` 断言照 C#：`LastIndexOf('.') == 0` 落入 `dot <= 0` 分支，结果是 `".bashrc (2)"`（名字在前、序号在后）。实施者不要"修正"它。

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-sftp`
Expected: 编译失败（模块/类型未定义）。

- [x] **Step 3: 实现上述类型与函数**

`Cargo.toml` 只依赖 `thiserror`（本任务可不引，留到 Task 2）；`lib.rs` 先导出各模块。`src/path.rs` 等按 Interfaces 实现；`entry.rs` 只定义 `Entry`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-sftp`
Expected: 全部 ok。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/Cargo.toml comtool-rs/crates/comtool-sftp docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md
git commit -m "feat(rust): 新建 comtool-sftp crate（路径/权限/冲突命名/分类/缓存/passwd）"
```

---

### Task 2: FileSystem trait、本地实现、内存实现与传输引擎

**Files:**
- Create: `comtool-rs/crates/comtool-sftp/src/fs.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/local.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/engine.rs`
- Create: `comtool-rs/crates/comtool-sftp/src/testing.rs`（`MemoryFileSystem`，`#[cfg(any(test, feature = "testing"))]` 或无条件 pub）
- Modify: `comtool-rs/crates/comtool-sftp/Cargo.toml`（`async-trait`、`tokio = { workspace = true, features = ["fs", "io-util"] }`）
- Modify: `LICENSES.md`（补 `async-trait 0.1 — MIT OR Apache-2.0`）
- Modify: `comtool-rs/Cargo.toml`（workspace `tokio` features 增 `fs`、`io-util`；`async-trait` 加入 workspace.dependencies）
- Modify: `comtool-rs/crates/comtool-sftp/src/lib.rs`

**Interfaces:**
- Produces：

```rust
pub enum FsError { NotFound(String), PermissionDenied(String), Other(String) }
pub type FsResult<T> = Result<T, FsError>;

#[async_trait::async_trait]
pub trait FileSystem: Send + Sync {
    async fn list(&self, path: &str) -> FsResult<Vec<Entry>>;
    async fn open_read(&self, path: &str) -> FsResult<Box<dyn tokio::io::AsyncRead + Unpin + Send>>;
    async fn open_write(&self, path: &str) -> FsResult<Box<dyn tokio::io::AsyncWrite + Unpin + Send>>;
    async fn create_dir(&self, path: &str) -> FsResult<()>;
    async fn rename(&self, from: &str, to: &str) -> FsResult<()>;
    async fn delete_file(&self, path: &str) -> FsResult<()>;
    async fn delete_dir(&self, path: &str, recursive: bool) -> FsResult<()>;
    async fn set_permissions(&self, path: &str, mode: u32) -> FsResult<()>;
    async fn exists(&self, path: &str) -> FsResult<bool>;
}

pub struct LocalFileSystem;
impl LocalFileSystem { pub fn new() -> Self; }

pub enum Direction { Upload, Download }
pub enum Stage { Scanning, Transferring, Completed, Cancelled, Failed }
pub struct TransferProgress {
    pub stage: Stage, pub file_name: String,
    pub completed_files: usize, pub total_files: usize,
    pub completed_bytes: u64, pub total_bytes: u64,
}
pub struct TransferOptions { pub follow_symlinks: bool, pub max_depth: usize, pub max_files: usize }
impl Default for TransferOptions { /* true, 16, 100_000 */ }
pub struct TransferRequest { pub direction: Direction, pub sources: Vec<String>, pub target_dir: String }
pub struct TransferFailure { pub path: String, pub reason: String }
pub struct TransferOutcome {
    pub succeeded: usize, pub skipped: usize, pub failed: usize, pub cancelled: bool,
    pub bytes_transferred: u64, pub failures: Vec<TransferFailure>, pub skipped_paths: Vec<String>,
}

#[async_trait::async_trait]
pub trait ConflictResolver: Send + Sync {
    async fn resolve(&self, context: &ConflictContext) -> ConflictDecision;
}

pub struct TransferEngine<'a> { /* remote: &'a dyn FileSystem, local: &'a dyn FileSystem */ }
impl<'a> TransferEngine<'a> {
    pub fn new(remote: &'a dyn FileSystem, local: &'a dyn FileSystem) -> Self;
    pub async fn run(
        &self,
        request: &TransferRequest,
        options: &TransferOptions,
        resolver: &dyn ConflictResolver,
        progress: &(dyn Fn(TransferProgress) + Send + Sync),
        cancel: &std::sync::atomic::AtomicBool,
    ) -> TransferOutcome;
}

/// 测试与 app 单测共用。
pub struct MemoryFileSystem { /* … */ }
impl MemoryFileSystem {
    pub fn new() -> Self;
    pub fn with_files(files: &[(&str, &[u8])]) -> Self;   // 自动建父目录
    pub fn snapshot(&self) -> std::collections::BTreeMap<String, Vec<u8>>;
    pub fn add_dir(&self, path: &str);
}
impl FileSystem for MemoryFileSystem { /* … */ }
```

**语义细则（照 `SftpTransferEngine.cs`）：**
- 扫描：对每个 source，取 `file_name`（空则跳过）；目标 = `join_target(target_dir, name)`。不跟随符号链接时，链接直接进 `skipped_paths`。目录递归（先 `create_directories` 记录目标目录），超过 `max_depth` 的分支递归收集其下所有文件到 skipped（不再建目录）。文件数达 `max_files` 后其余源进 skipped。
- `is_directory(source, path)` 用 `list(path).is_ok()` 判断（C# 同）；列表 404 视为非目录。
- 复制前逐个检查 `target.exists`；有冲突调用 resolver。Skip 计入 skipped；Cancel 立即结束并置 cancelled；Rename 用 `new_name`（空则建议名）与目标父目录拼接。引擎在 resolver 为空时按 Skip 处理（本实现 resolver 永不为空）。
- 复制：同时打开源/目标，64 KiB 读循环；每块后报告 `Transferring`（`completed_bytes = 本文件之前已完成 + 已复制`）；每块后检查 cancel。取消或读写错误：当前目标文件 `delete_file`（忽略错误），取消置 cancelled，错误进 failures。
- 结束后报告一次终态进度（`file_name` 空，计数为最终值）。
- 目录已存在则复用；`parent_of`/`join_target` 同时接受 `/` 与 `\`（本地 Windows 路径）：目录含 `\` 且不含 `/` 时用 `\`，否则 `/`；`C:` 根特判。
- 本地 `list`：`std::fs::read_dir`，`symlink_metadata` 判链接，`metadata` 取目录/大小/修改时间；路径用平台分隔符；权限从 Unix mode 取（Windows 0）。
- 本地 `set_permissions`：Unix 用 `PermissionsExt`，Windows 直接 `Ok(())`。本地 `delete_dir` 忽略 `recursive=false`？保留语义：recursive=true → `remove_dir_all`，false → `remove_dir`。

- [x] **Step 1: 写失败测试**（`engine.rs` 与 `testing.rs`）

必测：
```rust
// 1) 上传单文件
// src: /local/a.txt = b"hello"；remote 空；target "/home/u"
// 断言 outcome.succeeded == 1, bytes_transferred == 5, remote.snapshot()["/home/u/a.txt"] == b"hello"
// 2) 上传目录递归（/local/d/x.txt, /local/d/s/y.txt）→ /home/u/d/{x.txt,s/y.txt}，succeeded == 2
// 3) 不跟随符号链接：内存 FS 加 link "/local/l" → skipped 1，不产生目标
// 4) 冲突 Skip：目标已存在且 resolver 返回 Skip → skipped 1，目标内容不变
// 5) 冲突 Rename：resolver 返回 Rename{Some("a (1).txt")} → 目标 "/home/u/a (1).txt" 内容为新值
// 6) 冲突 Overwrite：目标内容被替换
// 7) Cancel：resolver 返回 Cancel → cancelled == true，后续文件不再复制
// 8) 取消标志：复制 1 MiB 文件时，第一次进度回调内置位 cancel → cancelled，目标半成品被删除
// 9) 空文件：0 字节复制成功，进度 total_bytes == 0，百分比按 0 处理（UI 侧）
// 10) max_files=1：两个源 → 第二个 skipped
// 11) 下载方向：remote 文件 → 本地目标目录，内容一致
// 12) 文件名净化不参与传输（名字按原样），但本地 join 保留空格/中文
```
进度回调用 `std::sync::Mutex<Vec<TransferProgress>>` 收集；resolver 用测试结构体返回脚本化决策。

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-sftp engine`
Expected: 编译失败。

- [x] **Step 3: 实现 trait、本地/内存 FS 与引擎**

写清取消检查点：每个源开始、每个目录项、每个文件复制块、resolver 返回后。`open_write` 截断既有目标（本地 `File::create`；内存覆盖）。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-sftp`
Expected: 全部 ok（含 Task 1 测试）。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/Cargo.toml comtool-rs/crates/comtool-sftp
git commit -m "feat(rust): SFTP 文件系统抽象、本地/内存实现与传输引擎"
```

---

### Task 3: comtool-conn 的 SFTP 连接与工作线程

**Files:**
- Create: `comtool-rs/crates/comtool-conn/src/sftp.rs`
- Modify: `comtool-rs/crates/comtool-conn/src/lib.rs`（`pub mod sftp; pub use sftp::{SftpHandle, SftpOpen, open_sftp, …};`）
- Modify: `comtool-rs/crates/comtool-conn/Cargo.toml`（`comtool-sftp`、`russh-sftp`、`async-trait`）
- Modify: `LICENSES.md`（补 `russh-sftp 4.0.0 — Apache-2.0`）
- Modify: `comtool-rs/Cargo.toml`（workspace.dependencies 加 `russh-sftp = "4.0"`）
- Modify: `comtool-rs/crates/comtool-conn/src/ssh.rs`（抽出 `pub(crate) async fn connect_authenticated(...) -> Result<client::Handle<SshHandler>, String>`，`SshHandler` 提为 `pub(crate)`；`open_ssh` 行为不变）

**Interfaces:**
- Produces：

```rust
pub struct SftpOpen {
    pub handle: SftpHandle,
    /// 连接结果：Ok(home) 或 Err(原因)。工作线程连上后发送一次。
    pub status: std::sync::mpsc::Receiver<Result<String, String>>,
}

pub fn open_sftp(session: &comtool_core::SshSession) -> Result<SftpOpen, comtool_core::AppError>;

impl SftpHandle {
    pub fn list(&self, path: &str) -> std::sync::mpsc::Receiver<Result<Vec<comtool_sftp::Entry>, String>>;
    pub fn read_file(&self, path: &str, max_bytes: u64) -> Receiver<Result<Vec<u8>, String>>;
    pub fn create_dir(&self, path: &str) -> Receiver<Result<(), String>>;
    pub fn create_file(&self, path: &str) -> Receiver<Result<(), String>>;
    pub fn rename(&self, from: &str, to: &str) -> Receiver<Result<(), String>>;
    pub fn delete(&self, entry: &comtool_sftp::Entry) -> Receiver<Result<(), String>>;
    pub fn chmod(&self, path: &str, mode: u32) -> Receiver<Result<(), String>>;
    pub fn exists(&self, path: &str) -> Receiver<Result<bool, String>>;
    pub fn transfer(
        &self,
        request: comtool_sftp::TransferRequest,
        options: comtool_sftp::TransferOptions,
        progress: std::sync::mpsc::Sender<comtool_sftp::TransferProgress>,
        conflicts: ConflictWorker,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Receiver<Result<comtool_sftp::TransferOutcome, String>>;
}

/// 冲突问答的一对端点：worker 侧给引擎，ui 侧给面板。
pub fn conflict_pair() -> (ConflictWorker, ConflictUi);
pub struct ConflictUi {
    pub requests: std::sync::mpsc::Receiver<comtool_sftp::ConflictContext>,
    /* decisions: tokio UnboundedSender */
}
impl ConflictUi { pub fn answer(&self, decision: comtool_sftp::ConflictDecision); }
```

- `open_sftp`：检查 host/user 同 `open_ssh`；`resolve_session_password`；spawn `sftp-io` 线程，线程内建 current-thread runtime；`connect_authenticated`（密码优先、失败试 `ssh_key`）；`channel_open_session` → `request_subsystem(true, "sftp")` → `channel.into_stream()` → `SftpSession::new`；`canonicalize(".")` 得 home（`SftpString` 字节 → `String::from_utf8_lossy`）；失败经 status 通道发 `Err("sftp: …")` 并退出。
- `/etc/passwd` 只在首次 list 需要 owner 时读一次（`session.read("/etc/passwd")`，失败用空表），缓存 `HashMap<u32,String>`。
- 目录映射：`file_name` 用 lossy UTF-8；`is_dir = file_type().is_dir()`；`is_symlink = file_type().is_symlink()`；`size = attrs.size.unwrap_or(0)`；`modified = attrs.mtime.map(|s| s as i64)`；`permission = Permission::from_octal(attrs.permissions.unwrap_or(0) & 0o777)`；`owner = uid.and_then(names.get).cloned().unwrap_or(uid.to_string())`，uid 缺失则 `""`；路径 `combine(parent, name)`。
- 错误字符串中文前缀与 C# 状态栏一致由 UI 拼；适配层只回 `错误描述`（不含 "Listing failed"）。`FsError::NotFound` 映射为 `NotFound`，`PermissionDenied` 同理；其余 `Other`。
- 命令循环：`tokio::sync::mpsc::UnboundedReceiver<Cmd>`；每个命令一个 `std::sync::mpsc::Sender` 回复；`Shutdown`/通道关闭时 `session.close()` 后退出。
- 传输：构造 `RemoteFs`（借用 session + owner 表 + home）与 `LocalFileSystem`，`TransferEngine::run`；resolver 为 `WorkerResolver`：把 context 发给 UI（std mpsc），`select!` 等待 UI 决策 / 100 ms tick 检查 cancel；cancel 时返回 `Cancel`。传输结束后回 `Result<Outcome,String>`。
- `SftpHandle::drop` 发送 `Shutdown`（忽略失败）。
- 只允许一个传输：UI 保证；worker 串行处理命令，天然排队。

- [x] **Step 1: 写失败测试**

纯映射函数单独抽 `fn map_dir_entry(parent: &str, entry: &russh_sftp::client::fs::DirEntry, names: &HashMap<u32,String>) -> Entry`，用 `FileAttributes` 构造测试：
```rust
#[test] fn maps_size_mtime_mode_uid_and_name() { … }
#[test] fn missing_uid_leaves_owner_empty() { … }
#[test] fn symlink_and_dir_flags_follow_file_type() { … }
```
构造 `DirEntry` 不可行（字段私有）；改为 `fn map_attrs(parent:&str, name:&str, attrs:&FileAttributes, names:&HashMap<u32,String>) -> Entry` 测试。

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-conn sftp`
Expected: 编译失败。

- [x] **Step 3: 实现连接、命令循环与映射**

`connect_authenticated` 抽出来后 `ssh.rs` 的 run_session 改调它；不得改变 SSH 终端行为与 `SftpHandler` 主机密钥策略（接受任意）。

- [x] **Step 4: 运行测试确认通过（含既有 SSH 测试）**

Run: `cargo test -p comtool-conn`
Expected: 全部 ok。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/Cargo.toml comtool-rs/crates/comtool-conn
git commit -m "feat(rust): SFTP 独立连接、工作线程与目录/元数据映射"
```

---

### Task 4: 远端 FileSystem 适配（流、增删改、权限）与真实主机测试

**Files:**
- Modify: `comtool-rs/crates/comtool-conn/src/sftp.rs`（新增 `RemoteFs` 与命令分支）
- Create: `comtool-rs/crates/comtool-conn/tests/live_sftp.rs`
- Modify: `verify-wp5-tests.ps1`（本任务先不写脚本，测试在 Task 10 的脚本里带环境变量跑）

**Interfaces:**
- Produces（仅 crate 内）：`struct RemoteFs<'a> { session: &'a SftpSession, home: String, users: &'a HashMap<u32,String> }`，实现 `comtool_sftp::FileSystem`。
- `open_read` → `session.open(path)`；`open_write` → `session.create(path)`；`File` 实现 `AsyncRead`/`AsyncWrite`，用 `Box::new(file)` 返回。
- `delete_dir(recursive=true)`：深度优先 `read_dir`（复用 `list`），先删子项再 `remove_dir`；符号链接只删链接本身（`remove_file`）。
- `chmod` → `set_metadata(path, FileAttributes { permissions: Some(mode), ..Default::default() })`。
- `exists` → `try_exists`。
- 测试 `live_sftp.rs`：
```rust
// 仅在设置 COMTOOL_SFTP_TEST_HOST / USER / KEY 时运行，否则直接 return（不 panic，保证无凭据的 CI 不红）。
// 断言：
// 1) 连接后 home 非空；
// 2) 在 home 下建目录 .comtool-sftp-test-<pid>，写入 3 个文件（0 B、中英混排、64 KiB 随机），列表能读回名称/大小/权限；
// 3) open_read 读回内容与写入一致；
// 4) rename、chmod 0o600 后列表权限为 rw-------；
// 5) delete_dir(recursive=true) 后 exists == false；
// 6) 清理目录（失败也不留）。
```
- 环境变量：`COMTOOL_SFTP_TEST_HOST`、`COMTOOL_SFTP_TEST_PORT`（默认 22）、`COMTOOL_SFTP_TEST_USER`、`COMTOOL_SFTP_TEST_KEY`、可选 `COMTOOL_SFTP_TEST_PASS`。

- [x] **Step 1: 写失败测试**

先写 `live_sftp.rs`；本地无凭据时测试为 no-op（打印跳过）。

- [x] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-conn --test live_sftp`
Expected: 编译失败（`open_sftp` 无连接会话能力/`RemoteFs` 未实现）。

- [x] **Step 3: 实现 `RemoteFs` 与命令分支**

注意：`FileSystem::delete_dir` 的递归实现必须处理 `NotFound`（并发删除）而不中断。

- [x] **Step 4: 运行通过**

Run: `cargo test -p comtool-conn`
Expected: 全部 ok；`live_sftp` 无环境变量时跳过。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-conn
git commit -m "feat(rust): 远端 SFTP FileSystem 适配（流/递归删除/权限）与真实主机测试"
```

---

### Task 5: 应用侧 SFTP 面板状态机

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/sftp_pane.rs`
- Modify: `comtool-rs/crates/comtool-app/src/main.rs`（`mod sftp_pane;`）
- Modify: `comtool-rs/crates/comtool-app/Cargo.toml`（`comtool-sftp`）
- Modify: `comtool-rs/crates/comtool-app/src/tabs.rs`（`Tab` 增 `pub sftp: Option<SftpPane>`、`pub ssh_session: Option<SshSession>`）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`do_open_ssh_conn` 建 pane、`close_tab` 随 tab 释放、每帧 `poll_sftp`）

**Interfaces:**
- Produces：

```rust
pub struct SftpPane { /* 见下 */ pub session: comtool_core::SshSession, pub home: String, … }

pub enum SortColumn { Name, Size, Modified, Permissions }
pub enum PromptMode { NewFolder, NewFile, Rename, UploadPath, DownloadPath, OpenWithPath }
pub struct Prompt { pub mode: PromptMode, pub text: String, pub title: String }

impl SftpPane {
    pub fn new(session: comtool_core::SshSession) -> Self;
    pub fn ensure_loaded(&mut self);                 // 首次调用启动 open_sftp
    pub fn poll(&mut self) -> bool;                  // 返回是否需要继续重绘
    pub fn is_loading(&self) -> bool;
    pub fn path(&self) -> &str;
    pub fn set_path_input(&mut self, text: String);
    pub fn navigate(&mut self, path: &str);
    pub fn enter(&mut self, entry: &Entry);
    pub fn up(&mut self);
    pub fn home_dir(&mut self);
    pub fn refresh(&mut self);
    pub fn visible_entries(&self) -> &[Entry];
    pub fn selected_entry(&self) -> Option<&Entry>;
    pub fn select(&mut self, path: Option<String>);
    pub fn set_sort(&mut self, column: SortColumn);
    pub fn new_folder(&mut self, name: &str);
    pub fn new_file(&mut self, name: &str);
    pub fn rename_selected(&mut self, name: &str);
    pub fn delete_selected(&mut self);
    pub fn chmod_selected(&mut self, mode: u32);
    pub fn upload(&mut self, local_paths: &[String]);
    pub fn download(&mut self, target_dir: &str);
    pub fn cancel_transfer(&mut self);
    pub fn answer_conflict(&mut self, decision: ConflictDecision);
    pub fn read_file(&mut self, entry: &Entry, max_bytes: u64) -> Option<std::sync::mpsc::Receiver<Result<Vec<u8>, String>>>;
    pub fn download_to_cache(&mut self, entry: &Entry, root: &std::path::Path) -> bool; // 发起后台？见 T8
    pub fn status(&self) -> &str;
    pub fn has_error(&self) -> bool;
    pub fn follow_links(&self) -> bool;
    pub fn set_follow_links(&mut self, value: bool);
    pub fn show_hidden(&self) -> bool;
    pub fn set_show_hidden(&mut self, value: bool);
    pub fn transfer_progress(&self) -> Option<(f32, String, String)>; // 百分比、文件名、详情
    pub fn conflict(&self) -> Option<&ConflictUiState>;
    pub fn prompt(&self) -> Option<&Prompt>;
    pub fn set_prompt_text(&mut self, text: String);
    pub fn submit_prompt(&mut self);                 // 按 mode 执行并关闭
    pub fn cancel_prompt(&mut self);
}
```

**语义细则：**
- `ensure_loaded`：已连接/连接中/失败后不再自动重试（Retry 显式）；调 `open_sftp`，`status` 存 `Option<Receiver<...>>`，首帧后显示 `Connecting…`（状态栏 `SFTP unavailable: …` 仅失败）。
- `poll` 每帧：收连接状态（Ok → `home/path/home`，发 list；Err → `has_error=true`, `status="SFTP unavailable: {e}"`）；收 list 回复（Ok → `all/entries`，恢复选中；Err → `status="Listing failed: {e}"`）；收操作回复；收传输进度/冲突/完成。
- 状态句逐字：`Created {name}`、`Create failed: {e}`、`Created file {name}`、`The name already exists`、`Create file failed: {e}`、`Renamed to {name}`、`Rename failed: {e}`、`Deleted {name}`、`Delete failed: {e}`、`Permissions set to {octal}`、`chmod failed: {e}`、`A transfer is running, please wait`、`Transferring {file}`、`{n} uploaded` / `{n} downloaded` 后按结果追加 `, {n} failed`、`, {n} skipped`、`, cancelled`、`Transfer cancelled`、`Transfer failed: {e}`、`Cached: {name}`、`Cache failed: {e}`、`Too large for the built-in viewer: {name}`、`Read failed: {e}`、`Could not open: {path}`、`Path copied: {path}`、`Path sent to terminal: {path}`、`{source} already exists as {target}`。
- 排序/过滤：`apply_entries` 过滤 `show_hidden`，组 `is_dir || is_symlink` 在前，按列比较；名称 `to_lowercase` 比较，修改时间 `None` 当 0，权限 `to_octal_text()` 字典序；再按 `sort_desc` 反转（组不反转）。选中按 path 保持。
- `enter`：目录或链接才进入；链接指向文件时 list 失败即不进入（C# 同）。路径输入 Enter 直接 `navigate`（不做合法性预检，失败显示 Listing failed）。
- 删除：文件 `delete_file`，目录 `delete_dir(recursive=true)`；成功后清选中、刷新。
- 新建文件：先 `exists`，存在则 `The name already exists`；否则 `create_file`、刷新。
- 传输：`transfer` 发起前若 `transfer.is_some()` → 状态 `A transfer is running, please wait`；进度映射为 0–100（total_bytes=0 → 0.0），完成不覆盖为 100 只在非 cancelled 时（C# 行为）；完成后 `refresh()`。
- 冲突：`ConflictUiState { message, rename_text, apply_all, never_ask_again }`；`answer_conflict` 发送决策、清面板；`never_ask_again` 存 pane 级、`apply_all` 存当前传输级，后续冲突自动应答不弹面板。Rename 决策名取 `rename_text`（空则由 worker 用建议名）。
- 缓存下载（`download_to_cache`）与 `read_file` 是 T8 的 UI 动作，本任务只提供挂接点；为避免阻塞，`open` 时把工作线程的 `read_file` 回复交给调用方轮询。

- [x] **Step 1: 写失败测试（纯逻辑）**

`#[cfg(test)] mod tests`：
```rust
#[test] fn filter_hidden_and_sort_dirs_first() { … }
#[test] fn sort_toggles_direction_on_same_column() { … }
#[test] fn selected_stays_after_refresh() { … }
#[test] fn summary_matches_csharp_strings() { … }
#[test] fn size_column_rounds_up_kb_and_dirs_blank() { … }
#[test] fn modified_formats_local_minute() { … }
#[test] fn rename_conflict_message() { … }
```
`summary(direction, outcome)` 与 `size_kb_text(entry)`、`modified_text(entry)` 抽成 pub(crate) 纯函数测试。

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app sftp`
Expected: 编译失败。

- [x] **Step 3: 实现状态机与 tab/app 接线**

`do_open_ssh_conn` 里 `tab.ssh_session = Some(s.clone())` 并 `tab.sftp = Some(SftpPane::new(s.clone()))`；`close_tab` 直接 drop tab（`SftpHandle::drop` 发 Shutdown）。`app.update` 首部对每个 tab 的 pane 调 `poll()`，有活动时 `ctx.request_repaint_after(100ms)`，传输中 50 ms。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app sftp`
Expected: 全部 ok。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): SFTP 面板状态机（导航/排序/操作/进度/冲突）"
```

---

### Task 6: 侧栏轨道页与 SFTP 面板渲染

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`（`SidebarTab::SshBrowser`、轨道按钮、面板分发、宽度）
- Create: `comtool-rs/crates/comtool-app/src/sftp_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/main.rs`（`mod sftp_ui;`）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（非 SSH tab/断开时回退 Sessions；`show_new_session_menu` 不变）

**Interfaces:**
- Produces：`pub fn draw_sftp_pane(app: &mut ComtoolApp, ui: &mut egui::Ui);`
- 侧栏：
  - 轨道第三键 `SF`（32×28，`selected(app.sidebar_tab == SshBrowser)`，tooltip `SSH 浏览器（SFTP）`），仅当活动 tab 是 SSH 且 `ConnStatus::Open` 时显示。
  - `SidebarTab::SshBrowser` 面板用独立 id `comtool_sftp`：`Panel::left(...).resizable(true).default_size(460.0).min_size(360.0).max_size(720.0)`；会话/工具仍用 `comtool_sidebar` 260。
  - 活动 tab 不再是 SSH/已断开时，若当前是 SshBrowser 则切回 Sessions（C# `LeaveBrowserWhenNoSshIsLeft`）。
- 面板布局（从上到下）：
  1. 工具条（`horizontal_wrapped`，小按钮，tooltip 中文）：刷新 `↻`、下载 `↓`、上传 `↑`、新建文件夹 `＋`、重命名 `✎`、删除 `✕`、权限 `⚙`、跟随链接 `⇢`、显示隐藏 `◉`。字形不可渲染时改用英文短标签（截图验收时确认）；删除首次点击进入 armed（按钮红、tooltip `再次点击确认删除`），第二次执行。
  2. 路径栏：`TextEdit`（Enter 导航）+ 下拉菜单 `▾`（`上级目录`、`主目录`）。
  3. 表头：`名称` `大小 (KB)` `最后修改` `权限` `所有者`；按钮切换排序，当前列显示 `▲/▼`。
  4. `..` 行（点击上级）。
  5. 列表：`ScrollArea::vertical().auto_shrink([false,false])`，每行 18–20 px；列宽 `名称=剩余, 大小=58, 修改=110, 权限=66, 所有者=70`；目录名加 `/`、链接名加 `@`；双击目录/链接进入，双击文件打开（T8）；单击选中；右键先选中再弹菜单；中键把路径送入终端（不带回车）。空白处右键为目录级菜单（5 项）。
  6. 状态行：`status` + `Retry`（仅 `has_error`）+ 进度条（仅传输中）+ `Cancel`（仅传输中）。
  7. 冲突面板（黄底）：消息 + `Overwrite` `Skip` `Rename` `Cancel` + 重命名输入 + `Apply to all` `Never ask again` 勾选。
  8. 行内 Prompt（新建/重命名/非 Windows 路径输入）：标签 + 输入框 + `确定` `取消`（C# 同；标题用中文）。
- 右键菜单（条目）：`打开`、`使用默认文本文编辑器打开`、`打开方式...`、`使用默认程序打开...`、`下载`、`删除`、`重命名`、`复制文件路径`、`将文件路径复制到终端（鼠标中键单击）`、`属性`、`权限`；目录隐藏前四个打开项。空白菜单：`上一级目录`、`新建文件夹`、`新建文件`、`刷新当前文件夹列表`、`上传到当前文件夹`。
- 连接失败时列表为空、状态行显示 `SFTP unavailable: …` 与 `Retry`。
- 面板内不出现 `远程监控` 底栏（M4）。

- [x] **Step 1: 写失败测试（侧栏可见性纯函数）**

在 `sidebar.rs` 测试：
```rust
#[test] fn sftp_rail_visible_only_for_live_ssh_tab() { … } // 用 session_id/ssh_session/status 组合的纯函数
#[test] fn leaving_last_ssh_falls_back_to_sessions() { … }
```
把判定抽为 `pub fn can_show_sftp_browser(tab: Option<&Tab>) -> bool` 与 `pub fn fallback_sidebar_tab(current, can_show) -> SidebarTab`。

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app sftp_rail`
Expected: 编译失败。

- [x] **Step 3: 实现渲染与侧栏接线**

egui 借用约束沿用现有写法：绘制只读收集动作到局部变量，面板外执行 `&mut self` 操作。列表行使用 `ui.push_id(path, …)` 避免 id 冲突。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app`
Expected: 全部 ok。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): SSH 浏览器轨道页与 SFTP 面板渲染"
```

**实施注记**：egui 0.37 与计划草稿 API 有出入，实现时按 0.37 调整——`Frame::none()`→`Frame::default()`、`rounding`→`corner_radius`、`Margin::symmetric` 为 i8、`allocate_ui_with_layout` 收 `Vec2`、`Response::enabled()` 无参、列表区右键菜单改用 `scope().response.container_context_menu`（0.37 的 `ScrollAreaOutput` 不再带 `Response`）；工具条为文本按钮（偏离 2）。

---

### Task 7: 图片查看器、文本查看器

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/sftp_windows.rs`
- Modify: `comtool-rs/crates/comtool-app/src/main.rs`（`mod sftp_windows;`）
- Modify: `comtool-rs/Cargo.toml`（`image` features 增 `jpeg`、`gif`、`bmp`、`tiff`、`webp`）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（持有窗口列表、绘制、读取字节后打开）

**Interfaces:**
- Produces：
```rust
pub enum SftpViewer {
    Image { title: String, kind: ImageState, status: String },
    Text { title: String, text: String, status: String },
}
pub enum ImageState { Loading, Ready(egui::TextureHandle), Error(String) }
pub struct SftpWindows { /* 每 tab 一个或多个窗口 */ }
impl SftpWindows {
    pub fn new() -> Self;
    pub fn open_image(&mut self, tab_id: u64, name: String, bytes: &[u8], size: u64, ctx: &egui::Context);
    pub fn open_text(&mut self, tab_id: u64, name: String, bytes: &[u8]);
    pub fn draw(&mut self, ctx: &egui::Context);
    pub fn close_tab(&mut self, tab_id: u64);
}
```
- 标题：`{file} — 图像查看` / `{file} — 文本查看`；底部状态：`{file}    {size} B`（图片用文件字节数，文本用解码后字节数）。
- 图片：`image::load_from_memory` 解码 → `to_rgba8` → `ColorImage` → 纹理；等比缩放适配窗口（`Image::fit_to_exact_size` 保持纵横比）；解码失败显示 `无法解码图像，文件可能不是有效图像`。
- 文本：`String::from_utf8_lossy`（C# 用 `Encoding.UTF8.GetString`，非法序列替换为 U+FFFD，二者一致）；等宽字体（`FontId::monospace(12.0)`）；只读、可滚动、不换行。
- 窗口：`egui::Window`（400–900 宽、居中、可缩放、可关闭），同一 tab 可同时打开多个；关闭按钮/ESC 关闭；tab 关闭时一并关闭。

- [x] **Step 1: 写失败测试**

纯函数测试：
```rust
#[test] fn text_uses_replacement_for_invalid_utf8() { … }
#[test] fn image_decode_png_and_jpeg() { … } // 内嵌 1×1 PNG 字节与最小 JPEG（可用 include_bytes! 测试资源）
#[test] fn image_decode_failure_reports_message() { … }
```
图片测试资源放 `crates/comtool-app/tests/data/`（1×1 png、1×1 jpg，均 < 1 KB）。

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app sftp_windows`
Expected: 编译失败。

- [x] **Step 3: 实现窗口与解码**

egui 纹理在绘制帧创建并存入 `SftpViewer`，避免每帧解码。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app`
Expected: 全部 ok。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/Cargo.toml comtool-rs/crates/comtool-app
git commit -m "feat(rust): SFTP 内建图片与文本查看器"
```

**实施注记**：窗口形态从计划草稿的 `egui::Window` 改为独立 viewport（`show_viewport_immediate`，与服务器管理窗口同口径），是操作系统级独立窗口，更接近 C# 的独立系统窗口（偏离 3 已更新）。`image` 按 T10 前已增 jpeg/gif/bmp/tiff/webp，`zune-jpeg` 等 codec 走离线缓存。文本查看器不折行：egui 0.37 的 `RichText` 无 `wrap_mode`，改在 viewport 自有风格上置 `TextWrapMode::Extend`。

---

### Task 8: 属性、权限窗口与打开/缓存/送路径动作

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/sftp_windows.rs`（属性、权限窗口）
- Modify: `comtool-rs/crates/comtool-app/src/sftp_pane.rs`（打开模式、缓存、系统打开、复制/送路径）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（动作接线、剪贴板、终端写入）
- Modify: `comtool-rs/crates/comtool-app/Cargo.toml`（Windows `rfd` 已存在；Unix 无）

**Interfaces:**
- 属性窗口字段：`名称`、`路径`、`类型`（`目录` / `符号链接` / `文件`）、`大小`（目录 `-`，文件 `{n} B` / `{x} KB` / `{x} MB`，两位小数）、`最后修改`（`yyyy-MM-dd HH:mm:ss` 本地）、`权限`（`rwxr-xr-x (644)`）、`属主`（空 → `-`）；标题 `文件属性: {name}`；`确定` 关闭。
- 权限窗口：标题 `Permissions for "{name}"`（体内居中粗体抬头同文）；`权限:` rwx 输入（9 字符）、`用户:`/`群组:`/`其他:` 各三勾选（读取/写入/执行）、`八进制模式:` 输入（1–4 位）；三处联动，非法输入忽略；`应用`（✔ 绿）与 `取消`（✖ 红）。应用时标题先变 `正在修改权限...`、禁用按钮，命令回复到达后关窗。
- 打开方式（对齐 `OpenEntryAsync`）：
  - 双击/`打开`：目录进入；图片 → 读字节（上限 10 MiB）→ 图片窗；文本 → 读字节（上限 1 MiB）→ 文本窗；其余 → `使用默认程序打开`。
  - `使用默认文本文编辑器打开`：下载到缓存 → 系统文本编辑器（Windows `notepad.exe`，Unix `$EDITOR` 或 `xdg-open`）。
  - `打开方式...`：Windows `rfd::FileDialog` 选程序；Unix 路径输入 Prompt。
  - `使用默认程序打开...`：下载缓存 → 系统默认程序（Windows `cmd /C start "" file`，Unix `xdg-open`）。
  - 打开失败：`Could not open: {path}`。
- 缓存：root = `COMTOOL_AVALONIA_CONFIG_DIR`（或默认配置目录）/`remote-cache`；路径用 `cache_path(root, home, entry.path)`；父目录不存在先建；`Cached: {name}`。
- `复制文件路径`：`ctx.copy_text(path)`，状态 `Path copied: {path}`；`将文件路径复制到终端`：`tab.conn.tx(path.as_bytes())`（不带回车），状态 `Path sent to terminal: {path}`。
- 非 Windows 的路径输入 Prompt 复用面板行内 Prompt，标题：`上传文件` / `下载到目录` / `选择用于打开文件的程序`。

- [x] **Step 1: 写失败测试**

```rust
#[test] fn properties_type_and_size_formatting() { … }
#[test] fn permission_window_fields_stay_in_sync() { … } // 直接测 Permission 往返 + apply 前状态
#[test] fn cache_path_keeps_home_relative_structure() { … } // 已由 T1 覆盖，这里测 app 选择 root
#[test] fn system_open_command_windows_quoting() { … } // 纯函数返回 (program,args)
```
把“程序+参数”拼装抽成 `fn open_command(path: &Path, program: Option<&Path>) -> (String, Vec<String>)` 便于测试。

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app sftp_props`
Expected: 编译失败。

- [x] **Step 3: 实现**

权限窗口的状态结构：
```rust
pub struct PermissionsWindow { pub tab_id: u64, pub entry: Entry, pub permission: Permission,
    pub rwx_text: String, pub octal_text: String, pub applying: bool }
```
每次绘制先从 `permission` 同步文本；文本编辑合法时更新 `permission`（避免反馈环）。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app`
Expected: 全部 ok。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): SFTP 属性/权限窗口与打开、缓存、路径动作"
```

**实施注记**：权限写回用 `set_metadata(permissions: Some(0o600))`（russh-sftp 4.0 wire 值，实测生效）；C# 注释「0644 上送 644 而非 420」是 SSH.NET 行为，不照抄。`launch_local`/`windows_start_arg`/`text_editor_program` 抽为纯函数（Windows `cmd /C start "" "<file>"` 空标题+转义引号，单测覆盖）；缓存根 `配置目录/remote-cache`，读满 `u64::MAX` 上限（不受查看器 1 MiB/10 MiB 限制，C# 同）。

---

### Task 9: 上传/下载对话框、demo 钩子与节流

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（文件选择、钩子、命令分发）
- Modify: `comtool-rs/crates/comtool-rs/crates/comtool-conn/src/sftp.rs`（节流见下）
- Create: `comtool-rs/deploy/capture-wp5.ps1`
- Create: `/tmp/opencode/verify-wp5-tests.ps1`
- Create: `/tmp/opencode/run-wp5-verify.py`

**Interfaces（钩子，仅在设置时生效，文档登记）：**
- `COMTOOL_RS_DEMO_OPEN=ssh:<key>`：首帧打开 SSH 会话（扩展 WP3 的 demo open）。
- `COMTOOL_RS_DEMO_SFTP=1`：首帧切到 `SshBrowser` 轨道页，并 `ensure_loaded`。
- `COMTOOL_RS_SFTP_PATH=/home/u/dir`：首帧面板导航到该目录。
- `COMTOOL_RS_SFTP_UPLOAD=<本地路径>[,<本地路径>…]`：连接就绪后自动发起上传。
- `COMTOOL_RS_SFTP_DOWNLOAD=<远端路径>|<本地目录>`：连接就绪后自动下载。
- `COMTOOL_RS_SFTP_VIEW=<远端路径>`：自动打开该文件（图片/文本按分类）。
- `COMTOOL_RS_SFTP_PROPS=<远端路径>`、`COMTOOL_RS_SFTP_CHMOD=<远端路径>|<8 进制>`：打开对应窗口。
- `COMTOOL_RS_SFTP_CONFLICT=<Overwrite|Skip|Rename|Cancel>`：冲突面板出现后自动应答一次（截图让传输继续）；不设 = 等手动点击（冲突面板截图场景）。
- `COMTOOL_RS_SFTP_SELECT=<远端路径>`：列表就绪后选中该条目（browser 截图的选中行）。
- `COMTOOL_RS_SFTP_THROTTLE_KBPS=<n>`：传输线程每块写完后按速率 sleep（仅测试；0/未设 = 不限速）。
- `COMTOOL_RS_SFTP_CANCEL_AFTER_MS=<n>`：传输开始 n ms 后自动取消（截图取消状态）。

**节流实现：** `RemoteFs`/`LocalFs` 包装层太绕；在引擎的复制循环里加可选 `throttle: Option<u32>` 字段（默认 None），由 `TransferOptions` 带入（`throttle_kbps: Option<u32>`），每复制一块计算应耗时并 `tokio::time::sleep`。生产路径不设置，行为不变。

- [x] **Step 1: 写失败测试**

- 引擎节流：`TransferOptions { throttle_kbps: Some(1024), … }` 复制 8 KiB 应至少耗时 ~7 ms（宽容断言 ≥ 5 ms，避免 CI 抖动）；不设节流时 < 5 ms 不强制。
- 钩子解析纯函数：`fn parse_pair(s:&str) -> Option<(String,String)>`（`|` 分隔，去空白）。
- `open_command` 已在 T8。

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-sftp throttle`
Expected: 编译失败。

- [x] **Step 3: 实现节流、钩子与文件选择**

Windows：上传 `rfd::FileDialog::new().pick_files()`；下载 `pick_folder()`；打开方式 `pick_file()`。Unix：行内 Prompt。
钩子在 `ComtoolApp::new`/首帧 `update` 中执行一次，顺序：demo open → SFTP tab → 导航 → 动作（等连接就绪后）。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test --workspace`
Expected: 全部 ok（无凭据的 live_sftp 跳过）。

- [x] **Step 5: 提交**

```bash
git add comtool-rs comtool-rs/deploy/capture-wp5.ps1
git commit -m "feat(rust): SFTP 上传/下载对话框、验收钩子与传输节流"
```

**实施注记**：钩子解析用 `split_once('|')` 内联实现（未单拆 `parse_pair` 纯函数，行为相同）；节流引擎与单测在 T2 已完成，T9 只加 env 读取（`COMTOOL_RS_SFTP_THROTTLE_KBPS`/`CANCEL_AFTER_MS`）。冲突自动应答需放在「就绪门槛」之前（门槛含 `!transferring`，冲突只在传输中出现）——实现时发现并修正。`capture-wp5.ps1` 的 10 场景与 `run-wp5-verify.py` 的断言（上传/下载哈希一致、冲突未应答不改远端、取消后半成品删除）见 T10 回填。

---

### Task 10: VM 构建、真实主机端到端、截图与文档回填

**Files:**
- Create: `comtool-rs/deploy/capture-wp5.ps1`（纯 ASCII + CRLF；session 1 经 schtasks）
- Create: `verify-wp5-tests.ps1`（`/tmp/opencode`）
- Create: `run-wp5-verify.py`（`/tmp/opencode`）
- Modify: `docs/superpowers/plans/2026-12-01-comtool-rust-m2-wp5.md`（回填）
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（M2 验收备注）

**场景与截图（1920×1080，落 `/tmp/opencode/vm-rust-artifacts/`）：**

1. `win-wp5-browser.png`：SSH 连 172.16.66.48，SFTP 面板列 `/home/zlgmcu/comtool-sftp-test`，五列 + 排序箭头 + 选中一行。
2. `win-wp5-upload.png`：上传 2 MiB 文件（节流 96 KB/s，约 6 s 后截图），进度条与 `Transferring …`。
3. `win-wp5-uploaded.png`：上传完成，状态 `1 uploaded`，远端文件列表可见。
4. `win-wp5-conflict.png`：再次上传同名文件，冲突面板显示 `… already exists as …` 与四按钮。
5. `win-wp5-download.png`：下载远端 2 MiB 文件（同样节流 96 KB/s），进度条。
6. `win-wp5-image.png`：打开远端 `photo.png` 的图片查看器。
7. `win-wp5-text.png`：打开远端 `hello.txt` 的文本查看器。
8. `win-wp5-permissions.png`：权限窗口（勾选态 + rwx + 八进制）。
9. `win-wp5-properties.png`：属性窗口。
10. `win-wp5-cancel.png`：传输中取消后状态 `0 uploaded, cancelled`，半成品已删。

**准备（Linux 172.16.66.48，验收前建、验收后删）：**
```
/home/zlgmcu/comtool-sftp-test/
  hello.txt          # 中文 + 英文 + 长行
  photo.png          # 800×600 生成图
  sub/nested.log
  empty.txt          # 0 字节
  big.bin            # 2 MiB 随机
  conflict.txt       # 与上传源同名
```
本地（VM）准备 `D:\Users\zhangrui\wp5-in\conflict.txt`（内容不同）与 `big.bin`（同尺寸不同内容，用于覆盖后校验）。

**验证脚本要点（照 WP4）：**
- 配置：`D:\Users\zhangrui\wp5cfg\config.json` 复制真实 config，保留 `sshSessions[0]` 并设 `ssh_key = C:\Users\zhangrui\.ssh\id_rsa`；`COMTOOL_AVALONIA_CONFIG_DIR=wp5cfg`。
- `verify-wp5-tests.ps1`：设置 `COMTOOL_SFTP_TEST_HOST=172.16.66.48`、`PORT=22`、`USER=zlgmcu`、`KEY=C:\Users\zhangrui\.ssh\id_rsa`，`cargo test --workspace`，40 分钟硬超时，输出 `TESTS-DONE`。
- `capture-wp5.ps1`：逐场景启动 app（`COMTOOL_RS_DEMO_OPEN=ssh:zlgmcu@172.16.66.48:22`、`COMTOOL_RS_DEMO_SFTP=1` 等），用 SW5 找 `COMTool (Rust)` 窗口、最大化；截图用逐顶层窗口 `PrintWindow` 合成到 1920×1080 画布（会话锁屏时 `CopyFromScreen` 只能拍到锁屏）；每场景结束 `taskkill /f /im comtool-app.exe`。
- `run-wp5-verify.py`：仿 `run-wp3/4-verify.py`，sftp 上传脚本、schtasks 运行、等 `WP5-DONE`、拉回截图与日志、SHA-256 校验、真实配置哈希前后不变。
- 验收断言：上传后远端文件 SHA-256 与源一致（经 SSH 在 Linux 侧 `sha256sum`）；下载后本地文件哈希与远端一致；冲突面板出现且取消后目标未被改写；查看器窗口标题/状态正确。

- [x] **Step 1: 本地全量测试通过**

Run: `cargo test --workspace`（如配置了 `COMTOOL_SFTP_TEST_*` 则连真实主机）
Expected: 全部 ok。

- [x] **Step 2: VM 构建与测试**

Run: `python3 tools/vm-rust-deploy.py source && python3 tools/vm-rust-deploy.py build`
Expected: `BUILD-DONE`；`verify-wp5-tests.ps1` 输出 `TESTS-DONE`，0 failed。

- [x] **Step 3: VM 截图与端到端**

Run: `python3 /tmp/opencode/run-wp5-verify.py`
Expected: `WP5-VERIFY-DONE`，10 张截图齐全，哈希一致。

- [x] **Step 4: 回填文档**

- 提交表、测试数（workspace suite 数与项数）、构建时间与 exe 大小；
- 端到端四类结论（浏览、上传、下载、查看器/权限/属性）；
- 截图清单与 SHA-256；
- 已知偏离（预登记 + 本轮新增）；
- 更新 WP3 计划中「SFTP 待办」若有；
- 路线图 M2 验收备注更新。

- [x] **Step 5: 提交与推送**

```bash
git add docs/superpowers/plans/2026-12-01-comtool-rust-m2-wp5.md docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md
git commit -m "docs(rust): M2-WP5 实施回填（真实 SFTP 主机、截图与偏离）"
git push origin feature/rust-port
```

---

## 验证矩阵

| 能力 | 单元测试 | 真实主机 / VM |
|---|---|---|
| 路径/权限/冲突命名/分类/缓存/passwd | T1 | — |
| 传输引擎（上传/下载/冲突/取消/上限） | T2（内存 FS） | T10 真实主机 |
| SFTP 连接与元数据映射 | T3 映射单测 | T10 / live_sftp |
| 流与增删改权限 | T4 live_sftp | T10 |
| 面板状态/排序/状态句 | T5 | T10 截图 |
| 侧栏轨道与渲染 | T6 纯函数 | T10 截图 |
| 图片/文本查看器 | T7 解码单测 | T10 截图 |
| 属性/权限/打开/缓存/送路径 | T8 | T10 截图 |
| 上传/下载对话框与钩子 | T9 | T10 截图 |
| VM 全量 | T10 | — |

## 已知偏离（预登记）

1. **远程监控底栏**：C# SFTP 面板底部有「远程监控」开关，属 M4 状态栏监控；WP5 不显示该底栏，M4 接入。
2. **图标字体**：C# 工具条/文件行用 FontAwesome 字形；Rust 无图标字体，用文本符号（`↻ ↓ ↑ ＋ ✎ ✕ ⚙`）与目录 `/`、链接 `@` 标记；不可渲染时退英文短标签。
3. **查看器窗口形态**：C# 为独立系统窗口；Rust 用 egui 独立 viewport（`show_viewport_immediate`，操作系统级子窗口，与服务器管理窗口同口径）。比计划草稿的应用内浮动窗口更接近 C#。
4. **上传选择**：C# 仅系统文件对话框（多选文件）；Rust Windows 同；Unix 用路径输入框（与 Zmodem 的既有非 Windows 处理一致）。
5. **目录上传**：C# 对话框只选文件，但传输引擎支持目录；Rust Unix 路径输入允许目录，Windows 仍只选文件（保持 C# 入口）。
6. **图片格式**：jpg/jpeg/png/gif/bmp/webp/tiff/tif 可解码；svg/ico 与 C# 一样回退系统默认程序。
7. **权限窗口写回**：C# 在窗口内 await 并显示「正在修改权限...」；Rust 用命令回复轮询，标题同样先变，回复后关窗；失败只写状态栏，窗口仍关（与 C# 同）。
8. **退出码/错误文本**：SFTP 错误文本来自 russh-sftp（英文），C# 来自 SSH.NET，措辞可能不同；状态前缀（`Listing failed:` 等）逐字对齐。
9. **大小列**：照 C# 以 KB 向上取整显示；属性窗口用 B/KB/MB 两位小数。
10. **真实板端/串口无关**：SFTP 只走网络；串口文件传输由 WP4 Zmodem 负责。

## 实施回填

执行日期 2026-12-02。T1–T10 全部完成。

### 提交表

| 任务 | 提交 |
|---|---|
| T1 领域层（路径、权限、条目、冲突命名、分类、缓存） | `924de09` |
| T2 文件系统抽象 + 传输引擎；T3/T4 SFTP 连接与远端适配 | `1f40c95` |
| T5 面板状态机 | `f853ab7` |
| T6–T8 侧栏渲染、查看器、属性/权限窗口与应用接线 | `c49f03a` |
| T9 上传/下载对话框、验收钩子、节流 | `c161b35` |
| 钩子消费后摘除、侧栏宽度 | `c20fd0f` |
| 就绪标记后补切浏览器页 | `6664a85` |
| 下载截图等文件落定再结束场景 | `01c8459` |
| 列表固定列对齐、选中行背景、权限列加宽；截图改 `PrintWindow` 合成 | `af1cd7e` |
| GUI 窗口子系统；验收页常驻；就绪标记；下载目标改目录 | `7fa2720` |
| 状态行、进度条、冲突面板固定到面板底部 | `ad53fb2` |
| 传输/读取结果接收端提前 `take` 导致完成事件丢失 | `ddd76e0` |
| 连接成功后清空 `SFTP connecting…` | `9eaea0b` |
| 查看器状态栏固定底部；冲突时状态行不重复消息 | `afe4fb6` |

### 测试与构建

VM（Windows Server 2019）`cargo test --workspace`，`live_sftp` 指向 `172.16.66.48:22`：

- 37 个测试目标（30 个测试二进制 + 7 个 doc-test），319 项通过，0 失败，0 挂起，无超时。
- 分项：`comtool-app` 76、`comtool-conn` 35（含 `live_sftp` 1）、`comtool-sftp` 46、`comtool-core` 37、`comtool-servers` 32、`comtool-term` 23、`comtool-zmodem` 70。Windows 下 `comtool-sftp` 为 46、`comtool-core` lib 为 11：`local.rs` 的 Unix 权限用例与 `cred.rs` 的非 Windows 凭据用例按 `cfg` 不编译（Linux 对应 47、12）。
- `live_sftp_end_to_end` 覆盖：连接与 home、0 B/中英混排/64 KiB 三文件上传、列表名称/大小/权限/属主核对、读回比对、rename、chmod 0600、下载比对、2 MiB 覆盖上传两轮后读回。全程 1.88 s。
- 本机 Linux：`comtool-app` lib 69 项、`comtool-sftp` 47 项通过；`cargo clippy -p comtool-app --all-targets` 无新增告警。

构建：release 增量重编 `comtool-app` 18–58 s（最后一次 58 s，含源码同步与日志回收）；`comtool-app.exe` 26,560,512 字节（25.3 MiB），部署到 `C:\Users\zhangrui\COMTool-Rust\`。GUI 以窗口子系统链接。

### 端到端（`run-wp5-verify.py`，11 项断言全 True）

| 场景 | 结果 |
|---|---|
| 浏览 | 连 `172.16.66.48:22`，列 `/home/zlgmcu/comtool-sftp-test`；六个条目与上级行、五列对齐、选中行高亮、排序可用 |
| 上传 2 MiB | 限速 96 KB/s，6 s 时进度 31%、状态 `Transferring big.bin`；18 s 后 `1 uploaded`，列表刷新为 2048 KB 与新修改时间 |
| 冲突 | 黄底面板显示 `D:\Users\zhangrui\wp5-in\conflict.txt already exists as /home/zlgmcu/comtool-sftp-test/conflict.txt`，四按钮、新名称预填 `conflict (1).txt`、两个勾选；不应答时远端目标未改 |
| 下载 2 MiB | 限速 96 KB/s，进度可见；本地文件 SHA-256 `319FA146…DAB05C`，与上传源一致 |
| 图片查看 | `photo.png`（640×480）打开为「图像查看」，状态 `photo.png   4093 B` |
| 文本查看 | `hello.txt` 打开为「文本查看」，状态 `hello.txt   1122 B`，不折行、可滚动 |
| 权限 | `Permissions for "hello.txt"` 预置 600，勾选与八进制联动；应用后远端为 0600，其他文件未受影响 |
| 属性 | `文件属性: photo.png`，名称/路径/类型/大小/修改时间/权限/属主齐全 |
| 取消 | 2 s 后自动取消，状态 `0 uploaded, cancelled`，半成品已删（`cancel_removed_partial`） |
| 配置 | 真实 `config.json` 与 `wp5cfg\config.json` 前后 SHA-256 不变（`520c04d8…`、`cf64b6e6…`） |

### 截图

位于 `/tmp/opencode/vm-rust-artifacts/`，1920×1080，单张 95–140 KB。

| 文件 | 内容 | SHA-256 |
|---|---|---|
| `win-wp5-browser.png` | 浏览器列表与选中行 | `e63f7604e6a7d29298e6c2c8da08e416c36083077acc34a206a9b5ef6fec1f88` |
| `win-wp5-upload.png` | 上传进度 31% 与 Cancel | `360a92126e404abd0af1fc6811f2babd14f2fafbb2b7f0e4610cfbf31b5eb19a` |
| `win-wp5-uploaded.png` | 上传完成 `1 uploaded` | `8d1f9f33a0e69377b3b4c295ba2b548eb7f3e951dd323524621e6542b75fd7a3` |
| `win-wp5-conflict.png` | 冲突面板与四个应答按钮 | `d7007bf376f99b341bd63e3f5b5d18dcf9d6db4486d7232842438f3c8d73f14a` |
| `win-wp5-download.png` | 下载进度 31% | `3c32e29d0950344962655b25730d69323a742a96cdc9795506ea01ab0d1a7ce8` |
| `win-wp5-image.png` | 图片查看器 | `32040c3e6e54bac86a6afed088918639212d058b251eb16dc100648033a05121` |
| `win-wp5-text.png` | 文本查看器 | `b0ac8a5520a0033077d66fb5d83b0e3c9577b3754f1aa7b1ab7319c214486c16` |
| `win-wp5-permissions.png` | 权限窗口（600） | `3497e599e91d42a3756bcd5a364779926e823e246ed96f39ed46add98ab10011` |
| `win-wp5-properties.png` | 属性窗口 | `139593d6cdfcb79ba7e0f183b3bebcf7e9449499f809eebf964e9ca3d918802d` |
| `win-wp5-cancel.png` | 取消后状态与清理 | `65cda07e655635d8c1fa463395ac7054591ac9d6a41dca253095f7dbc683c46b` |

### 问题与修复

1. 状态行、进度条、冲突面板不可见：列表 `ScrollArea::auto_shrink([false, false])` 占满剩余高度，按原顺序布局时状态行落在可视区之外。改为先布局底部面板（`ad53fb2`）。
2. 大文件传输完成事件丢失：`poll()` 先用 `self.transfer_rx.take()` 再 `try_recv()`，结果未到的帧丢掉接收端，界面永久停在传输中、列表不刷新；查看器读取同理。改为取到结果才置 `None`，并补两个回归测试（`ddd76e0`）。
3. 连接成功状态行残留 `SFTP connecting…`（`9eaea0b`）。
4. 文本查看器状态栏被滚动区挤出窗口（`afe4fb6`）。
5. 锁屏会话下 `CopyFromScreen` 只能拍到锁屏：改为逐顶层窗口 `PrintWindow` 后合成；控制台子系统额外产生的黑窗改用窗口子系统消除（`af1cd7e`、`7fa2720`）。
6. 截图脚本三处错误：下载目标参数传成完整文件路径（引擎按目录落盘，文件永不出现）、下载检查早于文件落定、PowerShell 变量名大小写遮蔽（`01c8459`、`af1cd7e`、`7fa2720`）。
7. 验收钩子消费完后侧栏回退，补切浏览器页可能错过时机：钩子期间固定该页并写就绪标记（`6664a85`、`7fa2720`）。

### 本轮新增偏离

11. **窗口子系统**：Rust 主程序按 `windows_subsystem = "windows"` 链接，与 C# 的 WinExe 一致。默认控制台子系统会多一个标题为 exe 路径的黑窗，遮挡截图且任务栏多一项；调试输出改走 stderr 重定向文件。
12. **状态与冲突面板位置**：C# 用 Grid 固定行；Rust 用 egui 底部面板（`Panel::bottom`）实现，原因见问题 1。外观与行为一致。
13. **查看器状态栏**：同样用底部面板固定，避免文本滚动区占满高度。
14. **截图方式**：锁屏会话无法用 `CopyFromScreen`，改为 `PrintWindow(hwnd, hdc, 2)` 逐窗口绘制到 1920×1080 画布；跳过 `ConsoleWindowClass` 与无标题窗口。截图为合成结果，非屏幕拷贝。
15. **时间格式**：为避免引入日期库，Unix 用 `localtime_r`、Windows 用 `FileTimeToLocalFileTime` + `FileTimeToSystemTime`；1970 年前时间与极端时区未逐项比对。
16. **冲突面板标签**：Rust 在改名输入框前加「新名称:」标签，C# 无标签；功能相同。

预登记偏离 1–10 不变，其中远程监控底栏仍留 M4。
