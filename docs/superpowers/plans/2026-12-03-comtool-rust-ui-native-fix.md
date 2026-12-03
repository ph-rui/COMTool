# COMTool Rust UI 原生修复实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在现有 egui 原生应用上修复文字发虚（注册 YaHei UI/Consolas + 字号阶梯）、主窗口/控件逐项对齐 C# v0.01，并补齐终端字号配置与 Ctrl+滚轮缩放。

**Architecture:** 业务逻辑 crate 不动。改动集中在 `comtool-app`（字体注册、布局、控件样式）+ `comtool-term/fontmap.rs`（FontSet 暴露 face 字节、按尺寸重算度量）+ `comtool-core/config.rs`（TerminalConfig 补 `fontSize/fontFamily/fontSizeRevision`）。验收以 VM 上 C# 临时实例 + Rust 并排截图 + 数值清单为准。

**Tech Stack:** Rust 1.100、egui/eframe/epaint 0.37（不升版本）、fontdb 0.24（已有）、image 0.25（comtool-app 已有依赖，用于解析 logo PNG 做窗口图标）、FontAwesome 6 Solid（OFL，复用 C# 仓库内字体文件）。

**Spec:** `docs/superpowers/specs/2026-12-03-comtool-rust-ui-native-fix-design.md`（与 C# 数值对照以 spec §3 为准；C# 源码在 `avalonia/src/COMTool.App/`）

## Global Constraints

- 分支 `feature/rust-port`；提交信息前缀只用 `feat(rust):` / `fix(rust):` / `test(rust):` / `docs(rust):`。
- 不运行 `cargo fmt --all`；只手工保持改动行的既有风格。
- 每个任务结束：`cargo test --workspace` 全绿（基线 534 项）+ `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- 不新增 Rust 依赖（fontdb、image 均已是 workspace 依赖；图标字体是 OFL 资产文件，非 crate）。
- `config.json` 必须与 C# 双向兼容：新增键 `terminal.fontSize/fontFamily/fontSizeRevision`，未知键经 `extra` 原样保留。
- 不操作 10.0.9.2；VM 上 C# 原实例 PID 33400 绝不终止；C# 参照一律用临时实例（`COMTOOL_AVALONIA_CONFIG_DIR` 指向拷贝配置），结束按 PID 终止。
- 本机 cargo 前需 `export PATH="$HOME/.cargo/bin:$PATH"`。
- VM 构建命令：`cmd /c "call D:\vsbt\VC\Auxiliary\Build\vcvars64.bat && set AWS_LC_SYS_PREBUILT_NASM=1 && cd /d D:\Users\zhangrui\comtool-rs && cargo build -p comtool-app"`。
- plan/spec/report 文件保持未跟踪，不提交（用户约定）；只有代码与资产进 git。

## Review Focus

1. **Windows 上 YaHei UI 的 face 选取**：`msyh.ttc` 是合集，regular/bold 各有独立 face index；选错 face 会得到错误字重。→ Task 1 加 `#[cfg(windows)]` 单测（VM 上跑 `cargo test` 验证 `pick_system_face` 返回的 face 可解析且族名匹配），并在 WP1 VM 截图里人工确认加粗文本（节标题）确实更粗。
2. **注册字体后的 CJK 覆盖**：注册 "Microsoft YaHei UI" 到 Proportional 首位后，UI 中文必须来自该族而非 system fallback；终端 CJK 回退仍须命中（终端 FontFamily::Name 的 CJK 族名来自 FontSet）。→ Task 1 在 VM 截图里核对 UI 中文与 C# 字形一致；Task 7 终端截图核对中文。
3. **config 兼容**：C# 写出的 `terminal` 段含 `implicitCrInLf/implicitLfInCr` 等 Rust 未建模键，必须经 `extra` 保留不丢。→ Task 2 往返测试显式包含这些键。
4. **缩放时活动会话不能断**：Ctrl+滚轮改字号会触发终端 grid 重算与 pty resize；已连接会话必须保持。→ Task 7 加单测（zoom 后 `conn.resize` 被调用且状态不变），VM 验收用 TCP 会话实测。
5. **egui `strong()` 不改字重（0.37 仅改颜色）**：需要粗体的位置必须显式用 Bold 族 FontId，不能依赖 `.strong()`。→ Task 1 登记该限制，Task 4 使用 `FA_BOLD_FAMILY`/`UI_BOLD_FAMILY` 常量。

---

### Task 1: egui 字体注册与 UI 字号阶梯（spec §4.1-1/2）

**Files:**
- Modify: `comtool-rs/crates/comtool-term/src/fontmap.rs`（`Entry` 增字段、新增 `egui_faces()`、`pick_system_face()`）
- Create: `comtool-rs/crates/comtool-app/assets/fonts/fontawesome6-solid.ttf`（从 `avalonia/src/COMTool.App/Assets/Fonts/fontawesome6-solid.ttf` 复制，OFL；同时把该目录的 `OFL*` 许可文件一并复制为 `assets/fonts/OFL-FontAwesome.txt` 若存在，否则在文件头注释说明来源）
- Create: `comtool-rs/crates/comtool-app/src/fonts.rs`（注册逻辑 + 字号阶梯）
- Modify: `comtool-rs/crates/comtool-app/src/main.rs`（构造 Viewport 前调用注册；`create_app` 签名加 `ctx`）
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`（`pub mod fonts;`）
- Test: `comtool-term/tests`（fontmap 新增用例）与 `comtool-app/src/fonts.rs` 内联 `#[cfg(test)]`

**Interfaces:**
- Consumes: `FontSet`（现有）、epaint 0.37 `FontDefinitions { font_data: BTreeMap<String, Arc<FontData>>, families: BTreeMap<FontFamily, Vec<String>> }`、`FontData::from_blob(Blob, index)`（`Blob = Arc<dyn AsRef<[u8]> + Send + Sync>`，`Arc::from(&'static [u8])` 满足）、`egui::Context::set_fonts` / `style_mut`。
- Produces:
  - `comtool_term::fontmap::EguiFace { pub name: String, pub data: &'static [u8], pub index: u32, pub bold: bool }`
  - `impl FontSet { pub fn egui_faces(&self) -> Vec<EguiFace> }`
  - `comtool_term::fontmap::pick_system_face(family: &str, bold: bool) -> Option<(String, &'static [u8], u32)>`（fontdb 按族名+style 选取，字节泄漏 'static，与现有加载一致）
  - `comtool_app::fonts::UI_FAMILY: &str = "Microsoft YaHei UI"`、`UI_BOLD_FAMILY: &str = "Microsoft YaHei UI Bold"`、`FA_FAMILY: &str = "FontAwesome"`、`MONO_FAMILY: &str = "Consolas"`
  - `comtool_app::fonts::install_ui_fonts(ctx: &egui::Context, fonts: &FontSet)`（内部按平台：Windows 注册 YaHei UI regular/bold + Consolas；所有平台注册捆绑 FontAwesome；随后设置 text_styles）
  - `app::create_app(ctx: &egui::Context, config_path: Option<PathBuf>) -> Result<ComtoolApp, String>`（签名变化；main.rs 的 eframe 闭包传 `&cc.egui_ctx`）

- [x] **Step 1: 写失败测试（fontmap）**

在 `crates/comtool-term/src/fontmap.rs` 底部 `#[cfg(test)] mod tests` 追加（复用现有 fixture 常量模式，见 `tests/cjk_offset.rs` 的 `FIXTURE` 路径）：

```rust
#[test]
fn egui_faces_expose_bytes_and_index() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf");
    let Ok(set) = FontSet::load_files(&[&path]) else {
        eprintln!("SKIP: fixture font missing");
        return;
    };
    let faces = set.egui_faces();
    assert_eq!(faces.len(), set.len());
    for f in &faces {
        assert!(!f.data.is_empty());
        assert!(!f.bold);
        ttf_parser::Face::parse(f.data, f.index).expect("face 可解析");
    }
}

#[cfg(windows)]
#[test]
fn pick_yahei_ui_faces_on_windows() {
    let (name, data, index) = pick_system_face("Microsoft YaHei UI", false)
        .expect("Windows 应有 Microsoft YaHei UI");
    assert!(name.eq_ignore_ascii_case("Microsoft YaHei UI"));
    let face = ttf_parser::Face::parse(data, index).expect("可解析");
    assert!(!face.post_script_name().to_string().contains("Bold"));
    let (_, _, bold_index) = pick_system_face("Microsoft YaHei UI", true).expect("应有 Bold face");
    assert_ne!(bold_index, index);
}
```

- [x] **Step 2: 运行确认失败**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cd /tmp/opencode/COMTool/comtool-rs && cargo test -p comtool-term egui_faces 2>&1 | tail -5`
Expected: 编译失败（`egui_faces`/`pick_system_face` 不存在）。

- [x] **Step 3: 实现 fontmap 扩展**

`Entry` 增字段 `data: &'static [u8]`、`index: u32`、`bold: bool`；`load_from_data_index` 已有 `data`/`face_index` 入参，直接存下；`bold` 由 `face.is_bold()` 判定（ttf_parser 有 `Face::is_bold`，若无则用 `post_script_name` 含 "Bold" 判断）。实现：

```rust
pub struct EguiFace {
    pub name: String,
    pub data: &'static [u8],
    pub index: u32,
    pub bold: bool,
}

impl FontSet {
    pub fn egui_faces(&self) -> Vec<EguiFace> { /* 遍历 entries 映射 */ }
}

/// 在系统字体库中按族名（忽略大小写）与字重选取一个 face；返回显示族名、
/// 字节（泄漏为 'static，进程存活）与文件内 face index。找不到返回 None。
pub fn pick_system_face(family: &str, bold: bool) -> Option<(String, &'static [u8], u32)> {
    /* fontdb::Database::new + load_system_fonts；遍历 faces()：
       info.families 任一 eq_ignore_ascii_case(family) 且
       (info.style == Bold) == bold（fontdb::FontStyle；BoldItalic 不算 Bold 精确匹配时，
       宽松处理：bold 时接受 Bold 或 BoldItalic，非 bold 时接受 Normal）；
       取 db.face_source(info.id) → File 读盘 / Binary 克隆；泄漏为 'static。
       族名取 info.families 中等于 family（忽略大小写）的那个，否则取 first。 */
}
```

- [x] **Step 4: 运行确认通过**

Run: `cargo test -p comtool-term 2>&1 | tail -8`
Expected: 全绿（Linux 下 windows 用例不编译）。

- [x] **Step 5: 复制图标字体资产**

Run: `cp /tmp/opencode/COMTool/avalonia/src/COMTool.App/Assets/Fonts/fontawesome6-solid.ttf /tmp/opencode/COMTool/comtool-rs/crates/comtool-app/assets/fonts/fontawesome6-solid.ttf`
（先 `mkdir -p .../assets/fonts`；若 C# 目录有 fontawesome 的 OFL 许可文件一并复制并在 assets/README 注明「OFL-1.1，与 C# 同一文件」。）

- [x] **Step 6: 写失败测试（fonts.rs 注册行为，平台无关部分）**

新建 `crates/comtool-app/src/fonts.rs`，先写：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_registers_fontawesome_and_styles() {
        let ctx = egui::Context::default();
        // 无系统 YaHei（Linux CI）也要能跑：install 不 panic
        install_ui_fonts(&ctx, &comtool_term::FontSet::default()); // default() = 空集合
        let defs = ctx.style().text_styles.clone();
        assert_eq!(defs[&egui::TextStyle::Body].size, 12.0);
        assert_eq!(defs[&egui::TextStyle::Button].size, 12.0);
        assert_eq!(defs[&egui::TextStyle::SmallText].size, 11.0);
        assert_eq!(defs[&egui::TextStyle::Heading].size, 14.0);
    }
}
```

注：`FontSet` 已实现 `Default`（`new_empty()`，空集合），测试直接用 `FontSet::default()`，无需新增构造。

- [x] **Step 7: 实现 `install_ui_fonts`**

`crates/comtool-app/src/fonts.rs`（结构照此写，细节按编译器反馈微调）：

```rust
//! UI 字体注册与字号阶梯（spec 2026-12-03 §4.1）。
//! Windows：注册 Microsoft YaHei UI（regular+bold）与 Consolas，
//! 使 UI/终端字形与 C# 同族；所有平台：注册捆绑 FontAwesome 供图标。

pub const UI_FAMILY: &str = "Microsoft YaHei UI";
pub const UI_BOLD_FAMILY: &str = "Microsoft YaHei UI Bold";
pub const MONO_FAMILY: &str = "Consolas";
pub const FA_FAMILY: &str = "FontAwesome";

const FA_BYTES: &[u8] = include_bytes!("../assets/fonts/fontawesome6-solid.ttf");

fn insert_font(defs: &mut epaint::text::FontDefinitions, name: &str, data: &'static [u8], index: u32) {
    defs.font_data.insert(name.to_owned(), std::sync::Arc::new(epaint::text::FontData::from_blob(std::sync::Arc::from(data), index)));
    defs.families.entry(egui::FontFamily::Name(name.to_owned())).or_default().push(name.to_owned());
}

pub fn install_ui_fonts(ctx: &egui::Context, fonts: &comtool_term::FontSet) {
    // 以 egui 默认字体表为底（保留 Ubuntu-Light/Hack 等兜底），在其前插入系统字体。
    let mut defs = epaint::text::FontDefinitions::default();

    // 1) FontAwesome（所有平台；图标字族，独立 family，不进 Proportional）
    insert_font(&mut defs, FA_FAMILY, FA_BYTES, 0);

    // 2) Windows：YaHei UI regular/bold、Consolas
    #[cfg(windows)]
    {
        if let Some((_, data, index)) = comtool_term::fontmap::pick_system_face(UI_FAMILY, false) {
            insert_font(&mut defs, UI_FAMILY, data, index);
            defs.families.entry(egui::FontFamily::Proportional).or_default().insert(0, UI_FAMILY.to_owned());
        }
        if let Some((_, data, index)) = comtool_term::fontmap::pick_system_face(UI_FAMILY, true) {
            insert_font(&mut defs, UI_BOLD_FAMILY, data, index);
        }
        if let Some((_, data, index)) = comtool_term::fontmap::pick_system_face(MONO_FAMILY, false) {
            insert_font(&mut defs, MONO_FAMILY, data, index);
            defs.families.entry(egui::FontFamily::Monospace).or_default().insert(0, MONO_FAMILY.to_owned());
        }
    }

    // 3) 终端 FontSet 的 face（Consolas + CJK 回退族名）注册同族名，
    //    让 term_view 的 FontFamily::Name 确定性命中，不依赖 system provider 顺序。
    for f in fonts.egui_faces() {
        if defs.font_data.contains_key(&f.name) {
            continue;
        }
        insert_font(&mut defs, &f.name, f.data, f.index);
    }

    ctx.set_fonts(defs);

    // 4) UI 字号阶梯（C# 基准 12px，spec §3.1/§4.1-2）
    ctx.style_mut(|s| {
        use egui::{FontId, FontFamily, TextStyle};
        let prop = FontFamily::Proportional;
        s.text_styles.insert(TextStyle::Body, FontId::new(12.0, prop));
        s.text_styles.insert(TextStyle::Button, FontId::new(12.0, prop));
        s.text_styles.insert(TextStyle::SmallText, FontId::new(11.0, prop));
        s.text_styles.insert(TextStyle::Heading, FontId::new(14.0, prop));
    });
}
```

注意：`FontData::from_blob(Blob, index)`，`Blob = Arc<dyn AsRef<[u8]> + Send + Sync>`，`Arc::from(&'static [u8])` 满足；不要 `to_vec()` 拷贝。

`lib.rs` 加 `pub mod fonts;`；`main.rs` 的 `run_native` 闭包改为：

```rust
move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
    let app = app::create_app(&cc.egui_ctx, config_path.clone())
        .map(|a| Box::new(a) as Box<dyn eframe::App>)
        .map_err(|e| Box::new(std::io::Error::other(e)) as Box<dyn std::error::Error + Send + Sync>)?;
    Ok(app)
}
```

`app::create_app` 内：先 `let fonts = FontSet::load_system_size(cfg.terminal.font_size as f32)?`（Task 2 的 API；本任务先保持 `load_system()`，Task 2 再切），再 `crate::fonts::install_ui_fonts(ctx, &fonts)`，最后 `ComtoolApp::new(cfg, fonts, path)`。

- [x] **Step 8: 运行测试**

Run: `cargo test -p comtool-app fonts 2>&1 | tail -5 && cargo test --workspace 2>&1 | grep -E "test result|FAILED" | tail -10`
Expected: 新测试过，全工作区全绿。

- [x] **Step 9: clippy + 提交**

Run: `cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -3`
Expected: 无告警。

```bash
cd /tmp/opencode/COMTool && git add comtool-rs/crates/comtool-term/src/fontmap.rs comtool-rs/crates/comtool-app/ && git commit -m "feat(rust): 注册 YaHei UI/Consolas/FontAwesome 进 egui 并对齐 C# 字号阶梯"
```

---

### Task 2: 终端字号 config 建模 + C# 迁移规则（spec §4.1-3）

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`（`TerminalConfig` 三字段 + `AppConfig::load` 迁移）
- Modify: `comtool-rs/crates/comtool-term/src/fontmap.rs`（`load_system_size` / `set_size` / `size_px`）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`create_app` 用 config 字号构造 FontSet）
- Test: `config.rs` 内联测试、`fontmap.rs` 内联测试

**Interfaces:**
- Produces:
  - `TerminalConfig { syntax_highlight: String, font_size: f64 /*默认 14.5*/, font_family: String /*默认 "Consolas"*/, font_size_revision: u32 /*默认 1*/, extra: HashMap<String, Value> }`，serde 键 `syntaxHighlight/fontSize/fontFamily/fontSizeRevision`（与 C# `TerminalConfig` 的 `[JsonPropertyName]` 一致）。
  - `comtool_term::fontmap::FontSet { pub fn load_system_size(size: f32) -> Result<Self, String>; pub fn load_system() -> Result<Self, String> /*= load_system_size(DEFAULT_SIZE_PX)*/; pub fn set_size(&mut self, size: f32); pub fn size_px(&self) -> f32 }`
  - 迁移规则（`AppConfig::load` 内，宏迁移之后，与 C# `ComtoolConfig.cs:126-137` 一致）：
    `if terminal.font_size_revision < 2 { if (terminal.font_size - 13.5).abs() < 1e-9 { font_size = 14.5; } font_size_revision = 2; 落盘（失败不阻断启动） }`
    注意：revision<2 时即使字号不是 13.5，也要把 revision 升到 2 并持久化。

- [x] **Step 1: 写失败测试（config）**

`config.rs` 测试模块追加：

```rust
#[test]
fn terminal_font_size_migration_matches_csharp() {
    // C# 规则（ComtoolConfig.cs:126-137）：
    // revision<2 时必然 revision=2 并落盘；若 fontSize==13.5，则升到 14.5。
    let dir = std::env::temp_dir().join(format!("comtool-cfg-mig-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("config.json");
    std::fs::write(&p, r#"{"terminal":{"fontSize":13.5,"fontFamily":"Consolas","fontSizeRevision":1,"implicitCrInLf":true}}"#).unwrap();
    let cfg = AppConfig::load(&p).unwrap();
    assert!((cfg.terminal.font_size - 14.5).abs() < 1e-9);
    assert_eq!(cfg.terminal.font_size_revision, 2);
    // C# 迁移直接落盘：load 之后文件已经更新
    let raw = std::fs::read_to_string(&p).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["terminal"]["fontSize"], 14.5);
    assert_eq!(v["terminal"]["fontSizeRevision"], 2);
    assert_eq!(v["terminal"]["fontFamily"], "Consolas");
    assert_eq!(v["terminal"]["implicitCrInLf"], true);

    // 已迁移的 13.5 不再改（revision=2）
    std::fs::write(&p, r#"{"terminal":{"fontSize":13.5,"fontSizeRevision":2}}"#).unwrap();
    let cfg2 = AppConfig::load(&p).unwrap();
    assert!((cfg2.terminal.font_size - 13.5).abs() < 1e-9);
    assert_eq!(cfg2.terminal.font_size_revision, 2);

    // revision<2 但字号不是 13.5：字号不变，revision 仍要升到 2 并落盘
    std::fs::write(&p, r#"{"terminal":{"fontSize":16.0,"fontSizeRevision":1}}"#).unwrap();
    let cfg3 = AppConfig::load(&p).unwrap();
    assert!((cfg3.terminal.font_size - 16.0).abs() < 1e-9);
    assert_eq!(cfg3.terminal.font_size_revision, 2);
    let raw3 = std::fs::read_to_string(&p).unwrap();
    let v3: serde_json::Value = serde_json::from_str(&raw3).unwrap();
    assert_eq!(v3["terminal"]["fontSize"], 16.0);
    assert_eq!(v3["terminal"]["fontSizeRevision"], 2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn terminal_config_defaults_from_empty_json() {
    // 空 JSON 触发 serde default 函数
    let cfg = serde_json::from_str::<AppConfig>("{}").unwrap();
    assert!((cfg.terminal.font_size - 14.5).abs() < 1e-9);
    assert_eq!(cfg.terminal.font_family, "Consolas");
    assert_eq!(cfg.terminal.font_size_revision, 1);
}
```

- [x] **Step 2: 写失败测试（fontmap 尺寸）**

```rust
#[test]
fn set_size_scales_metrics() {
    let path = /* 同上 fixture */;
    let Ok(mut set) = FontSet::load_files(&[&path]) else { eprintln!("SKIP"); return; };
    let before = set.metrics(set.primary()).char_width_px;
    set.set_size(29.0); // 2×14.5
    assert!((set.size_px() - 29.0).abs() < 1e-6);
    assert!((set.metrics(set.primary()).char_width_px - before * 29.0 / 14.5).abs() < 1e-2);
}
```

- [x] **Step 3: 运行确认失败**

Run: `cargo test -p comtool-core terminal_ 2>&1 | tail -5; cargo test -p comtool-term set_size 2>&1 | tail -5`
Expected: 编译失败（字段/方法不存在）。

- [x] **Step 4: 实现**

- `config.rs`：`TerminalConfig` 加三字段（serde rename + default 函数：`def_terminal_font_size() -> f64 { 14.5 }`、`def_terminal_font_family() -> String { "Consolas".into() }`、`def_terminal_font_size_revision() -> u32 { 1 }`）；`Default` 同步；`AppConfig::load`（:769）反序列化后加迁移（位置：宏迁移 `migrate_legacy_macros` 之后，spec §4.1-3）。
- `fontmap.rs`：把 `load_from_data_index` 里的度量计算抽成 `fn compute_metrics(face: &ttf_parser::Face, size: f32) -> FontMetrics`；`load_system` 拆出 `load_system_size(size: f32)`；新增：

```rust
pub fn size_px(&self) -> f32 { self.entries.first().map(|e| e.metrics.size_px).unwrap_or(DEFAULT_SIZE_PX) }
/// 按新字号重算全部 face 度量（字号是纯算术，无需重新解析字体）。
pub fn set_size(&mut self, size: f32) {
    for e in self.entries.iter_mut() {
        e.metrics = compute_metrics(&e.face, size);
    }
}
```

- `app.rs` `create_app`：`FontSet::load_system_size(cfg.terminal.font_size as f32)`。

- [x] **Step 5: 运行测试**

Run: `cargo test -p comtool-core -p comtool-term 2>&1 | grep -E "test result|FAILED" | tail -4`
Expected: 全绿。

- [x] **Step 6: clippy + 提交**

```bash
cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -3
cd /tmp/opencode/COMTool && git add comtool-rs/crates/comtool-core/src/config.rs comtool-rs/crates/comtool-term/src/fontmap.rs comtool-rs/crates/comtool-app/src/app.rs && git commit -m "feat(rust): 终端字号/字体族接入 config（含 C# 13.5→14.5 迁移）"
```

---

### Task 3: 窗口尺寸/标题/图标 + rail 图标字体（spec §4.2-1/3）

**Files:**
- Create: `comtool-rs/crates/comtool-app/assets/logo-256.png`（由 `avalonia/src/COMTool.App/Assets/logo.ico` 转换，256×256 PNG）
- Modify: `comtool-rs/crates/comtool-app/src/main.rs`（viewport + 图标解析 + `base_viewport()` 可测函数）
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`（rail 40px、FA 字形与颜色）
- Modify: `comtool-rs/crates/comtool-app/src/theme.rs`（补 rail 图标四色，出处注释）
- Test: `main.rs` / `sidebar.rs` 内联测试

**Interfaces:**
- Consumes: `fonts::FA_FAMILY`（Task 1）。
- Produces:
  - `pub fn base_viewport() -> egui::ViewportBuilder`（850×500、min 500×320、标题 "COMTool v0.01"、logo 图标）
  - `sidebar::rail_items(app) -> Vec<RailIcon>` 其中 `RailIcon { glyph: char, color: egui::Color32, visible: bool, tooltip: &'static str }`（纯函数，可测）
  - C# 基准：rail 宽 40（现 36）；会话 `'\u{f005}'` #f2b01e、工具 `'\u{f7d9}'` #e8734a、宏 `'\u{f1d8}'` #2f7ed8、SFTP `'\u{f57d}'` #ff9800（仅 SSH 连接时可见，现状 `sftp_rail_visible` 已实现）；图标 16px。

- [x] **Step 1: 生成资产**

Run: `python3 -c "from PIL import Image; im=Image.open('/tmp/opencode/COMTool/avalonia/src/COMTool.App/Assets/logo.ico'); im=im.convert('RGBA').resize((256,256), Image.LANCZOS); im.save('/tmp/opencode/COMTool/comtool-rs/crates/comtool-app/assets/logo-256.png')"`
Expected: 文件生成，256×256。

- [x] **Step 2: 写失败测试**

`main.rs` 加 `base_viewport()` 并测：

```rust
#[cfg(test)]
mod viewport_tests {
    #[test]
    fn base_viewport_matches_csharp() {
        let v = super::base_viewport();
        assert_eq!(v.inner_size, Some([850.0, 500.0].into()));
        assert_eq!(v.min_inner_size, Some([500.0, 320.0].into()));
        assert_eq!(v.title, Some("COMTool v0.01".into()));
        assert!(v.icon.is_some());
    }
}
```

`sidebar.rs` 测：

```rust
#[test]
fn rail_items_glyphs_and_colors() {
    // 颜色常量来自 C# SessionSidebar.axaml（spec §3.2）
    assert_eq!(RAIL_GLYPHS.sessions, '\u{f005}');
    assert_eq!(RAIL_GLYPHS.tools, '\u{f7d9}');
    assert_eq!(RAIL_GLYPHS.macros, '\u{f1d8}');
    assert_eq!(RAIL_GLYPHS.sftp, '\u{f57d}');
    assert_eq!(RAIL_COLORS.sessions.rgba(), [0xf2, 0xb0, 0x1e, 0xff]);
    // ... tools/e8734a、macros/2f7ed8、sftp/ff9800 同理
}
```

（`ViewPortBuilder` 字段是 pub：`inner_size`/`min_inner_size`/`title`/`icon`；若 0.37 字段名不同，以 `emath::Vec2` 断言实际 getter 为准，实现时先看 `egui::ViewportBuilder` 定义。）

- [x] **Step 3: 运行确认失败**

Run: `cargo test -p comtool-app viewport_tests rail_items 2>&1 | tail -5`
Expected: 编译失败。

- [x] **Step 4: 实现**

- `main.rs`：`base_viewport()` 构造 viewport；图标用 `image` crate 解析：

```rust
fn window_icon() -> egui::IconData {
    // 启动时解析一次；解析失败退回 egui 默认图标。
    match image::load_from_memory(include_bytes!("../assets/logo-256.png"))
        .ok()
        .and_then(|im| im.into_rgba8().to_vec().ok()) // 按实际 API：into_rgba8() -> RgbaImage
    {
        Ok(rgba) => {
            let mut w = 0u32; let mut h = 0u32; // 从 image 尺寸取
            egui::IconData { rgba, width: w, height: h }
        }
        Err(_) => egui::IconData::default(),
    }
}
```

（实现时写成正经代码：`let im = image::load_from_memory(...).map(|i| i.into_rgba8())?; IconData { rgba: im.as_raw(), width: im.width() as u32, height: im.height() as u32 }`。）

- `run_native` 用 `base_viewport()`，并设 `NativeOptions { viewport: base_viewport(), centered: true, renderer, .. }`。
- `sidebar.rs`：rail 宽度 `36.0 → 40.0`（`ui.allocate_ui_with_layout(egui::vec2(40.0, ...))`）；四个按钮的 `RichText` 换成 FA 字形 + 颜色：

```rust
egui::RichText::new("\u{f005}")
    .font(egui::FontId::new(16.0, egui::FontFamily::Name("FontAwesome".into())))
    .color(egui::Color32::from_rgb(0xf2, 0xb0, 0x1e))
```

按钮底色逻辑（active 白/其余 rail_bg）不变；hover 文案（tooltip）保持现有中文。把字形与颜色提成模块级常量（测试引用）。

- [x] **Step 5: 运行测试**

Run: `cargo test -p comtool-app 2>&1 | grep -E "test result|FAILED" | tail -4`
Expected: 全绿。

- [x] **Step 6: clippy + 提交**

```bash
cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -3
cd /tmp/opencode/COMTool && git add comtool-rs/crates/comtool-app/ && git commit -m "feat(rust): 窗口 850x500 居中、标题/图标对齐 C#、rail 换 FontAwesome 图标"
```

---

### Task 4: 主窗口布局数值（侧栏/标签条/状态栏/空态，spec §4.2）

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`（会话行 12 粗/10 详情、节标题 11 粗体高 26、"新建会话" 按钮 11px accent 圆角 3）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（tab 条 Panel 高 36 + 下沿 1px #8b99a8；tab 按钮 min_width 112、圆角 [4,4,0,0]、右边距 2、类型图标 13px FA 着色、标题 12px、关闭 ✕ 10px；中央区左距 32；状态栏 min_height 34；空态文案 12px + "+" 按钮 24×24 accent 圆角 4）
- Modify: `comtool-rs/crates/comtool-app/src/theme.rs`（补 `tab_strip_line: 0x8b99a8`、`session_detail`、`section_text` 已有则沿用、新增值附 C# 出处注释）
- Test: 布局常量提成 `pub(crate) const`（如 `TAB_MIN_WIDTH: f32 = 112.0`、`TAB_BAR_H: f32 = 36.0`、`STATUS_H: f32 = 34.0`、`SIDEBAR_W: f32 = 260.0`、`CONTENT_MARGIN_L: f32 = 32.0`），加常量断言测试

**Interfaces:**
- Consumes: `fonts::FA_FAMILY`/`UI_BOLD_FAMILY`（Task 1）；theme 字段。
- Produces: 上述布局常量（后续 Task 5/6 复用）；类型图标表 `tab_kind_icon(kind: SessionKind) -> (char, Color32)`：SSH `'\u{f084}'` #f0b429、串口 `'\u{f1e6}'` #43a047、Telnet `'\u{f120}'` #00897b、TCP `'\u{f0ac}'` #f57c00（C# `MainViewModel.cs:137-166`）。注意 Rust `SessionKind`（`sidebar.rs`）只有 `Serial/Ssh/Telnet/Tcp` 四变体，无 `Local`；本地空 tab（`tab.session_id == None`）用 C# 的 `_ =>` 兜底值 `'\u{f108}'` #607d8b，在绘制处直接处理。
- C# 基准值见 spec §3.2（标签高 36、MinWidth 112、padding 14/8、圆角 4,4,0,0、右边距 2；节标题 11px Bold 高 26 左内边距 8；会话名 12px SemiBold→用 `UI_BOLD_FAMILY`；会话详情 10px；状态栏 34；终端与状态栏间 6px 间隙；空态两行 12px + "+" 按钮 24×24 accent 圆角 4，`SidebarAddButton`）。

- [x] **Step 1: 写失败测试（常量 + 图标表）**

`app.rs`（或 `sidebar.rs`，常量放使用方）：

```rust
#[test]
fn layout_constants_match_csharp() {
    assert_eq!(TAB_BAR_H, 36.0);
    assert_eq!(TAB_MIN_WIDTH, 112.0);
    assert_eq!(STATUS_H, 34.0);
    assert_eq!(SIDEBAR_W, 260.0);
    assert_eq!(CONTENT_MARGIN_L, 32.0);
}

#[test]
fn tab_kind_icons_match_csharp() {
    use crate::sidebar::SessionKind;
    assert_eq!(tab_kind_icon(SessionKind::Ssh).0, '\u{f084}');
    assert_eq!(tab_kind_icon(SessionKind::Serial).0, '\u{f1e6}');
    assert_eq!(tab_kind_icon(SessionKind::Telnet).0, '\u{f120}');
    assert_eq!(tab_kind_icon(SessionKind::Tcp).0, '\u{f0ac}');
    assert_eq!(tab_kind_icon(SessionKind::Ssh).1, egui::Color32::from_rgb(0xf0, 0xb4, 0x29));
    assert_eq!(tab_kind_icon(SessionKind::Serial).1, egui::Color32::from_rgb(0x43, 0xa0, 0x47));
    // 本地空 tab（session_id None）不走本函数，直接用 f108/607d8b 兜底
}
```

（`SessionKind` 来自 `crate::sidebar`；本地空 tab 在绘制处单独用 `'\u{f108}'`/`#607d8b` 兜底。）

- [x] **Step 2: 运行确认失败** → `cargo test -p comtool-app layout_constants tab_kind 2>&1 | tail -5`（编译失败）

- [x] **Step 3: 实现布局数值**

按 Interfaces 的数值逐项改（tab 条现有绘制在 `app.rs:2646` 附近 `Panel::top("comtool_tabs")`；状态栏在 `:2728`；空态在 `:2775-2785`；侧栏行在 `sidebar.rs` `draw_sessions`）。要点：
- tab 条：`Panel::top(...).min_height(TAB_BAR_H)`，条底画 1px `#8b99a8` 线（`ui.painter().hline`）；tab 按钮 `ui.add_sized([max(112, 内容宽), 36], ...)` 不可行时改用 `ui.horizontal` + `Button` 的 `min_size`/`corner_radius(egui::Rounding { nw:4,ne:4,se:0,sw:0 })` + `margin`；类型图标用 `tab_kind_icon` + FA 族 13px 画在标签内（图标颜色恒定，选中不变色，C# r48 行为）。
- 会话行：名称 `RichText::new(name).font(FontId::new(12.0, FontFamily::Name(UI_BOLD_FAMILY)))`（非 Windows 退回普通族加 `.strong()` 颜色效果）；详情 `.size(10.0)`。
- 空态：`ui.add(egui::Button::new("+"))` 改 24×24 accent 底白字圆角 4（C# `EmptyAddButton`），菜单行为保持现有 `show_new_session_menu`。
- 状态栏：`Panel::bottom(...).min_height(STATUS_H)`；终端区与状态栏间 6px（`ui.add_space(6.0)` 或 panel margin）。

- [x] **Step 4: 运行测试 + 本地冒烟**

Run: `cargo test -p comtool-app 2>&1 | grep -E "test result|FAILED" | tail -4`
Expected: 全绿。

- [x] **Step 5: clippy + 提交**

```bash
cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -3
cd /tmp/opencode/COMTool && git add comtool-rs/crates/comtool-app/ && git commit -m "feat(rust): 主窗口布局数值对齐 C#（侧栏/标签条/状态栏/空态）"
```

---

### Task 5: 通用控件样式 + SFTP 工具栏图标化（spec §4.3-1/2）

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/theme.rs`（`visuals()` 补 widget 样式：圆角 3、按钮 fill/stroke/hover；新增 `Theme` 字段 `btn_bg/btn_border/btn_hover`，明暗两套值取自 C# 截图采样 + `ThemeLight/Dark.axaml`，附出处注释）
- Modify: `comtool-rs/crates/comtool-app/src/sftp_ui.rs`（工具栏文字按钮 → 27×23 纯图标 FA 12px 行 + tooltip；保留「跟随链接/隐藏文件」复选框）
- Test: `theme.rs` 既有的 `key_colors_match_theme_resources` 风格测试补新值；`sftp_ui.rs` 加图标表测试

**Interfaces:**
- Produces: `sftp_tool_icons() -> &[(char, egui::Color32, &'static str)]`：刷新 `'\u{f021}'` #2e7d32 "刷新当前目录"、下载 `'\u{f019}'` #1976d2、上传 `'\u{f093}'` #1976d2、新建文件夹 `'\u{f07b}'` #f9a825、重命名 `'\u{f044}'` #1976d2、删除 `'\u{f014}'` #c62828、权限 `'\u{f084}'` #f57c00（C# `SftpPane.axaml:130-185`；tooltip 文案对照 C# `ToolTip.Tip`）。
- 按钮基样（egui `v.widgets`）：`inactive/hovered/active.bg_fill` 白（深色主题取 ThemeDark 对应色）、`bg_stroke` 1px #b4b4b4（深色取对应值）、`corner_radius: 3.0`、hover 浅灰（采样 C# 截图，值写入 report）。
- 实现前先采样 C# 参照：用 Task 8 的 C# 临时实例截图（或已有 `csharp-ref3.png`）里对话框按钮的 RGB，确定 `btn_bg/btn_border/btn_hover` 三值，写入 `theme.rs` 注释。

- [x] **Step 1: 写失败测试（图标表 + 主题值）**

```rust
#[test]
fn sftp_tool_icons_match_csharp() {
    let icons = sftp_tool_icons();
    assert_eq!(icons.len(), 7);
    assert_eq!(icons[0].0, '\u{f021}');
    assert_eq!(icons[0].1, egui::Color32::from_rgb(0x2e, 0x7d, 0x32));
    assert_eq!(icons[5].0, '\u{f014}'); // 删除
}
```

`theme.rs` 测试：`Theme::for_skin(Skin::Light).btn_border == rgb(0xb4b4b4)` 等（以采样定值为准）。

- [x] **Step 2: 运行确认失败** → `cargo test -p comtool-app sftp_tool_icons 2>&1 | tail -5`

- [x] **Step 3: 实现**

- `theme.rs`：`visuals()` 补 `v.widgets.noninteractive/hovered/active` 的 `corner_radius`、`bg_stroke`、`bg_fill`、`fg_stroke` 文本色；`Theme` 加字段（`for_skin` 明暗两分支都填）。
- `sftp_ui.rs`：工具栏每个按钮改 `ui.add_sized([27.0, 23.0], egui::Button::new(icon_richtext(12.0)).stroke(Stroke::NONE))`，`.on_hover_text(tooltip)`，图标 `RichText::new(glyph).font(FontId::new(12.0, FA)).color(c)`；hover 底色 #d8e6f5（浅色）、checked（跟随链接/隐藏文件开关若做成按钮）#cfe3f7——复选框保持 egui Checkbox 但文字 12px。

- [x] **Step 4: 测试 + clippy + 提交**

```bash
cargo test -p comtool-app 2>&1 | grep -E "test result|FAILED" | tail -4
cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -3
cd /tmp/opencode/COMTool && git add comtool-rs/crates/comtool-app/ && git commit -m "feat(rust): 控件基样对齐 C#、SFTP 工具栏改纯图标行"
```

---

### Task 6: 对话框与独立窗口对照校准（spec §4.3-3/4）

**Files:**
- Modify（按需）: `about.rs`、`find_ui.rs`、`macro_ui.rs`、`dialog`（`app.rs` 内 `NewTabDialog`）、`zmodem_dialog.rs`、`servers_view.rs`、`net_view.rs`、`sftp_windows.rs`
- 每个窗口只动：`fixed_size`、字号（跟随 Task 1 阶梯后一般不用动）、标题文本、按钮排布；M4 已校准的宏编辑（560×400）/步骤（440×300）只回归验证。

**Interfaces:**
- Consumes: Task 1 字号阶梯、Task 5 按钮基样。
- C# 尺寸对照表（实现时逐个从 `avalonia/src/COMTool.App/Views/*.axaml` 读 `Width/Height`，填入下表并写入 WP report）：

| 窗口 | C# 尺寸（axaml 实测） | Rust 校准结果 |
|---|---|---|
| About | 560×高度自适应，标题 "About COMTool"（`MainWindow.axaml.cs` ShowAboutAsync） | 一致（default_width 560），不改 |
| 新建/编辑会话 ConnectionSettingsWindow | 380×500，min 360×440，可缩放，标题 "terminal - Connection settings" | 改：default_width 380、min_width 360、resizable；高度应用内窗口随内容（记 report） |
| 宏编辑 MacroEditorWindow | 560×400，min 480×340，不可缩放 | 一致（fixed 560×400），回归 |
| 宏步骤 MacroStepEditorDialog | 440×300，min 380×260，不可缩放，标题 "宏编辑" | 一致（fixed 440×300），回归 |
| 服务器管理 ServersManagementWindow | 740×472，min 740×472，可缩放 | 一致，不改 |
| 网络扫描 NetworkScanWindow | 880×540，min 700×420，可缩放 | 一致，不改 |
| 端口扫描 PortScanWindow | 820×480，min 640×380，标题 "网络扫描" | 一致，不改 |
| SFTP 图像查看 SftpImageViewerWindow | 900×680，可缩放，标题 "Remote Image Viewer" | 改：720×560→900×680、标题对齐 |
| SFTP 文本查看 SftpTextViewerWindow | 900×640，可缩放，标题 "Remote Text Viewer" | 改：680×480→900×640、标题对齐 |
| SFTP 属性 SftpPropertiesWindow | 380×高度自适应，不可缩放，标题 "文件属性" | 改：420×320 可缩放→380×320 不可缩放、标题去文件名后缀 |
| SFTP 权限 SftpPermissionsWindow | 440×高度自适应，不可缩放，标题 "Permissions" | 改：460×420 可缩放→440×420 不可缩放、标题对齐 |

- [x] **Step 1: 提取 C# 尺寸表**

Run: `cd /tmp/opencode/COMTool && grep -rn "Width=\|Height=" avalonia/src/COMTool.App/Views/{AboutDialog,ConnectionSettingsWindow,ServersManagementWindow,NetworkScanWindow,PortScanWindow,SftpTextViewerWindow,SftpPropertiesWindow,SftpPermissionsWindow}.axaml 2>/dev/null | grep -i "Window\|Width=\"[0-9]\{3\}" | head -30`
（文件名以实际为准：`ls avalonia/src/COMTool.App/Views/`。）
把结果填入上表（plan 文件内更新）。

- [x] **Step 2: 逐项校准 Rust 窗口尺寸/标题**（与 C# 不一致的才改；改动行附 C# 出处注释）

- [x] **Step 3: 测试 + clippy**（窗口尺寸若有 `fixed_size` 常量则加断言测试；无逻辑改动则跑全量确认无回归）

Run: `cargo test --workspace 2>&1 | grep -E "test result|FAILED" | tail -6 && cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -3`
Expected: 全绿。

- [x] **Step 4: 提交**

```bash
cd /tmp/opencode/COMTool && git add comtool-rs/crates/comtool-app/ && git commit -m "fix(rust): 对话框/独立窗口尺寸与标题对照 C# 校准"
```

---

### Task 7: 终端 Ctrl+滚轮字号缩放 + 持久化（spec §4.4）

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs`（`draw_term` 增出参 `zoom: &mut Option<i32>`；`MouseWheel` 分支：`ctx.input` 有 ctrl 时置 `zoom` 并跳过滚动）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`zoom_terminal_font` + 调用点）
- Test: `app.rs` 内联测试

**Interfaces:**
- Consumes: `FontSet::set_size/size_px`（Task 2）、`save_config`（app.rs:502）。
- Produces: `impl ComtoolApp { pub fn zoom_terminal_font(&mut self, step: i32) -> bool }`：
  ```
  cur = self.fonts.size_px()
  next = (cur + step as f32).clamp(8.0, 48.0)   // C# 8–48、步进 ±1
  若 next==cur 返回 false
  self.fonts.set_size(next)
  self.cfg.terminal.font_size = next as f64
  self.save_config()   // 立即持久化（C# 同：一次缩放立即写 config）
  true
  ```
  全局生效：FontSet 为 app 共享，所有 tab 的 `draw_term` 读同一度量，自动一致（C#「全局设置」行为）。

- [x] **Step 1: 写失败测试**

```rust
#[test]
fn zoom_terminal_font_clamps_and_persists() {
    let (mut app, _p) = test_app();
    let base = app.fonts.size_px(); // 默认 14.5
    assert!(app.zoom_terminal_font(1));
    assert!((app.fonts.size_px() - base - 1.0).abs() < 1e-6);
    // 上钳 48
    for _ in 0..60 { app.zoom_terminal_font(1); }
    assert!((app.fonts.size_px() - 48.0).abs() < 1e-6);
    // 下钳 8
    for _ in 0..60 { app.zoom_terminal_font(-1); }
    assert!((app.fonts.size_px() - 8.0).abs() < 1e-6);
    // 已写入 config
    let raw = std::fs::read_to_string(&app.cfg_path).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["terminal"]["fontSize"], 8.0);
    // 连接状态不受影响：已打开 tab 仍 Open
    assert!(app.tabs[0].status == ConnStatus::Open || matches!(app.tabs[0].status, ConnStatus::Open));
}
```

（`test_app()` 的 tab 是本地回显、状态 Closed/Local——按现有 fixture 的实际状态断言，关键是 zoom 后 tab 数量与状态不变。）

- [x] **Step 2: 运行确认失败** → `cargo test -p comtool-app zoom_terminal 2>&1 | tail -5`

- [x] **Step 3: 实现**（按 Interfaces；`term_view.rs:226` 的 `MouseWheel` 分支前置 ctrl 判断：`if mods.ctrl { *zoom = Some(if delta.y > 0.0 { 1 } else { -1 }); return; }`——注意 `delta` 单位：Line 直接用符号，Pixel 也取符号，C# 同样按 deltaY 符号 ±1）

- [x] **Step 4: 测试 + clippy + 提交**

```bash
cargo test -p comtool-app 2>&1 | grep -E "test result|FAILED" | tail -4
cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -3
cd /tmp/opencode/COMTool && git add comtool-rs/crates/comtool-app/ && git commit -m "feat(rust): 终端 Ctrl+滚轮字号缩放（8–48，全局生效并立即持久化）"
```

---

### Task 8: 全量回归、VM 构建、截图验收与报告（spec §6/§7 WP5）

**Files:**
- Create: `docs/superpowers/plans/2026-12-03-comtool-rust-ui-native-fix-report.md`（未跟踪）
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（追加 UI 修复里程碑状态）
- 复用: `deploy/` 下既有 PrintWindow 截图脚本（egui 窗口可抓）；C# 参照用 `COMTOOL_AVALONIA_CONFIG_DIR` 临时实例 + CopyFromScreen（参照 `perf-cs.ps1`/`cap-csharp-ref3` 手法）

**Interfaces:**
- Consumes: 全部前序任务。
- Produces: report（每屏 C#/Rust 并排截图 + 数值清单 + 字体 4× 放大对比图）；推送 `origin/feature/rust-port`。

- [x] **Step 1: 本机全量回归**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cd /tmp/opencode/COMTool/comtool-rs && cargo test --workspace 2>&1 | grep -E "test result" | tail -12 && cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -3`
Expected: 534+ 项全绿、clippy 无告警。

- [x] **Step 2: VM 同步构建**

用既有 `sync_m4wp5.py`（同步 `crates`+`examples` 的 .rs/.toml）+ VM 构建命令（Global Constraints）；注意本次新增资产文件（`assets/fonts/*.ttf`、`assets/logo-256.png`）不在同步范围——同步脚本临时补传这两个文件（`sftp.put`），VM 端 `cargo build -p comtool-app` 成功后再传 release：`cargo build --release -p comtool-app` 并部署到 `C:\Users\zhangrui\COMTool-Rust\comtool-app.exe`（沿用既有部署路径）。
Expected: `rc=0`。

- [x] **Step 3: VM 上跑 Windows 单测**

Run（VM，会话 0 即可）：`cd /d D:\Users\zhangrui\comtool-rs && cargo test -p comtool-term pick_yahei 2>&1 | tail -5`
Expected: `pick_yahei_ui_faces_on_windows` PASS（Review Focus #1）。

- [x] **Step 4: 截图验收（会话 1，PrintWindow；C# 参照临时实例 + CopyFromScreen）**

逐屏抓取 Rust 与 C#：空态（850×500 起始窗）、有会话（串口/SSH 两 tab，配置里已有 RK3588/rk3588）、SFTP 面板（SSH 连接后）、服务器管理窗口、宏编辑对话框、About。每屏产并排 PNG + 数值清单（字体族/字号/高宽/间距/颜色 hex，C# 出处）。
字体 4× 放大对比：UI 12px 中文（侧栏「会话」区）、终端 14.5px 中英混排（`echo 你好，COMTool` 输出行）各裁一块。
纪律：C# 临时实例跑完按 PID 终止；PID 33400 不动；截图只抓自家窗口区域。
产出：`/tmp/opencode/vm-rust-artifacts/ui-fix-*.png` + 数值清单。

- [x] **Step 5: 用户判定清晰度（阻塞点）**

把 4× 放大对比图呈给用户。若终端仍判「发虚」→ 触发 spec §4.1-4 超采样子任务（`comtool-term` 光栅化路径 2× 超采样，另立任务）；若接受 → 记录「egui 无 hinting 上限，已如实披露」。

- [x] **Step 6: 写 report 并更新 roadmap**

report 含：变更摘要（按 Task）、截图表（文件名+SHA-256+大小）、数值清单、已知差异（egui 渲染上限、非 Windows 字体回退、P2 登记项）、测试/clippy 结果。roadmap 追加「M5 UI 原生修复」状态行。

- [x] **Step 7: 推送**

```bash
cd /tmp/opencode/COMTool && git push origin feature/rust-port
```

（report/plan/spec 保持未跟踪，不 push。）

---

## 执行顺序与依赖

Task 1 → 2 → 3 → 4 → 5 → 6 → 7 → 8 严格顺序（4/5 依赖 1 的字体族常量；7 依赖 2 的 FontSet API；8 收口）。Task 3 与 Task 2 无相互依赖，但保持顺序便于逐屏回归。
