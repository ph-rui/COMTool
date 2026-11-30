# COMTool Rust M1 实施计划（终端核心）

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 `comtool-rs/` workspace 里实现 M1：串口 + SSH 终端核心（仿真、CJK 对齐达标、多 tab、配置互通、自检门）。

**Architecture:** 4-crate workspace：`comtool-core`（配置/凭据，纯逻辑）→ `comtool-term`（alacritty_terminal 封装 + 帧绘制模型 + CJK 居中算法，headless 可测）→ `comtool-conn`（串口/SSH 连接层）→ `comtool-app`（eframe/egui 应用）。终端数据单一路径：连接 → mpsc → `Term::write` → 每帧直接读 grid 渲染，无帧快照。像素级自检用 CPU 光栅化（与 UI 共用同一 FrameDraw），不依赖 GPU。

**Tech Stack:** Rust 1.100.1（pin），edition 2024；alacritty_terminal 0.26（`pub use vte`）、eframe 0.37（`system_fonts` feature）、egui 0.37、serialport 4.10、russh 0.65、tokio 1.54、fontdb 0.24、ab_glyph 0.2.32、ttf-parser 0.25、image 0.25、serde/serde_json 1、dpapi（windows）、thiserror 2。

**Spec:** `docs/superpowers/specs/2026-11-30-comtool-rust-m1-design.md`（验收判据 §4、里程碑 §5 以 spec 为准）

## Global Constraints

- 分支 `feature/rust-port`；每个 Task 一个 commit，message 中文 + `feat(rust):`/`test(rust):`/`build(rust):` 前缀（沿用仓库风格）。
- 代码目录 `comtool-rs/`（仓库顶层，与 `avalonia/` 平级）；`rust-toolchain.toml` pin `1.100.1`；`edition = "2024"`。
- 本地环境：`export PATH=$HOME/.cargo/bin:$PATH`；开发机无 GUI → `XVFB_BIN=/tmp/opencode/xvfb-deb/usr/bin/Xvfb`、`WM_BIN=/usr/bin/mutter`（Xvfb :99 1280x800）。
- 依赖许可：仅 MIT/Apache/BSD（spike 步逐 crate 核对）；russh 若非兼容许可 → 换 `ssh2` crate 并在 commit message 注明。
- `comtool-term` 不依赖 eframe/egui（纯数据，headless 可测）；`comtool-conn` 不依赖 UI。
- raw4 自检数据：从 `avalonia/src/COMTool.App/Views/MainWindow.axaml.cs` 的 `R76Raw4ZlibB64` const（11792 字符，zlib+base64，127489B 剥离 ?2026 后流）复制，保持两线同一数据源。
- 对齐判据（spec §4.1）：`Aligned` ⟺ |CJK ink 中心 − 行中心| ≤ 1.5px 且 底差 ∈ [2.0, 4.5]；`Native` ⟺ 底差 ≥ +4.5 且 顶差 ≥ +2。ink 阈值 lum>102，边框列剔除（连续竖线列 ink 高 ≥ 0.9×行高）。
- 几何基准（VM 雅黑 14.5px）：charW=7.972、charH=16.978、基线≈行顶+11；C# 线实测偏移态 底差 +3/中心 ±0.5，原生位 底差 +5/顶差 +2/+3。

## Review Focus

1. **宽字符落最后一列的换行**（CJK 在第 100/119/124 列边界）→ 不得拆对、不得错位：Task 3 `test_wrap_wide_at_edge`。
2. **全屏 TUI 爆发流**（raw4 130KB、189 帧，含 ?1049h/alt 屏）→ 末屏逐格与 golden 一致：Task 3 `test_raw4_replay_golden` + Task 10 像素门。
3. **会话中途 resize**（100→124→100 列）→ reflow 正确、无花屏/卡死：Task 3 `test_resize_midstream` + Task 8 手动冒烟。
4. **SSH 会话中途断连**（对端 kill）→ 状态变 Closed、tab 标灰、可重连、无挂死：Task 9 `test_ssh_drop`。
5. **DPAPI 密码不可解**（blob 属别的 Windows 账户/损坏）→ 返回 Err，UI 弹手动输入，不崩：Task 2 `test_dpapi_garbage`。

---

### Task 1: Workspace 脚手架 + 本地冒烟（M1.0 前半）

**Files:**
- Create: `comtool-rs/Cargo.toml`（workspace，members 4 crate）、`comtool-rs/rust-toolchain.toml`（`channel = "1.100.1"`）、`comtool-rs/.gitignore`（`target/`）
- Create: `comtool-rs/crates/comtool-{core,term,conn,app}/` 各自 `Cargo.toml` + 最小 `src/lib.rs`（app 为 `src/main.rs`）
- Test: `comtool-rs/crates/comtool-app/tests/smoke.rs`（编译级，`cargo test` 可过）

**Interfaces:** 无（脚手架）。依赖按 spec §2 版本写入各 crate（core: serde/serde_json；term: alacritty_terminal/fontdb/ab_glyph/ttf-parser/image/thiserror；conn: serialport/russh/tokio；app: eframe/eframe features=["system_fonts"] + 三个兄弟 crate）。

- [x] **Step 1: 建 workspace 与 4 个空 crate**，`cargo check` 通过。
- [x] **Step 2:** app 写最小 eframe main：窗口 1024×768 标题 "COMTool (Rust)"，窗口内画一行文本 `你好，COMTool Rust — 123 abc`；`cargo run -p comtool-app`。
- [x] **Step 3: 本地 headless 冒烟**：Xvfb :99 + mutter，`timeout 15 cargo run -p comtool-app`，进程存活 15s 被 timeout 杀掉（exit 124 = 渲染循环存活，无 panic/崩溃日志）= PASS。
- [x] **Step 4: 依赖许可核查**：`cargo tree -e normal --depth 1`，记录每个直接依赖许可到 `comtool-rs/LICENSES.md`；发现非 MIT/Apache/BSD 的（重点 russh）当场换方案（ssh2）并记入 commit message。
- [x] **Step 5: Commit** `feat(rust): M1.0 workspace 脚手架 + eframe hello（本地 headless 冒烟过）`

### Task 2: comtool-core 配置（TDD）

**Files:** Create `comtool-rs/crates/comtool-core/src/{lib.rs,config.rs,cred.rs}`、`tests/config_roundtrip.rs`、`tests/fixtures/config-sample.json`（从用户真实 config.json 脱敏：保留 serialSessions/sshSessions/unknown 字段各 1 条，密码用固定 DPAPI 测试 blob）

**Interfaces:**
```rust
pub struct AppConfig { pub version: u32, pub skin: String, pub locale: String,
    pub encoding: String, pub serial_sessions: Vec<SerialSession>,
    pub ssh_sessions: Vec<SshSession>, #[serde(flatten)] pub extra: Map<String, Value> }
pub struct SerialSession { pub port, name: String, pub serial: SerialParams, pub updated: i64 }
pub struct SerialParams { pub port: String, pub baudrate: u32, pub bytesize: u8,
    pub parity, stopbits, flowcontrol: String, pub rts, dtr: bool }
pub struct SshSession { pub key, host, alias, user, ssh_key: String,
    pub port: u16, pub passwd_enc: String, pub monitor: bool, pub updated: i64 }
pub fn load_config(path: &Path) -> Result<AppConfig, ConfigError>   // 未知字段进 extra
pub fn save_config(path: &Path, &AppConfig) -> Result<(), ConfigError> // extra 原样合并回写，保持缩进 4 空格（C# 风格）
pub fn decrypt_password(b64: &str) -> Result<String, CredError>    // win: dpapi CryptUnprotectData；非 win: Err(NotSupported)
pub fn encrypt_password(plain: &str) -> Result<String, CredError>  // 同上对称；非 win: Err
```

- [x] **Step 1: 失败测试** `config_roundtrip.rs`：fixture 读入 → 断言字段值；`extra` 保留未知顶层键（如 `networkScan`）；save 后字节级再 load 无损；`test_dpapi_garbage`：`decrypt_password("AAAA")` 在 Windows 返回 Err（Linux 上返回 Err(NotSupported) 也 PASS）。
- [x] **Step 2:** 确认失败（编译错误/断言失败）。
- [x] **Step 3: 实现** config.rs（serde，字段名与 C# JsonPropertyName 完全一致）+ cred.rs（`#[cfg(windows)]` dpapi crate；其他平台返回 Err）。
- [x] **Step 4:** `cargo test -p comtool-core` 全绿。
- [x] **Step 5: Commit** `feat(rust): M1 comtool-core 配置模型（与 C# config.json 双向兼容）`

### Task 3: comtool-term 仿真核心 + raw4 回放 golden（TDD，M1.1）

**Files:** Create `comtool-rs/crates/comtool-term/src/{lib.rs,term.rs,keys.rs,selftest.rs}`、`tests/raw4_replay.rs`、`tests/keys.rs`；从 C# 复制 `R76Raw4ZlibB64` 到 `selftest.rs`（const）。

**Interfaces:**
```rust
pub struct Term { /* alacritty Term<VoidListener> + TermSize 私有封装 */ }
impl Term {
    pub fn new(cols: u16, rows: u16, scrollback: u32) -> Self;
    pub fn write(&mut self, bytes: &[u8]);                 // vte::Processor 驱动
    pub fn resize(&mut self, cols: u16, rows: u16);
    pub fn scroll(&mut self, lines: i32);                  // 回滚
    pub fn visible_lines(&self) -> Vec<Vec<Cell>>;         // 当前视口
    pub fn cursor(&self) -> (u16, u16, bool);              // (col, row, visible)
    pub fn size(&self) -> (u16, u16);
}
pub struct Cell { pub ch: char, pub width: u8, pub fg: u32, pub bg: u32, pub flags: u16 }
pub fn key_to_bytes(k: Key) -> Vec<u8>;
#[derive(PartialEq, Clone, Copy)] pub enum Key { Char(char), Enter, Backspace, Tab, Esc,
    Left, Right, Up, Down, Home, End, PgUp, PgDn, F(u8), Ctrl(char) }
```
说明：`alacritty_terminal::term::test::TermSize` 若不可见（cfg 门控），自建等价 struct 实现 `Dimensions`（3 方法，10 行）。Cell 颜色：alacritty `Color`（Ansi256/RGB）→ 统一转 0xRRGGBB（Ansi 索引按 xterm-256color 调色板表展开，表 256 项放 term.rs）。

- [x] **Step 1: 生成 golden 预言机**（防自证）：用 C# 侧 `COMTool.Terminal`（XTerm.NET 3.0.0 headless 封装）写一次性脚本回放同一 raw4 blob（119×37），dump 末屏每行文本到 `comtool-rs/crates/comtool-term/tests/golden/raw4_final.txt`，人工核对行 0（你好…探针对齐测…New session）/行 6-14（表格）/行 26（页脚）与 `dump-row1.py` 已知内容一致后固化。
- [x] **Step 2: 失败测试 `raw4_replay.rs`**：`test_raw4_final_screen`（119×37 新建 Term，按 4KB 块 replay 全部 189 帧，断言末屏 30 行文本与 golden 文件逐字一致）；`test_wrap_wide_at_edge`（100 列宽，写入使 CJK 落第 100 列 → 断言换行后宽字符成对、下屏第一格为空白格）；`test_resize_midstream`（100 列写 frames 1-138，resize 124，写 frames 139-189，断言表格行文本完整且无重复/丢失行）。
- [x] **Step 3:** 运行确认失败（模块不存在）。
- [x] **Step 4: 实现** term.rs（Term 封装 + Color 展开）+ keys.rs（键表：可打印 / Enter `\r` / Backspace `0x7f` / Tab / Esc / 方向键 `\x1b[A-D`（Ctrl→`1;5`、Alt→`1;2` 前缀码）/ Home `\x1b[H` / End `\x1b[F` / PgUp `\x1b[5~` / PgDn `\x1b[6~` / F1-F4 `\x1bOP..OS` / Ctrl+letter = c&0x1f）+ selftest.rs（base64+zlib inflate，`flate2` 加为 term crate dev-dependency… 实际用于 runtime 自检 → 正式依赖）。
- [x] **Step 5:** `cargo test -p comtool-term` 全绿（golden 已按 Step 1 固化）。
- [x] **Step 6: Commit** `feat(rust): M1.1 comtool-term 仿真核心 + raw4 回放 golden（XTerm.NET 预言机）+ 键映射表`

### Task 4: CJK 字体解析与垂直居中算法（TDD，M1.3 核心）

**Files:** Create `comtool-rs/crates/comtool-term/src/{fontmap.rs,cjk.rs,draw.rs}`、`tests/cjk_offset.rs`、`tests/draw.rs`

**Interfaces:**
```rust
// fontmap.rs
pub struct FontSet { /* fontdb Database + 主字体/回退字体的 ab_glyph::FontRef 缓存 */ }
impl FontSet {
    pub fn load_system() -> Self;                 // 主字体 Consolas(win)/等宽(linux)，CJK 回退 YaHei/Noto
    pub fn font_for(&mut self, c: char) -> &FontKey;  // 主字体有字形→主；否则 CJK 回退（含回退链扫描）
    pub fn metrics(&self, f: &FontKey) -> &FontMetrics; // ascent/descent/line_height（px@14.5 缓存）
}
pub struct FontKey { /* 字体字节指针 + face index + 名称 */ }
// cjk.rs
pub fn ink_center_em(face: &FontKey, glyph: u16) -> Option<f32>; // ab_glyph hbbh()→em，y 向下为正（相对基线）；失败 None
pub struct CjkOffset { /* HashMap<(u64 face_key, u16 glyph), f32>，只存成功值 */ }
impl CjkOffset { pub fn dy(&mut self, f: &FontKey, g: u16, size_px: f32, cell_h: f32, baseline_px: f32) -> f32 }
// draw.rs
pub struct GlyphDraw { pub ch: char, pub col: u16, pub row: u16, pub font: FontKey, pub dy: f32, pub fg: u32, pub bg: u32 }
pub struct FrameDraw { pub cols: u16, pub rows: u16, pub glyphs: Vec<GlyphDraw>,
    pub fills: Vec<(u16, u16, u16, u16, u32)>,          // bg 矩形 (x,y,w,h,color) 合并同行同色
    pub cursor: Option<(u16, u16)> }
pub fn build_frame(term: &Term, fonts: &FontSet, off: &mut CjkOffset) -> FrameDraw;
pub fn rasterize(frame: &FrameDraw, m: &RasterMetrics) -> image::RgbaImage; // CPU 光栅：glyph 用 ab_glyph rasterize 逐格合成
pub struct RasterMetrics { pub char_w: f32, pub char_h: f32, pub baseline_px: f32 }
```
对齐公式（与 C# `WideGlyphVerticalOffset` 同式）：`dy = (cell_h/2 − baseline_px) − ink_center_em × size_px`，仅 width==2 的格生效；`ink_center_em` 为 None → `dy=0` 且不写缓存。

- [x] **Step 1: 失败测试 `cjk_offset.rs`**：CJK 字体取仓库自带 `avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf`（测试 fixture 相对路径引用，与产品同一字体，免系统依赖；开发机无该文件时 skip）；`test_ni_dy`：「你」dy < 0（上移）且 |dy| ∈ [2.0, 4.5]px（14.5px 字号，cell 17px，与 C# 雅黑实测 −3.4px 同量级）；`test_no_zero_cache`：坏 face（截断字节）→ `ink_center_em` 返回 None 且 `CjkOffset` map 长度不变；`test_latin_dy_zero`：'W' 不查表、dy=0。
- [x] **Step 2:** 运行确认失败。
- [x] **Step 3: 实现** fontmap.rs（fontdb 枚举 → 按族名优先级选 Consolas/Microsoft YaHei UI/Noto Sans Mono CJK，TTC 用 `ttf-parser::Face::parse(data, idx)` 定位 CJK face，ab_glyph 从 slice 构建）+ cjk.rs + draw.rs（`build_frame` 遍历 `visible_lines()`：宽字符占 2 格、第二格 skip；bg 变化处切 fill 矩形）+ rasterize（每 glyph `ab_glyph::rasterize` 到 cell 位图，按 fg 色 alpha 合成到 bg）。
- [x] **Step 4:** `cargo test -p comtool-term` 全绿；**标定步**：打印当前环境（Linux Noto / 后 VM 雅黑）下「你/内/项」三字的 dy 值写入 commit message（与 C# 雅黑 −3.4px@14.5px 对照，偏差 >1px 需在 M1.3 排查光栅差异）。
- [x] **Step 5: Commit** `feat(rust): M1.3 CJK ink 居中算法（不缓存失败探针）+ FrameDraw/CPU 光栅`

### Task 5: comtool-conn 串口（TDD，M1.2）

**Files:** Create `comtool-rs/crates/comtool-conn/src/{lib.rs,serial.rs,conn.rs}`、`tests/serial_loopback.rs`

**Interfaces:**
```rust
// conn.rs
pub enum ConnStatus { Connecting, Open, Closed(String) }
pub trait Conn: Send {
    fn kind(&self) -> &'static str;               // "serial"/"ssh"
    fn rx(&self) -> &mpsc::Receiver<Vec<u8>>;
    fn tx(&self, bytes: &[u8]);
    fn resize(&self, cols: u16, rows: u16);       // 串口：no-op
    fn status(&self) -> ConnStatus;
    fn close(&mut self);
}
pub fn open_serial(p: &comtool_core::SerialParams) -> Result<Box<dyn Conn>, ConnError>;
pub fn list_serial_ports() -> Vec<(String, String)>; // (name, desc)
```

- [x] **Step 1: 失败测试**（仅 Linux CI 段）：用 `pty` crate 建 pty pair，`open_serial` 指向 slave 名（`/dev/pts/N`，serialport 可按路径打开），主端写 `b"hello\r\n"` → 3s 内 rx 收到；断连（drop 主端）→ status 变 Closed。Windows 上 `#[cfg_attr]` 跳过。
- [x] **Step 2:** 确认失败。
- [x] **Step 3: 实现** serial.rs：`serialport::new(name).baud_rate().data_bits().parity().stop_bits().flow_control().open()`，`set_dtr/set_rts`，独立读线程 `std::thread`（blocking read 4KB）→ `std::sync::mpsc`；错误 → status=Closed(msg)。
- [x] **Step 4:** `cargo test -p comtool-conn` 全绿。
- [x] **Step 5: Commit** `feat(rust): M1.2 comtool-conn 串口（pty loopback 测试）`

### Task 6: comtool-app 壳 + 终端控件（M1.2 后半）

**Files:** Create `comtool-rs/crates/comtool-app/src/{app.rs,term_view.rs,tabs.rs,sidebar.rs}`；`--selftest-smoke` 参数入口（main.rs）

**Interfaces:**
```rust
// app.rs
pub struct ComtoolApp { tabs: Vec<Tab>, active: usize, cfg: AppConfig, conn_tx: Vec<mpsc::Sender<Vec<u8>>> }
pub struct Tab { pub id: u64, pub title: String, pub term: comtool_term::Term,
                 pub fonts: comtool_term::FontSet, pub off: comtool_term::CjkOffset,
                 pub scroll: i32, pub conn: Option<Box<dyn Conn>>, pub status: ConnStatus }
// term_view.rs
pub fn draw_term(ui: &mut egui::Ui, tab: &mut Tab, keys: &[egui KeyEvents]); // 消费 rx→term.write，keys→bytes→conn.tx
```

- [x] **Step 1: 实现** app 骨架：TopPanel tab 条（标题、×、+按钮：弹串口选择/SSH 参数小面板），CentralPanel = 活动 tab 的 term_view；`ctx.request_repaint()` 在每次 rx 有数据 / 连接状态变化时触发；窗口 resize → `term.resize` + `conn.resize`。term_view：按 FrameDraw 绘制（bg fill → glyphs → 光标块），滚轮 `term.scroll(±3)`，Ctrl+C 复制选区（M1 选区=拖拽框，存 cell 区间），Ctrl+V 粘贴。
- [x] **Step 2: `--selftest-smoke`（Linux headless 验收）**：Xvfb 下启动，用 `pty` pair 建伪串口（或本地 `sh` 子进程 pty），回放一段含 `echo 你好` 的脚本 2s，CPU 光栅化末屏 → 断言含「你好」且 CJK 行满足判据；再开第 2 个 tab、切回第 1 个 tab 断言屏内容保留（状态保留冒烟）→ 写 `smoke.png` → exit 0/2。命令：`Xvfb :99 & mutter & timeout 60 target/debug/comtool-app --selftest-smoke`，Expected: exit 0 + `smoke.png` 存在。
  注：UI 路径字体走 eframe `system_fonts`（同族 YaHei/Noto），dy 由 comtool-term 的 ab_glyph 探测给出（同一字体文件、同一公式）；像素门以 CPU 光栅自检为准（§Task 9），GPU 路径一致性靠 T10/T11 截图目视 + 自检打印的 metrics 对照。
- [x] **Step 3: Commit** `feat(rust): M1.2 app 壳（tab/终端控件/键输入/滚动/选择复制）+ smoke 自检`

### Task 7: SSH 连接（TDD，M1.4）

**Files:** Create `comtool-rs/crates/comtool-conn/src/ssh.rs`、`tests/ssh_local.rs`

**Interfaces:**
```rust
pub struct SshParams { pub host: String, pub port: u16, pub user: String,
    pub passwd: String, pub key_path: String /*空=仅密码*/ }
pub fn spawn_ssh(p: SshParams) -> Result<(Box<dyn Conn>, tokio::runtime::Handle), ConnError>;
```
实现要点：后台线程持有 `tokio::runtime::Runtime`；`russh::client::connect` → auth（passwd 优先，失败试 key_path）→ 开 session channel → `pty_req(term="xterm-256color", cols, rows)` → `shell`；读循环 `chan.read` → mpsc；`resize()` → `chan.window_change`；断开 → status=Closed("ssh: ...")。

- [x] **Step 1: 失败测试 `ssh_local.rs`**：开发机若有 sshd（`ssh -V` 在）→ 起 `--selftest-ssh` 子进程连 `127.0.0.1`（测试专用低权限用户/密钥，fixtures 里生成 ed25519 密钥对）：断言 `echo hello_cjk 你好` 回显到达、resize 后远端 `tput cols` 反映新值、`kill sshd-session` 后 5s 内 status=Closed。无 sshd → 测试 skip（CI 门在 M1.5 由 VM/实机覆盖）。〔实际：进程内直调 `open_ssh` 而非子进程；密钥对由测试运行时 ssh-keygen 生成，公钥临时装入 authorized_keys，测试结束还原〕
- [x] **Step 2:** 确认失败/跳过状态正确。
- [x] **Step 3: 实现** ssh.rs（russh handler 实现；协商失败/认证失败 → ConnError 带原因）。
- [x] **Step 4:** `cargo test -p comtool-conn --test ssh_local` 通过或 skip（输出明确标注）。
- [x] **Step 5: Commit** `feat(rust): M1.4 russh 终端（pty-req/window-change/断线状态）`

### Task 8: 配置接入 + 会话侧栏（M1.4）

**Files:** Modify `comtool-app/src/{main.rs,sidebar.rs,app.rs}`

- [x] **Step 1:** 启动读 config（`--config <path>` 或默认路径 `%APPDATA%/COMTool-Avalonia/config.json` / `~/.config/comtool-avalonia/`）；侧栏列出 serialSessions（COM 名+名称）与 sshSessions（alias/host），点击 → 开 tab（串口直连；SSH 用 `decrypt_password`，失败 → 弹输入框，输入后仅存内存不写盘）。
- [x] **Step 2:** 新建会话：`+` → 选串口（list_serial_ports 下拉 + 参数）或 SSH（host/user/pass/key 表单）→ 连接并保存回 config（save_config 保留 extra）。〔实际：表单为 host/port/user/password，key 字段随会话配置读取使用〕
- [x] **Step 3: 测试**：`tests/config_ui.rs`（headless）：load fixture → 断言侧栏模型里出现 fixture 会话条目；保存新会话 → 文件 extra 字段仍在。〔4 例：侧栏条目/SSH 保存保留 extra/同 key upsert/串口按 port 去重〕
- [x] **Step 4: Commit** `feat(rust): M1.4 配置接入 + 会话侧栏 + 新建会话`

### Task 9: 像素自检 `--selftest-replay-raw4`（M1.3 验收门，TDD）

**Files:** Create `comtool-rs/crates/comtool-app/src/selftest_raw4.rs`；`tests/replay_pixel.rs`（comtool-term 层）

**Interfaces:**
```rust
// comtool-term/selftest.rs
pub fn replay_raw4(term: &mut Term, chunk: usize, /*33ms 节奏由调用方控*/) -> Result<(), ReplayError>;
pub struct RowMetric { pub row: u16, pub cjk_top: f32, pub cjk_bot: f32, pub lat_top: f32,
    pub lat_base: f32, pub top_diff: f32, pub bot_diff: f32, pub center_off: f32, pub state: CjkState }
pub enum CjkState { Aligned, Native, Uncertain, NoCjk }
pub fn measure_rows(img: &RgbaImage, cols: u16, char_w: f32, char_h: f32, baseline_px: f32) -> Vec<RowMetric>;
```
判据 = Global Constraints 对齐判据（**不用** C# 的 topRel 单指标）。

- [x] **Step 1: 失败测试** `replay_pixel.rs`：CPU 光栅化 raw4 末屏（119×37，Linux Noto）→ `measure_rows` → 断言所有含 CJK 行 `state != Native`（硬门），并注入已知坏例 → 判据必须检出。〔实际偏差：① 列分类用终端网格（宽字符=CJK、制表线=边框）+ 像素取 ink 顶底——纯像素墨高法实测误判 Q/p 等带 descender 拉丁字符与细制表线；② Noto 基线≈行高 80%，对齐行底差≈0 判 Uncertain，故 Aligned 计数断言仅在 Windows 雅黑几何（基线-行高差≥5.5px，Native 窗口可达）下启用，Linux 侧硬门 = 无 Native + 全部 CJK 行 |中心偏差|≤1.5px；③ 坏例用 dy+4px（Noto 下 dy=0 偏移仅 ~0.85px 达不到 Native 窗口），雅黑几何下断言 Native〕
- [x] **Step 2:** 确认失败（函数不存在）。
- [x] **Step 3: 实现** `measure_rows` + app 的 `--selftest-replay-raw4`：headless 跑完 → 打印字体族名/charW/charH/baseline_px → 打印逐行指标 → 写 `raw4-cjk.png` → 有 Native 行 exit 2，否则 exit 0。
- [x] **Step 4:** Linux `cargo test -p comtool-term --test replay_pixel` + `cargo run -p comtool-app -- --selftest-replay-raw4` 全过。〔Linux 实测：8 个 CJK 行，无 Native，|中心偏差|≤0.5px〕
- [x] **Step 5: Commit** `test(rust): M1.3 raw4 像素自检（中心/底差双判据 + 坏例自检）`

### Task 10: VM 部署与 VDI 渲染验证（M1.0 后半 + M1.5 打包前置）

**Files:** Create `comtool-rs/deploy/{setup-vm-rust.ps1, build-vm.ps1, screenshot.ps1}`；`tools/vm-rust-deploy.py`（paramiko，复用 r76/r77 部署脚本骨架）

- [x] **Step 1:** VM 装 rustup（`rsproxy.cn` 镜像或官方，minimal profile + x86_64-pc-windows-msvc），`cargo --version` 进 `setup-vm-rust.ps1` 日志。〔实际：VM 已有 rustup 1.29.3 / rustc 1.100.0 stable-MSVC，无需安装；static.crates.io 不可达，`setup-vm-rust.ps1` 写入 rsproxy-sparse 镜像配置；版本信息进 setup 日志〕
- [x] **Step 2:** `build-vm.ps1`：`cargo build --release`（首次全量编译预计 15-40min，记录 wall time；超 40min 则改 Linux 交叉编译 gnu target 路线）。〔实际：两次构建失败后定位——① russh 传递依赖 aws-lc-sys 需 NASM（VM 无），设 `AWS_LC_SYS_PREBUILT_NASM=1` 用 crate 自带 MSVC 预编译 .obj 规避；② SSH 会话无 vcvars，link.exe 不在 PATH，`build-vm.ps1` 经 vswhere 定位并加载 vcvars64.bat；③ edition 2024 要求 `unsafe extern`（DPAPI 块，仅 Windows 编译路径，Linux 侧从未暴露）。最终 release 增量 wall 57s，BUILD-DONE，exe 21,079,552B；全量未单独计时，未触 40min 上限〕
- [x] **Step 3:** 拷到 `C:\Users\zhangrui\COMTool-Rust\`，启动 hello 窗（Task 1 版本即可，或当前 main），`screenshot.ps1` 截屏（PowerShell System.Drawing CopyFromScreen 窗口区域）拉回本机。〔实际：exe 部署到位；`--selftest-smoke`/`--selftest-replay-raw4` 在 VM headless 跑过（系统字体 Consolas + 微软雅黑）。CopyFromScreen 自动截图三条路线全部受阻于 VDI 环境：SSH 会话（session 0）wgpu `Surface::configure: Invalid surface`；glow 需 OpenGL ≥2.0 而该 VDI 虚拟显示仅 1.1；计划任务进 session 1 后 GUI 脚本挂起。改由 CPU 光栅 PNG + 用户桌面人工确认（见 Step 4）〕
- [x] **Step 4: 判定**：窗口可见、无花屏、中文「你好」正常 → PASS 进 Task 11；wgpu 失败 → 切 `glow` 后端重试 → 仍失败则升级向用户报告（风险表第 1 条）。〔实际：自动截图三路线受阻于 VDI 无头会话（session 0 wgpu Invalid surface；glow 需 OpenGL≥2.0 而虚拟显示仅 1.1；计划任务 GUI 脚本挂起），按风险表升级用户人工确认——用户在 VDI 桌面双击 exe，窗口正常打开、UI 可见（用户已反馈界面内容），判定 PASS；CPU 光栅 raw4-cjk.png（雅黑）0 Native、6/7 可判行 Aligned〕
- [x] **Step 5: Commit** `build(rust): M1.0 VM rustup + win-x64 构建 + VDI 渲染验证`

### Task 11: 实机验收 + M1 收尾（M1.5）

**Files:** `comtool-rs/README.md`（含 4.1.7 反编译史披露、与 C# 版关系、M2 路线）；`docs/superpowers/plans/` 下本文件勾选回填

- [ ] **Step 1:** VM 上 `--selftest-replay-raw4 --cols 119 --rows 37`（雅黑路径）→ 15 个 CJK 行全 Aligned（spec §4 硬门），PNG 拉回 PIL 复核。
- [ ] **Step 2:** 打包 zip（exe + 说明），`comtool-rs-win-x64.zip`；部署目录与 C# 版并存。
- [ ] **Step 3: 用户验收清单**（知会用户后执行）：① 串口连 rk3588 跑 top/htop/vim；② SSH 连 172.16.66.48；③ 重跑「查看 Linux 版本信息」看表格对齐（= 原始 bug 场景）；④ 用 C# 版读回同一 config.json 验证字段不丢。
- [ ] **Step 4:** 回填 PLAN（docs/superpowers/PLAN 或新文档 `docs/superpowers/plans/2026-11-30-comtool-rust-m1.md` 状态表）+ commit + push。
- [ ] **Step 5:** M1 出口判定：spec §4 五条全过 → 宣布 M1 完成，启动 M2 spec（另行 brainstorming）。

---

## 执行顺序与依赖

T1 → T2 ∥ T3 → T4 →（T5 ∥ T6）→ T7 ∥ T8 → T9 → T10（可与 T4-T9 并行启动 VM 环境）→ T11。
T10 的 VDI 验证是全局最大单点风险，**尽早并行**：T1 完成本地冒烟后立即开始 T10 Step 1-2，不必等全部任务。
