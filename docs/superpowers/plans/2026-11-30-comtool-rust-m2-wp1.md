# M2-WP1 会话模型统一 + 新建会话对话框 实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rust 版侧栏/会话/新建对话框对齐 C# v0.01：单一「User sessions」分组列表（名称+参数副标题+状态点+右键打开/编辑/移除），新建对话框按类型完整表单（Serial 全参数 / SSH alias+keyfile+remember），config.json 读写保持双向兼容。

**Architecture:** 纯逻辑（显示规则 + config upsert/remove + 侧栏模型构建）下沉到 `comtool-core/src/session.rs` 与 `comtool-app/src/sidebar.rs`，全部 headless 可测（fixture config + `FontSet::load_system`，沿用 `tests/config_ui.rs` 的 `app_from_fixture` 模式）；egui UI（侧栏行/右键菜单/移除确认框/完整对话框）在 `comtool-app` 内实现，经 VM 三态截图 + 用户目视验收。Tab 增加 `session_id` 以支撑状态映射与"移除会话连带关 tab"。

**Tech Stack:** Rust 2024 / egui(eframe) 0.37 / serde / 现有 comtool-core|conn|term 四层；本 WP 不新增任何依赖。

**Spec:** `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（M2 范围第 9 条 + 验收线；侧栏细节见 §2.8）

## Global Constraints

- 依赖仅限 MIT/Apache/BSD；本 WP **不新增依赖**（SSH Key file 用文本框，不做文件浏览按钮——rfd 等新依赖留待后续）。
- config.json 与 C# 双向兼容：未知顶层/会话内字段经 `#[serde(flatten)] extra` 原样保留回写；写盘不得丢、不得改其他字段值。
- 归一化规则与 C# 一致：串口按 `port` 小写去重（存储保持原大小写）；SSH key = `{user}@{host小写}:{port}`，port 越界回落 22。
- 密码语义：remember=true 且密码非空 → 加密存入 `passwd_enc`；remember=false → 不改 `passwd_enc`，本次连接用内存临时密码（复用 T8 `ssh_prompt` 的"仅内存"通道）。
- UI 文案对齐 C#：侧栏标题 `User sessions`、分组 `串口`/`SSH`、行副标题 `115200 8N1`、右键菜单 `打开`/`编辑会话`/`移除会话`、移除确认问句 `Remove this serial session?`/`Remove this SSH session?`、确认钮 `Remove`；对话框标签 `Port/Baudrate/Databytes/Parity/Stopbits/Flow control/rts/dtr` 与 `Host/Port/User/Alias/Key file/Password/Remember password`（英文，同 C#）。
- 状态点颜色（同 C#）：idle `#90A4AE`、connecting `#1565C0`、open `#43A047`。
- 串口 Flow control 存储值必须用 C# 字符串：`None` / `XON/XOFF` / `RTS/CTS` / `DSR/DTR`（config 互认）。
- deploy `.ps1` 一律纯 ASCII（PS 5.1 CP936 陷阱）；VM 操作只动 `comtool-app.exe`，绝不碰 `COMTool.App.exe`。
- 中文文档措辞：严谨、去 AI 味、数字有出处。

## Review Focus

1. **用户真实 config.json（9 条串口 COM99…COM210 + 1 条 SSH 172.16.66.48 + 未知顶层字段）**：新侧栏按自然序显示、副标题正确、写回不丢未知字段。→ T1 圆转测试 + T7 用真实配置截图。
2. **SSH remember=false**：本次连接成功，config.json `passwd_enc` 不变。→ T5 单测（非 Windows 明文断言）。
3. **已存串口设备已拔除**（port 不在实时枚举）：行仍显示（detail 回落 None），点击 → tab 记录失败状态，不崩溃。→ T7 用户验收（COM99 等若不在实时列表即此场景）。
4. **CH344 多 USB 串口**（COM4210/4211/4212…）：Port 下拉全列出、可手动输入；`com99`/`COM99` 视为同一条（去重不重复）。→ T1 去重用例 + T7 VM。
5. **移除有打开 tab 的会话**：tab 一并关闭、连接释放（串口可立即重开）。→ T3 单测 + T7 用户验收。

---

### Task 1: comtool-core 会话规则 + config 操作（纯逻辑，TDD）

**Files:**
- Create: `comtool-rs/crates/comtool-core/src/session.rs`
- Modify: `comtool-rs/crates/comtool-core/src/lib.rs`（`pub mod session;` + `pub use session::*;`）

**Interfaces:**
- Consumes: `comtool_core::config::{AppConfig, SerialParams, SerialSession, SshSession}`；`std::time`（now_ms）。
- Produces（`comtool_core::session` 模块，全 pub）：

```rust
pub fn normalize_port_name(port: &str) -> String                       // trim + to_lowercase
pub fn normalize_ssh_port(port: u16) -> u16                            // 1..=65535，越界 → 22
pub fn ssh_key(user: &str, host: &str, port: u16) -> String            // "{user}@{host小写}:{port}"（user 原样 trim）
pub fn serial_connection_summary(p: &SerialParams) -> String           // "115200 8N1" / "460800 7E2 · RTS/CTS"
pub fn serial_detail(name: &str, port: &str, live_ports: &[(String, String)]) -> Option<String>
pub fn serial_row_title(port: &str, detail: Option<&str>) -> String    // "COM99 (detail)" 或 "COM99"
pub fn ssh_display_name(s: &SshSession) -> String                      // alias 非空 ? alias : host（均 trim）
pub fn ssh_detail(s: &SshSession) -> String                            // "{user}@{host}:{port}"
pub fn ssh_row_title(s: &SshSession) -> String                         // C# RowTitle 规则
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering             // 数字段按数值比较
pub fn upsert_serial_session(cfg: &mut AppConfig, params: &SerialParams) -> Option<usize>
pub fn remove_serial_session(cfg: &mut AppConfig, port: &str) -> bool
pub fn upsert_ssh_session(cfg: &mut AppConfig, host: &str, port: u16, user: &str,
                          alias: &str, keyfile: &str, passwd_enc: &str) -> Option<usize>
pub fn remove_ssh_session(cfg: &mut AppConfig, key: &str) -> bool
```

语义细则（C# 对齐）：
- `serial_connection_summary`：`{baud} {bytesize}{parity_char}{stopbits}`，baud≤0→115200、bytesize∉5..=8→8、parity 映射 None→N/Even→E/Odd→O/Mark→M/Space→S/其他→?；flowcontrol trim 后非空且 ≠"None"（不区分大小写）→ 追加 ` · {flowcontrol原值}`。
- `serial_detail`：name trim 非空且 ≠port（不区分大小写）→ Some(name)；否则 live_ports 按 port 不区分大小写命中 → Some(desc)（desc 非空时）；否则 None。
- `upsert_serial_session`：port trim 为空 → None。按 `normalize_port_name` 查已有：命中 → 更新 `serial`（**保留原 `serial.extra`**：`np.extra = 旧 extra`）、`name` 为空则置 port、`updated=now_ms`；未中 → push 新（name=port、extra 空）。返回下标。
- `upsert_ssh_session`：host/user trim 为空 → None；port 经 `normalize_ssh_port`；key=ssh_key。命中 → 更新 host/port/user/alias/ssh_key(passwd_enc 原样传入)/updated；未中 → push 新。`passwd_enc` 由调用方决定（core 不做加密，保持平台无关）。
- `natural_cmp`：切分数字/非数字交替段，数字段按 u64 数值比、非数字段按字节比；前缀耗尽按长度。

- [x] **Step 1: 写失败测试**（`session.rs` 文件内 `#[cfg(test)] mod tests`，纯 assert，不碰磁盘）

```rust
#[test] fn summary_default()        // 全默认 → "115200 8N1"
#[test] fn summary_full_flow()      // (460800,7,"Even","2","RTS/CTS") → "460800 7E2 · RTS/CTS"；"DSR/DTR" → "· DSR/DTR"
#[test] fn summary_fallbacks()      // baud=0→115200；bytesize=4→8；parity="Mark"→M；parity="weird"→?
#[test] fn detail_and_row_title()   // name≠port→Some(name)；name==port+live [("COM99","USB-CH340")]→Some(desc)（port 大小写不同 "com99" 也命中）；无→None；row_title 有/无 detail 两种
#[test] fn ssh_rules()              // ssh_key("root","Example.com",2222)=="root@example.com:2222"；normalize_ssh_port(0)==22、(70000)==22；display alias 优先；detail；row_title="lab (root@192.168.1.10:22)"，alias==detail 时只出 name
#[test] fn natural_order()          // "COM2"<"COM10"；"COM4210"<"COM4211"；"COM10">"COM9"；"a10b">"a9b"（数字段 10>9）
#[test] fn upsert_serial()          // 新建 idx；"com99" 二次 upsert 不新增且更新 baud；原 serial.extra 的 "customField" 保留；name 空→port
#[test] fn upsert_ssh()             // 新建；同 key 更新（alias/ssh_key/passwd_enc 更新，len 不变）；port 越界归 22 后与 22 同 key；passwd_enc 原样写入
#[test] fn remove_and_roundtrip()   // remove 命中/未命中；cfg 含顶层未知字段 "telnetSessions":[...] + "legacyFlag":42 → upsert×2 → save(tempdir) → load → 未知字段与值全在、会话数正确
```

- [x] **Step 2: 跑测试确认失败**
Run: `cargo test -p comtool-core session`（先 `export PATH="$HOME/.cargo/bin:$PATH"`）
Expected: 编译失败 `session` 模块不存在。

- [x] **Step 3: 实现** `session.rs`（按上面签名与语义；`now_ms()` 私有辅助，与 app.rs 同款实现）；`lib.rs` 加 `pub mod session; pub use session::{...}`（re-export 全部 14 个 pub fn）。

- [x] **Step 4: 跑测试确认通过**
Run: `cargo test -p comtool-core`
Expected: 全绿（含既有 cred/config 测试）。

- [x] **Step 5: Commit**
```bash
git add comtool-rs/crates/comtool-core
git commit -m "feat(rust): M2-WP1 会话规则与 config 操作下沉 comtool-core/session.rs（C# 对齐）"
```

---

### Task 2: 侧栏模型构建器（comtool-app，纯函数，TDD）

**Files:**
- Rewrite: `comtool-rs/crates/comtool-app/src/sidebar.rs`（保留文件名；`build_sections` 为纯函数 + `draw_sidebar` 占位改签名，T4 再填 UI）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`add_serial_session`/`add_ssh_session` 改薄封装调 core；删除其内部去重逻辑；`tests/config_ui.rs` 两个旧签名调用点同步更新）

**Interfaces:**
- Consumes: `comtool_core::session::*`（T1）。
- Produces：

```rust
// sidebar.rs
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionKind { Serial, Ssh }
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ConnState { Idle, Connecting, Open }
pub struct SidebarRow { pub kind: SessionKind, pub id: String, pub title: String,
                        pub sub: Option<String>, pub state: ConnState }
pub struct SidebarSection { pub title: String, pub rows: Vec<SidebarRow> }
pub fn build_sections(cfg: &AppConfig, live_ports: &[(String, String)],
                      tab_states: &[(String, ConnState)]) -> Vec<SidebarSection>
```

- `build_sections`：串口组（title `串口`）按 `natural_cmp(port)` 然后 `natural_cmp(name)` 排序，row = {kind: Serial, id: normalize_port_name(port), title: serial_row_title(port, serial_detail(name, port, live_ports)), sub: Some(serial_connection_summary(&s.serial)), state: 查 tab_states}；SSH 组（title `SSH`）按 `ssh_display_name.to_lowercase()` 然后 `key` 排序，row = {kind: Ssh, id: s.key, title: ssh_row_title(s), sub: None, state: 查}。空组整组省略；组序固定 串口→SSH。state 查询：同 id 多条 tab_states 取优先级最高（Open > Connecting > Idle），无 → Idle。
- app.rs 薄封装（签名变更，`tests/config_ui.rs` 调用点同步改）：

```rust
pub fn add_serial_session(&mut self, params: &SerialParams) -> Option<usize>   // core::upsert_serial_session + save_config
pub fn add_ssh_session(&mut self, host: &str, port: u16, user: &str, alias: &str,
                       keyfile: &str, remember_password: bool, password: &str)
    -> Option<SshSession>   // remember&&密码非空 → encrypt_password 成功才写 enc，失败沿用旧值；否则沿用旧值；core::upsert_ssh_session + save_config；返回会话克隆
```

- [x] **Step 1: 写失败测试**（`sidebar.rs` 内 `#[cfg(test)] mod tests`，手写 `AppConfig`，不需字体）

```rust
#[test] fn empty_cfg_no_sections()
#[test] fn serial_group_sorted_and_formatted()   // 乱序 [COM10, COM2] 输入 → 输出 COM2,COM10；title "COM2"；sub "9600 8N1"（按各自参数）
#[test] fn serial_detail_from_live_ports()       // live [("COM2","USB-CH340")] → title "COM2 (USB-CH340)"
#[test] fn ssh_group_formatted()                 // 两条（alias "b"→host1, alias "a"→host2）→ 按 alias 序 a,b；title "a (u@h:22)"；sub None
#[test] fn state_priority_and_hide_empty()       // 只有 ssh 配置 → 1 组；tab_states [("p1",Connecting),("p1",Open)] → Open；无匹配 → Idle
```

- [x] **Step 2: 跑测试确认失败**
Run: `cargo test -p comtool-app build_sections` → Expected: FAIL（`build_sections` 未定义）。

- [x] **Step 3: 实现** `build_sections`；`draw_sidebar` 按新模型画行（仅 title+sub，无右键/状态点，T4 增强；「检测到的串口」段与「刷新」按钮本任务先移除——它们与新模型冲突，T4 不再涉及）。同步改：
  - app.rs 两个 add_* 封装为新签名（内部调 core + save_config）；
  - **`do_connect` 调用点**（保持每次 commit 编译绿，仅适配签名，逻辑不动）：Serial 分支 `let params = SerialParams { port: d.port.clone(), baudrate: d.baud, ..Default::default() }; self.add_serial_session(&params);`（`open_serial_session` 此阶段仍为旧签名 `(port, baud)`，T3 再改）；Ssh 分支 `self.add_ssh_session(&d.host, port, &d.user, "", "", true, &d.password)`；
  - `tests/config_ui.rs` 三处调用改新签名（`add_ssh_session("10.0.0.9", 22, "zhangrui", "", "", true, "s3cret")` 等）；旧断言全部保留（key 规则、extra 保留、去重语义不变），`save_serial_session_dedup_by_port` 改传 `&SerialParams`（含 dtr=true 与 fixture 同参）。

- [x] **Step 4: 全量测试**
Run: `cargo test -p comtool-app -p comtool-core`
Expected: 全绿（旧 config_ui 测试新签名下仍通过 = 兼容语义未漂移）。

- [x] **Step 5: Commit**
```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): M2-WP1 侧栏模型构建器 build_sections（分组/自然序/状态映射）+ add_* 薄封装"
```

---

### Task 3: Tab.session_id + 会话↔tab 联动（headless 可测）

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/tabs.rs`（`Tab` 加 `pub session_id: Option<String>`，`Tab::new` 置 None）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`open_serial_session`/`do_open_ssh_conn` 设 session_id；新增 4 方法）

**Interfaces:**
- Consumes: T1/T2。
- Produces：

```rust
pub fn open_serial_session(&mut self, s: &SerialSession)              // 签名变更：title = s.port（C# MainWindow.axaml.cs:1005 `Title = session.Port`）；连接参数 = &s.serial；session_id = Some(normalize_port_name(&s.serial.port))
pub fn tab_states(&self) -> Vec<(String, ConnState)>                  // 有 session_id 的 tab：Open→Open / Connecting→Connecting / Closed→Idle
pub fn close_tabs_for_session(&mut self, id: &str)                    // 关所有该 session_id 的 tab（先 conn.close），修正 active；空列表兜底 new_tab_plain("终端")
pub fn remove_session(&mut self, kind: SessionKind, id: &str) -> bool // close_tabs_for_session + core remove_* + save_config
pub fn open_session(&mut self, kind: SessionKind, id: &str)           // 按 id 查 cfg（串口按归一 port / ssh 按 key）→ **克隆会话后**再开新 tab 新连接（C# 语义：每次点击开独立连接）；查无 → no-op
pub fn edit_session(&mut self, kind: SessionKind, id: &str)           // 预填 dialog（T5 定义字段）并 dialog_open=true
```

> 借用注意：`open_session` 里查 `self.cfg` 得到 `&SerialSession`/`&SshSession` 后必须先 `.clone()` 再调 `&mut self` 的 open_*（避免同帧双借用）；`do_connect` 的 Serial 分支在 T3 同步改为：upsert 后 `if let Some(s) = self.cfg.serial_sessions.iter().find(|s| normalize_port_name(&s.serial.port) == normalize_port_name(&d.port)) { self.open_serial_session(&s.clone()); }`。

- [x] **Step 1: 写失败测试**（`app.rs` 内 `#[cfg(test)] mod tests`，用 `tests/fixtures/config.json` + `FontSet::load_system()` 构造 `ComtoolApp`，helper 与 `tests/config_ui.rs::app_from_fixture` 同款但进程内 tempdir）

```rust
#[test] fn tab_states_maps_session_id()      // 手建 Tab 设 session_id=Some("com99")/status → tab_states 含对应项；None 的 tab 不出现
#[test] fn close_tabs_for_session()          // 2 tab（com99 ×1, root@10.0.0.5:22 ×1）+ 1 无 id tab → close(com99) 后剩 2，active 修正
#[test] fn remove_session_updates_cfg_and_tabs() // remove_session(Serial,"/dev/ttyusb0")（fixture port 小写归一命中）→ cfg 剩 1 ssh、串口 tab 被关、写盘后文件 serialSessions 空
#[test] fn open_serial_session_sets_id_and_title() // 用 fixture 会话（port=/dev/ttyUSB0, name=RK3588）open → tab.session_id==Some("/dev/ttyusb0")（归一小写）、title=="/dev/ttyUSB0"（C# 串口 tab 标题 = port）
```

- [x] **Step 2: 跑测试确认失败**
Run: `cargo test -p comtool-app tab_states` → Expected: FAIL（方法不存在）。

- [x] **Step 3: 实现**（tabs.rs 字段 + Tab::new；app.rs 四方法 + open_* 两处赋值；`do_open_ssh_conn` 标题改 `ssh_display_name`（alias||host，替换现有 "SSH user@host" 格式））。

- [x] **Step 4: 全量测试 + Windows 交叉 check**
Run: `cargo test --workspace && cargo check --target x86_64-pc-windows-msvc`
Expected: 全绿。〔实际：dev 机无 MSVC 工具链，本地 Windows 交叉 check 在 aws-lc-sys C 交叉编译处失败；Windows 编译门改用 T7 VM 构建〕

- [x] **Step 5: Commit**
```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): M2-WP1 Tab.session_id 与 打开/移除会话↔tab 联动"
```

---

### Task 4: 侧栏 UI（行/状态点/右键菜单/移除确认/＋ 入口）

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`（`draw_sidebar` 完整 UI）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`ComtoolApp` 加 3 个 UI 状态字段；tab 条移除「＋ 新建」；中央提示文案改）

**Interfaces:**
- Consumes: T2 `build_sections`、T3 `open_session`/`edit_session`/`remove_session`/`tab_states`。
- Produces（app 字段，供菜单闭包写动作）：

```rust
pub ctx_menu: Option<(SessionKind, String, egui::Rect)>,        // 右键菜单锚定（kind, row id, anchor rect）
pub ctx_menu_action: Option<(SessionKind, String, u8)>,         // 0=打开 1=编辑 2=移除（闭包内写，帧后消费）
pub remove_confirm: Option<RemoveConfirm>,                       // { kind, id, question, detail }
pub struct RemoveConfirm { pub kind: SessionKind, pub id: String,
    pub question: String, pub detail: String }
```

UI 布局（egui 0.37 API）：
- 顶部 `egui::Panel::left`（default_size 220）内：首行 `ui.horizontal`：`ui.heading("User sessions")` + 右对齐 `ui.menu_button("＋", |ui| { 串口会话 / SSH 会话 两项，点击 → dialog.mode=对应 + dialog_open=true })`；随后 `ui.separator()`。
- 每 section：`ui.strong(&sec.title)`；每 row：`ui.horizontal`（点：`allocate_exact_size([10,18])` + `painter.circle_filled(center, 4.0, 颜色)`；右侧 vertical：title label + sub `.small().weak()`）；`response.clicked()` → `app.open_session`；`response.secondary_clicked()` → `app.ctx_menu = Some((kind, id, response.rect))`。
- 右键菜单（egui popup 机制，须每帧重调 `open_menu` 才能保持内容可交互）：`const MENU_ID: &str = "sidebar_ctx_menu"; let id = egui::Id::new(MENU_ID);` 行 `secondary_clicked()` 那帧置 `app.ctx_menu = Some((kind, id, rect))`；随后 `if app.ctx_menu.is_some() && (ctx.is_menu_open(id) || 本帧刚置位) { ctx.open_menu(id, rect, |ui| { 打开/编辑会话/移除会话 三按钮 → 写 app.ctx_menu_action }) }`；菜单关闭且无 pending action 时清 `app.ctx_menu = None`（点空白由 egui popup 自身关闭）；`ctx_menu_action` 帧后消费：0→`open_session`、1→`edit_session`、2→`remove_confirm`。
- 移除：`ctx_menu_action==(..,2)` → `app.remove_confirm = Some(RemoveConfirm{ question: kind 对应 "Remove this serial session?"/"Remove this SSH session?", detail: row title 或 id })`。`remove_confirm` 打开时画 `egui::Window::new("Remove session")`（居中、不可 resize、宽 320）：question label、detail `.strong()`、水平 `[Remove]` `[Cancel]`；Remove → `app.remove_session(kind, id)`。
- 移除旧「检测到的串口」段与「刷新」按钮（`app.ports` 仅供对话框使用）。
- tab 条（app.rs ui()）：删「＋ 新建」按钮与 `ui.separator()` 中相应部分（状态标签保留右对齐）；空 tab 中央提示文案 → `点击左侧栏 ＋ 新建会话（串口 / SSH）`。
- 状态点颜色常量（sidebar.rs）：`IDLE #90A4AE / CONNECTING #1565C0 / OPEN #43A047`。

- [x] **Step 1: 编译级验证（UI 无 headless 测试，先定好状态字段与调用关系）**
  按 Interfaces 给 `ComtoolApp` 加字段 + `RemoveConfirm`；`draw_sidebar` 写完整实现；app.rs 删 tab 条「＋ 新建」并改文案。
  Run: `cargo check -p comtool-app` → Expected: 无错（`app.ports` 仍被对话框使用，勿删字段）。

- [x] **Step 2: 全量测试不回归**
Run: `cargo test --workspace` → Expected: 全绿。

- [x] **Step 3: Commit**
```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): M2-WP1 侧栏 UI（User sessions 分组/状态点/右键菜单/移除确认/＋入口）"
```

---

### Task 5: 新建会话对话框完整表单 + 校验 + 连接写盘

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`NewTabDialog` 扩字段；对话框 UI 重写；`do_connect` 重写；2 个 pub 校验函数）

**Interfaces:**
- Consumes: T1 `upsert_*`（经 app 的 `add_*` 薄封装）、T3 `open_serial_session(&SerialSession)`/`do_open_ssh_conn`。
- Produces：

```rust
pub struct NewTabDialog {
    pub mode: DialogMode,                    // Serial | Ssh（Telnet/Tcp/Local 由 WP3 扩展）
    // serial
    pub port: String, pub port_index: usize,
    pub baud: u32, pub bytesize: u8,         // 默认 115200 / 8
    pub parity: String, pub stopbits: String, // "None" / "1"
    pub flowcontrol: String, pub rts: bool, pub dtr: bool,  // "None"
    // ssh
    pub host: String, pub ssh_port: String,  // "22"
    pub user: String, pub alias: String,
    pub keyfile: String, pub password: String,
    pub remember_password: bool,             // 默认 true
    pub error: Option<String>,
}
pub fn validate_serial(port: &str, baud: u32) -> Option<String>     // port 空→"Port must not be empty."；baud==0→"Baudrate must be a positive integer."（C# 原文）
pub fn validate_ssh(host: &str, _port: &str, user: &str) -> Option<String> // host 空→"Host must not be empty."；user 空→"User must not be empty."；port 解析失败不报错（回落 22，同 C# NormalizePort）
```

对话框 UI（窗口标题 `Connection settings`，居中不可 resize，宽 ~340）：
- 首行 radio `串口` / `SSH`（沿用 `dialog.mode`）。
- Serial 表单（逐行 label 108px + 控件，标签英文同 C#）：
  - `Port`：`ComboBox`（项 = `format!("{name}  [{desc}]")`，选中的同时写回 `dialog.port`）+ 下方常驻 `text_edit_singleline`（手动输入兜底，与 combo 双向以 text 为准）。
  - `Baudrate`：`DragValue::new(&mut dialog.baud).clamp_range(1..=2_000_000)`（偏离注记：C# 为可编辑 ComboBox，egui 无等价件，DragValue 覆盖相同取值域）。
  - `Databytes` combo `["5","6","7","8"]`→u8；`Parity` combo `["None","Odd","Even","Mark","Space"]`；`Stopbits` combo `["1","1.5","2"]`；`Flow control` combo `["None","XON/XOFF","RTS/CTS","DSR/DTR"]`。
  - `rts` / `dtr` 两个 checkbox（水平排列，同 C#）。
- SSH 表单：`Host` text；`Port` text（默认 "22"）；`User` text；`Alias` text；`Key file` text（hint `PEM 路径；空 = 仅密码认证`）；`Password` password text（hint `空 = 仅密钥`）；`Remember password` checkbox 默认 true。
- 底部：`dialog.error` 存在时红字 label；`[连接]` `[取消]`。
- `do_connect`：先 validate（错误写 `dialog.error` 并留在弹窗）；通过后
  - Serial：`SerialParams{port, baudrate, bytesize, parity, stopbits, flowcontrol, rts, dtr, extra: Default}` → `add_serial_session(&params)` → 按归一 port 从 cfg 查出该会话、`.clone()` 后 `open_serial_session(&s)`；
  - Ssh：`port = dialog.ssh_port.parse().unwrap_or(22)`；`enc = if remember && 密码非空 { encrypt_password(密码).ok() } else { 已有会话的旧 enc（新建为 ""） }` → `add_ssh_session(host, port, user, &alias, &keyfile, remember, 密码)`；连接：`remember=false && 密码非空` → 取 cfg 会话克隆、`store_session_password(&mut 克隆, 密码)`（仅内存）→ `do_open_ssh_conn(&克隆)`；否则 `do_open_ssh_conn(&cfg 会话)`。
- `edit_session`（T3 占位落地）：serial → 预填全部 9 字段（port/baud/bytesize/parity/stopbits/flowcontrol/rts/dtr + mode）；ssh → 预填 host/port/user/alias/keyfile + `remember_password=true` + `password = resolve_session_password(s).ok().unwrap_or_default()`。

- [x] **Step 1: 写失败测试**（app.rs `mod tests` 续）

```rust
#[test] fn validate_serial_errors()     // 空 port / baud=0 各返回对应 C# 原文；正常 → None
#[test] fn validate_ssh_errors()        // 空 host / 空 user；port="abc" 不报错（回落 22 在 do_connect 用 parse().unwrap_or(22)）
#[test] fn next_passwd_enc_remember_false_keeps_existing() // next_passwd_enc("ZXhwb3J0ZWQ=", false, "tmp") == "ZXhwb3J0ZWQ="（不落盘）
#[test] fn next_passwd_enc_remember_true_stores()          // 非 Windows: next_passwd_enc("", true, "np") == "np"（明文）；Windows: base64 非空且 decrypt_password 回 "np"
#[test] fn next_passwd_enc_empty_password_keeps_existing() // remember=true 但密码空（仅密钥认证）→ 返回 existing 不变
```
实现：`fn next_passwd_enc(existing: &str, remember: bool, password: &str) -> String`（app.rs 私有关联函数，T2 随 `add_ssh_session` 薄封装引入）：`remember && !password.trim().is_empty()` → 经**临时 `SshSession` 调 `comtool_core::store_session_password`** 得新值（平台语义与 T8 一致：Windows DPAPI / 非 Windows 明文），失败沿用 existing；否则原样返回 existing。`do_connect` SSH 分支：从 cfg 取该 key 现有 `passwd_enc`（新建会话为 ""）→ `next_passwd_enc` → 传入 `add_ssh_session`；`remember=false 且密码非空` 时连接用内存克隆（`store_session_password` 仅内存、不 save_config）。

- [x] **Step 2: 跑测试确认失败**
Run: `cargo test -p comtool-app validate_` → Expected: FAIL（函数不存在）。

- [x] **Step 3: 实现** `NewTabDialog` 扩字段（`Default` 同步：bytesize=8、parity="None"、stopbits="1"、flowcontrol="None"、remember=true）+ 2 校验函数 + `next_passwd_enc` + 对话框 UI + `do_connect` 重写 + `edit_session` 落地。

- [x] **Step 4: 全量测试 + Windows 交叉 check**
Run: `cargo test --workspace && cargo check --target x86_64-pc-windows-msvc` → Expected: 全绿。

- [x] **Step 5: Commit**
```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): M2-WP1 新建会话对话框完整表单（Serial 9 项 / SSH 7 项）+ 校验 + remember 语义"
```

---

### Task 6: 回归 + 交叉编译 + 收尾提交

- [x] **Step 1: 全量测试**
Run: `cargo test --workspace` → Expected: 全绿（遗留 M1 warning 允许存在，不新增）。
- [x] **Step 2: Windows 交叉 check**
Run: `cargo check --target x86_64-pc-windows-msvc` → Expected: 无错（cfg(windows) 路径编译验证）。
〔实际：rustc 更新使 Windows 目标缓存失效后，aws-lc-sys 需本地重编 C 依赖而 dev 机无 MSVC 工具链，全图交叉 check 不可行。拆分执行：`cargo check -p comtool-core -p comtool-term --target x86_64-pc-windows-msvc` 通过（DPAPI cfg(windows) 路径验证）；comtool-app 无 cfg(windows) 代码（grep 验证），其 Windows 编译门 = T7 VM 构建。〕
- [x] **Step 3: 工作区干净确认**
Run: `git status --short` → Expected: 空（各 Task 已提交）。

---

### Task 7: VM 构建 + 三态截图 + 用户验收

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`ui()` 首帧读 env `COMTOOL_RS_DEMO_DIALOG=serial|ssh` 置 `dialog_open=true`——常驻调试钩子，注释标明用途）
- Modify: `comtool-rs/deploy/capture-app2.ps1`（或新增 capture-app3.ps1：**纯 ASCII**；EnumWindows 按 pid 找窗、SetWindowPos 1024×640、三态全屏截图——复用已验证的 W2 类）
- Modify: 本 plan（回填实际结果）

- [x] **Step 1: VM 构建 + 部署**
Run: `cd /tmp/opencode/COMTool && python3 tools/vm-rust-deploy.py source && python3 tools/vm-rust-deploy.py build`（source=同步源码到 VM D:\Users\zhangrui\comtool-rs；build=vcvars + prebuilt-nasm + release + 部署至 `C:\Users\zhangrui\COMTool-Rust\comtool-app.exe`）。
Expected: 构建 rc=0（增量 ~1 分钟量级）。
〔实际：增量 8.8–9.3s（release），deployed 21,225,984 bytes；`source` 步骤保留 `target/` 缓存（挪出→清源→解压→挪回），M1 全量 40min 未再出现。4 处编译 warning 全为 M1 遗留。〕
- [x] **Step 2: 三态截图**
  - 默认态：launch → 等窗口 → 窗口矩形 crop（真实配置：9 串口 + 1 SSH，无「检测到的串口」段，副标题 `115200 8N1` 等）。
  - 对话框态：`COMTOOL_RS_DEMO_DIALOG=serial` 与 `=ssh` 各 launch 一次，crop 对话框区。
  - 每次 kill `comtool-app.exe`（只杀该进程）。
  Expected: 3 张 crop 拉回 `/tmp/opencode/vm-rust-artifacts/wp1-*.png`，人工判读：侧栏分组/副标题/状态点、Serial 9 字段、SSH 7 字段齐全。
〔实际：三态截图在「无活跃渲染客户端」的会话里全黑——SSH 会话（session 0）无 GPU 表面（wgpu `Invalid surface`）；控制台锁屏时 `CopyFromScreen` 只能拍到锁屏；`EFRAME_SCREENSHOT_TO` 路线失败（glow 后端 `egui_glow requires opengl 2.0+`，wgpu 后端未实现该特性）。
最终解法：dev 机用 FreeRDP 2.6.1（`freerdp2-x11` deb 解包，非安装）以 `/size:1280x800 /cert:ignore` 连入 VM 会话 1，使该会话重新具备渲染表面；再由 schtasks（**不带 `/RU /RP`** = 仅登录时运行，落在 session 1）执行 `capture-app2.ps1` 全屏截图。产物 `vm-app2-wp1-{default,serial,ssh,remove}-{initial,resized,maximized}.png`，判读用 crop 见 `win-wp1-*.png`。
判读发现并修复的偏差：对话框有「连接/取消/×」三个按钮（C# 仅 `OPEN` + `✕  Close`）、`Databytes` 大小写（C# `DataBytes`）、窗口标题缺 `terminal - ` 前缀、Serial 两个重复的 Port 行、SSH 两个输入框宽度不一；另 `ComboBox::show_index` 会用索引文本覆盖 `selected_text`，出现「下拉显示 COM209 但 Port 文本框为空」的错位，改为手工 `show_ui` 后一致。〕
- [x] **Step 3: 用户验收清单（VM 桌面，1 分钟）**
  1) 侧栏 9 条串口 + 1 条 SSH 显示与副标题正确（对照 C# 同 config）；
  2) 点一条串口连接成功、状态点变绿、再点一次开第二个 tab；
  3) 右键 → 移除会话（选一条测试用：从对话框新建 COM99 115200 再删，config 无净变化）→ 确认框英文问句 + tab 连带关闭；
  4) 新建对话框 Serial/SSH 两组字段逐项可用；
  5) 用 C# 版读同一 config.json 确认字段不丢（T11 同项，顺带核）。
〔实际：1/3/4 项由脚本（合成鼠标点击）在 VM 会话 1 内自动核验：
- 侧栏：9 条串口 + 1 条 SSH，副标题 `1500000 8N1`/`115200 8N1`/`(zlgmcu@172.16.66.48:22)`，与 C# `ConnectionSummary`、`Name (Detail)` 一致；
- 点击会话行 → 打开 tab（连续两次点击 → 两个同名 tab），设备不存在时状态栏显示 `断开·失败: open serial COM84 failed: 系统找不到指定的文件。`，不崩溃；
- 右键会话行 → `打开 / 编辑会话 / 移除会话`（与 `SessionSidebar.axaml.cs` 同文案）；菜单曾被 `container_context_menu` 吃掉（实测不弹），已改 `Response::interact` + `context_menu`；
- 端到端移除 COM99：右键 → 移除会话 → 确认框（标题 `Remove session`、问句 `Remove this serial session?`、按钮 `Remove`/`Cancel`）→ Remove 后 tab 连带关闭、侧栏条目消失、config.json 写回（9→8 条串口）；随后把运行前快照原样还原，sha256 与改前一致。
第 2 项「连接成功、状态点变绿」未在 VM 取到：VM 上 COM2/COM210 被其他进程占用（`拒绝访问`，C# 版在跑，不得终止），COM209/211/212 对 Rust 版同样返回 `拒绝访问`；成功态（`ConnState::Open` → 绿色 `0x43A047`）由代码路径与单测覆盖，留实机插真实设备确认。第 5 项 C# 读回由本地 opt-in 测试（`tests/real_config_roundtrip.rs`，真实配置 21 个顶层键零字段丢失）替代，C# 侧读回仍建议实机顺带核一次。〕
- [x] **Step 4: 回填本 plan + commit**
  各 Step 勾选 + 〔实际〕偏差注记；`git add docs/superpowers/plans/2026-11-30-comtool-rust-m2-wp1.md` + commit `docs(rust): M2-WP1 实施回填`。

**M2-WP1 出口判定**（全过才算完成）：
1. `cargo test --workspace` 绿 + Windows 交叉 check 过；
2. VM 三态截图判读通过（侧栏统一/副标题/对话框 9+7 字段）；
3. 用户验收清单 1–5 通过；
4. config.json 双向兼容（真实配置读写 + C# 读回）无字段丢失；
5. 提交推送至 `origin/feature/rust-port`。

**已知偏离（记录，不阻塞）**：
- 对话框仅 Serial/SSH 两类表单；Telnet/TCP/Local 三类表单 + 菜单项随 WP3（M2 验收线"5 种类型表单"在 WP3 完成后达成）。
- C# `SerialSessionStore.Upsert` 每次保存把 `Name` 重置为 port 并丢弃旧 `Serial.Extra`（对话框无 name 字段，C# 传 null）；Rust 版**保留**已有 name 与 serial 内未知字段——更保守，符合本项目"未知字段保留"约束。`Updated` 时间戳单位沿用 Rust T8 的毫秒（C# 为秒），两端均只写不据此排序，无兼容影响。
- SSH upsert 的 alias/sshKey 语义与 C# 一致：以调用方传入值覆盖（编辑对话框预填原值后回写）；`Monitor` 更新时保留。
- SSH Key file 为文本框（无浏览按钮）；Baudrate 为 DragValue（C# 可编辑 ComboBox）；Databytes/Parity/Stopbits/Flow control 用可选按钮（C# 用 ComboBox）——均为"不新增依赖"约束下的等价件，字段语义与取值集合一致。
- 启动时 Rust 版默认创建一个「终端 1」空 tab（M1 遗留）；C# 启动无 tab。属会话模型范围，随 WP3 统一处理。
- C# 侧栏还有 40px 图标 rail（Sessions/Tools/Macros/SSH-browser）与 SFTP 面板切换：rail 属 M3/M4 范围，本 WP 不实现。
