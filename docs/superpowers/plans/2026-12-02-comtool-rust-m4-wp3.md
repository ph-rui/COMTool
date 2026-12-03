# M4-WP3 语法高亮实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** 移植 C# 的两套语法高亮：终端缓冲区按行重着色（6 套方案）与 PTY 字节流关键字着色（SGR 注入、分块暂存、15 ms 补发）。

**Architecture:** `comtool-core` 补 `terminal.syntaxHighlight` 配置；`comtool-term` 新增 `highlight.rs`（纯规则引擎）并把高亮区间缓存在 `Term` 内、绘制时只覆盖默认前景；`comtool-zmodem` 新增 `keyword.rs`（纯字节变换），由 `TabZmodem` 在入站路径调用；`comtool-app` 在 `☰` 菜单增加 `语法高亮` 子菜单并持久化。

**Tech Stack:** Rust 2024 / `regex` 工作区依赖（MIT/Apache-2.0）/ `egui` 0.37 / 既有 `serde_json`。C# 源为准。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.4、§4、§5、§7、§8）。C# 行为源：`avalonia/src/COMTool.Terminal/Highlight/{SyntaxHighlightRules,TerminalHighlighter}.cs`、`avalonia/src/COMTool.Zmodem/MobaKeywordHighlighter.cs`、`avalonia/src/COMTool.Core/Config/ComtoolConfig.cs`。

## Global Constraints

- 依赖仅限 MIT/Apache-2.0/BSD；仅新增工作区已有的 `regex` 到 `comtool-term`。
- 六色直接使用 MobaXterm RGB：红 `#ff6060`、绿 `#60ff60`、黄 `#ffff36`、蓝 `#6060ff`、品红 `#ff4dff`、青 `#36ffff`；不改终端 16 色 ANSI 调色板。
- 只染默认前景（`NamedColor::Foreground`）的格子；程序显式 ANSI 前景不动；备用屏不着色。
- 规则按声明顺序抢占字符区间，先到先得，不重叠。
- `terminal.syntaxHighlight` 默认 `"default"`；别名 `ews`→`error_warning`、`unix`→`unix_shell`、`standard_keywords`→`standard`；`per_line` 保留解析但无规则。
- 字节流：二进制块（含 `0x00`）整块透传；非法 UTF-8 原样返回；CSI/OSC 可跨块；暂存上限 24 字符；换行结尾不暂存；15 ms 无后续补发。
- 新增代码 `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- 中文注释；提交信息用 `feat(rust):` / `test(rust):` / `fix(rust):` / `docs(rust):`。

## Review Focus

1. **规则优先级**：`permission denied` 必须整体红，单词 `denied` 不能先占；注释行整行着色后行内关键词不再叠加。
2. **Rust 正则差异**：C# 的 lookbehind/lookahead 不能直接编译；IPv4/MAC/null 规则改为“匹配后手工检查左右边界字符”，边界集合与 C# 逐字符一致。
3. **宽字符映射**：匹配按字符偏移，落色按 cell 覆盖；CJK 两格同色。
4. **方案切换**：清缓存并把版本号加一，下一次绘制按当前可见行重算；已显式着色的格子保持不变。
5. **缓存失效**：`write`/`scroll`/`resize` 都推进版本号，视口偏移变化后不会返回旧行号区间的缓存。
6. **字节分块**：`https://` 与 `info` 被拆成两块时，第二块到达后仍能正确着色；单字符 `i` 最多暂存 15 ms。
7. **转义透传**：SGR/OSC/CSI 原样输出，关键字着色不得破坏序列；非默认前景/背景时整段原样输出。

---

### Task 1: `terminal.syntaxHighlight` 配置模型

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`
- Modify: `comtool-rs/crates/comtool-core/src/lib.rs`
- Test: `comtool-rs/crates/comtool-core/tests/config_roundtrip.rs`

**Interfaces:**
- Produces:
  - `TerminalConfig { syntax_highlight: String, extra: HashMap<String, Value> }`（`#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`），默认 `"default"`。
  - `AppConfig.terminal: TerminalConfig`（JSON 键 `terminal`）。
  - 顶层再导出 `TerminalConfig`。

- [x] **Step 1: 写失败测试**

在 `config_roundtrip.rs` 追加：

```rust
#[test]
fn terminal_syntax_highlight_defaults_and_unknown_keys() {
    let cfg: AppConfig = serde_json::from_str(
        r#"{"terminal":{"fontSize":14.5,"syntaxHighlight":"cisco","future":true}}"#,
    )
    .unwrap();
    assert_eq!(cfg.terminal.syntax_highlight, "cisco");
    assert_eq!(cfg.terminal.extra["fontSize"], 14.5);
    assert_eq!(cfg.terminal.extra["future"], true);

    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains(r#""syntaxHighlight":"cisco""#));
    assert!(text.contains(r#""fontSize":14.5"#));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
}

#[test]
fn missing_terminal_uses_default_scheme() {
    let cfg: AppConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.terminal.syntax_highlight, "default");
    assert!(cfg.terminal.extra.is_empty());
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-core --test config_roundtrip terminal_syntax -v`
Expected: FAIL，`AppConfig` 没有 `terminal` 字段。

- [x] **Step 3: 实现**

在 `config.rs` 的 `SshSession` 前新增：

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerminalConfig {
    #[serde(rename = "syntaxHighlight", default = "def_syntax_highlight")]
    pub syntax_highlight: String,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}
```

`Default` 用 `"default"`、`extra` 空。`AppConfig` 加：

```rust
#[serde(rename = "terminal", default)]
pub terminal: TerminalConfig,
```

并在 `AppConfig::default()` 与 `lib.rs` 导出中补上。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-core --test config_roundtrip -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core/src/config.rs comtool-rs/crates/comtool-core/src/lib.rs comtool-rs/crates/comtool-core/tests/config_roundtrip.rs
git commit -m "feat(rust): terminal.syntaxHighlight 配置模型（M4-WP3）"
```

---

### Task 2: 高亮方案与规则引擎

**Files:**
- Create: `comtool-rs/crates/comtool-term/src/highlight.rs`
- Modify: `comtool-rs/crates/comtool-term/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-term/Cargo.toml`
- Test: `comtool-rs/crates/comtool-term/src/highlight.rs`（模块内测试）

**Interfaces:**
- Produces:
  - `pub enum HighlightScheme { Default, ErrorWarning, UnixShell, Cisco, PerLine, Sql, Standard }`（`#[derive(Clone, Copy, Debug, PartialEq, Eq)]`）
  - `impl HighlightScheme { pub fn from_name(&str) -> Self; pub fn key(self) -> &'static str; pub const MENU: [Self; 6]; }`
  - `pub struct HighlightSpan { pub start: usize, pub end: usize, pub color: u32 }`（`#[derive(Clone, Debug, PartialEq, Eq)]`；`color` 为 `0xRRGGBB`）
  - `pub fn find_spans(text: &str, scheme: HighlightScheme) -> Vec<HighlightSpan>`
  - `pub const PALETTE: [u32; 6]`

- [x] **Step 1: 写失败测试**

在 `highlight.rs` 末尾追加：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_and_menu_order() {
        assert_eq!(HighlightScheme::from_name("ews"), HighlightScheme::ErrorWarning);
        assert_eq!(HighlightScheme::from_name("UNIX"), HighlightScheme::UnixShell);
        assert_eq!(HighlightScheme::from_name(" standard_keywords "), HighlightScheme::Standard);
        assert_eq!(HighlightScheme::from_name("per_line"), HighlightScheme::PerLine);
        assert_eq!(HighlightScheme::from_name("bogus"), HighlightScheme::Default);
        assert_eq!(
            HighlightScheme::MENU.map(HighlightScheme::key),
            ["default", "error_warning", "unix_shell", "cisco", "sql", "standard"]
        );
    }

    #[test]
    fn phrase_beats_word_and_spans_do_not_overlap() {
        let spans = find_spans("permission denied for user", HighlightScheme::ErrorWarning);
        assert_eq!(spans.len(), 1, "短语整体一条: {spans:?}");
        assert_eq!((spans[0].start, spans[0].end), (0, 17));
        assert_eq!(spans[0].color, 0xff6060);
    }

    #[test]
    fn unix_comment_colors_whole_line() {
        let spans = find_spans("# echo $HOME", HighlightScheme::UnixShell);
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].start, spans[0].end), (0, 12));
        assert_eq!(spans[0].color, 0x60ff60);
    }

    #[test]
    fn ipv4_and_mac_boundaries_match_csharp() {
        let spans = find_spans(
            "inet 192.168.1.10 netmask 255.255.255.0 ether 82:37:a3:fe:87:0b",
            HighlightScheme::ErrorWarning,
        );
        let texts: Vec<&str> = spans
            .iter()
            .map(|s| &"inet 192.168.1.10 netmask 255.255.255.0 ether 82:37:a3:fe:87:0b"[s.start..s.end])
            .collect();
        assert!(texts.contains(&"192.168.1.10"), "{texts:?}");
        assert!(texts.contains(&"82:37:a3:fe:87:0b"), "{texts:?}");
        assert!(!texts.contains(&"255.255.255.0"), "netmask 不应命中: {texts:?}");
    }

    #[test]
    fn standard_timestamp_and_null() {
        let line = "[ 67705.015] value = none";
        let spans = find_spans(line, HighlightScheme::Standard);
        assert!(spans.iter().any(|s| s.color == 0xffff36));
        assert!(spans.iter().any(|s| s.color == 0xff4dff));
    }

    #[test]
    fn default_and_per_line_have_no_rules() {
        assert!(find_spans("error http://x", HighlightScheme::Default).is_empty());
        assert!(find_spans("error http://x", HighlightScheme::PerLine).is_empty());
    }
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-term highlight::tests -v`
Expected: FAIL，模块不存在。

- [x] **Step 3: 实现**

- 在 `comtool-term/Cargo.toml` 增加 `regex = { workspace = true }`。
- `PALETTE = [0xff6060, 0x60ff60, 0xffff36, 0x6060ff, 0xff4dff, 0x36ffff]`。
- 规则表逐条照抄 `SyntaxHighlightRules.cs` 的 `EwsRules`、`UnixRules`、`CiscoRules`、`SqlRules`、`StandardExtraRules`；`StandardRules = EwsRules + StandardExtraRules`。
- 编译期 `Regex::new(...).expect(...)`，用 `std::sync::OnceLock<Vec<Rule>>` 每方案缓存。
- 去掉 `(?<!...)`、`(?=...)`、`(?![...])`；对 IPv4、MAC、`null|none` 三类改为匹配后检查：
  - IPv4/MAC：前一个字符不在 `[0-9A-Za-z_&-]`，后一个字符不在 `[0-9A-Za-z_-]`；
  - `null|none`：前一个字符不在 `[0-9A-Za-z_&-]`，后一个字符不在 `[0-9A-Za-z_-]`。
- `find_spans`：按规则顺序；每个 match 检查已占区间，重叠则跳过；写入 `claimed`；`HighlightSpan` 的 `start/end` 用 `text[..m.start()].chars().count()` 与 `start + m.as_str().chars().count()` 转成字符偏移（与 C# 的 `string.Length`/字符索引对齐），不是字节偏移；`claimed` 也用字符区间。空匹配跳过。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-term highlight::tests -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-term/src/highlight.rs comtool-rs/crates/comtool-term/src/lib.rs comtool-rs/crates/comtool-term/Cargo.toml
git commit -m "feat(rust): 六套语法高亮规则引擎（M4-WP3）"
```

---

### Task 3: 终端按行着色与可见区缓存

**Files:**
- Modify: `comtool-rs/crates/comtool-term/src/term.rs`
- Modify: `comtool-rs/crates/comtool-term/src/lib.rs`
- Test: `comtool-rs/crates/comtool-term/src/term.rs`（模块内测试）

**Interfaces:**
- Consumes: `highlight::{HighlightScheme, find_spans, PALETTE}`；`Term::scroll_to_line`（WP2 Task 1）。
- Produces:
  - `Term.highlight_scheme: HighlightScheme`（默认 `Default`）
  - `pub fn set_highlight_scheme(&mut self, scheme: HighlightScheme)`：清缓存
  - `pub fn highlight_scheme(&self) -> HighlightScheme`
  - `pub fn highlight_cells(&mut self) -> Vec<(u16, u16, u16, u32)>`：可见行 `(row, start_col, end_col, rgb)`；缓存失效时按当前可见行重算
  - `pub fn default_fg(&self) -> u32`
  - 私有 `highlight_rev: u64`、`highlight_cache_rev: u64`、`highlight_cache: Vec<(u16,u16,u16,u32)>`

- [x] **Step 1: 写失败测试**

在 `term.rs` 的测试模块追加：

```rust
#[test]
fn highlight_recolors_only_default_foreground() {
    let mut term = Term::new(40, 6, 100);
    term.set_highlight_scheme(comtool_term::HighlightScheme::ErrorWarning);
    term.write(b"error occurred\r\n");
    term.write(b"\x1b[31mred error\x1b[0m\r\n");
    term.write(b"plain line\r\n");

    let cells = term.highlight_cells();
    let row0: Vec<_> = cells.iter().filter(|c| c.0 == 0).collect();
    assert!(!row0.is_empty(), "第一行 error 必须着色");
    let row1: Vec<_> = cells.iter().filter(|c| c.0 == 1).collect();
    assert!(row1.is_empty(), "显式 ANSI 前景不得覆盖: {row1:?}");
}

#[test]
fn switching_scheme_recolors_existing_lines() {
    let mut term = Term::new(40, 6, 100);
    term.write(b"error: failed\r\n# shell comment\r\n");
    assert!(term.highlight_cells().is_empty(), "默认方案不着色");

    term.set_highlight_scheme(comtool_term::HighlightScheme::UnixShell);
    assert!(
        term.highlight_cells().iter().any(|c| c.3 == 0x60ff60),
        "注释整行变绿"
    );

    term.set_highlight_scheme(comtool_term::HighlightScheme::Default);
    assert!(term.highlight_cells().is_empty(), "切回默认清空");
}

#[test]
fn cjk_span_covers_two_cells() {
    let mut term = Term::new(40, 6, 100);
    term.set_highlight_scheme(comtool_term::HighlightScheme::ErrorWarning);
    term.write("错误 error\r\n".as_bytes());
    let cells = term.highlight_cells();
    let error = cells.iter().find(|c| c.1 == 5).expect("error 起点第 5 格");
    assert_eq!((error.1, error.2), (5, 10), "宽字符占 4 格 + 空格");
}

#[test]
fn cache_invalidates_after_scroll() {
    let mut term = Term::new(20, 3, 100);
    term.set_highlight_scheme(comtool_term::HighlightScheme::ErrorWarning);
    term.write(b"error a\r\nerror b\r\nerror c\r\n");
    term.write(b"plain\r\nplain\r\nplain\r\n");
    assert!(term.highlight_cells().is_empty(), "底部三行无错误");

    term.scroll_to_line(-1);
    assert!(
        !term.highlight_cells().is_empty(),
        "滚动后必须按新的可见行重算，不能返回旧缓存"
    );
}

#[test]
fn alt_screen_is_not_colored() {
    let mut term = Term::new(40, 6, 100);
    term.set_highlight_scheme(comtool_term::HighlightScheme::ErrorWarning);
    term.write(b"\x1b[?1049h");
    term.write(b"error in vim\r\n");
    assert!(term.highlight_cells().is_empty());
    term.write(b"\x1b[?1049l");
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-term highlight_recolors -v`
Expected: FAIL，`set_highlight_scheme` 未定义。

- [x] **Step 3: 实现**

- `Term` 增加 `highlight_scheme: HighlightScheme`、`highlight_rev: u64`、`highlight_cache_rev: u64`、`highlight_cache: Vec<(u16,u16,u16,u32)>`。
- 在 `write`、`scroll`、`resize`、`set_highlight_scheme` 中 `highlight_rev = highlight_rev.wrapping_add(1)`；`set_highlight_scheme` 同时清空缓存。
- `highlight_cells(&mut self)`：
  1. 若 scheme 为 `Default` 或 `ALT_SCREEN` 激活 → 清空缓存并返回空。
  2. 若 `highlight_cache_rev == highlight_rev` → 直接返回缓存。
  3. 否则重算当前可见行：`offset = display_offset() as i32`，`row_abs = line + offset`，`0..rows` 内的行逐行组装文本与 `(char, start_col, width)`；`find_spans` 得到字符偏移，映射为 cell `[start, end)`；只保留 `fg == NamedColor::Foreground` 的格子（与 C# 只判断前景模式一致，不额外要求背景默认）。
  4. 缓存并记录 `highlight_cache_rev = highlight_rev`，返回克隆。
- `recolor_line` 的宽字符映射照 C#：`cell_start[x]` 为该格首字符在行文本中的偏移，`cell_end[x] = cell_start[x] + 该格字符数`；span 与格子相交即着色，宽字符续格（width 0）不参与。
- `default_fg`：`resolve_color(self.term.grid().cursor.template.fg, self.term.colors())`。
- `lib.rs` 导出 `HighlightScheme`、`HighlightSpan`、`find_spans`、`PALETTE`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-term -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-term/src/term.rs comtool-rs/crates/comtool-term/src/lib.rs
git commit -m "feat(rust): 终端按行语法高亮与可见区缓存（M4-WP3）"
```

---

### Task 4: 应用菜单子菜单、Tab 接入与持久化

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/app_menu.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/tabs.rs`
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs`
- Modify: `comtool-rs/crates/comtool-app/src/smoke.rs`（`Tab::new` 调用点）
- Modify: `comtool-rs/crates/comtool-app/src/sftp_ui.rs`（测试内 `Tab::new` 调用点）
- Test: `comtool-rs/crates/comtool-app/tests/highlight_ui.rs`

**Interfaces:**
- Consumes: `HighlightScheme`、`Term::set_highlight_scheme/highlight_cells/default_fg`、`TerminalConfig`。
- Produces:
  - `ComtoolApp.highlight_scheme: HighlightScheme`
  - `ComtoolApp::set_highlight_scheme(&mut self, scheme)`：改所有 tab 的 term、写 `cfg.terminal.syntax_highlight`、`save_config()`
  - `Tab::new(..., scheme: HighlightScheme)`
  - `Term::highlight_cells` 提供的可见行着色区间（仅改前景色，不画背景）

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-app/tests/highlight_ui.rs`：

```rust
use comtool_core::AppConfig;
use comtool_term::HighlightScheme;

fn app(tag: &str, scheme: &str) -> (comtool_app::app::ComtoolApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-hl-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        format!(r#"{{"terminal":{{"syntaxHighlight":"{scheme}","fontSize":14.5}},"keep":1}}"#),
    )
    .unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().unwrap();
    (comtool_app::app::ComtoolApp::new(cfg, fonts, path.clone()), path)
}

#[test]
fn startup_scheme_applies_to_new_tabs() {
    let (mut app, _) = app("start", "unix_shell");
    assert_eq!(app.highlight_scheme, HighlightScheme::UnixShell);
    let idx = app.new_tab_plain("t");
    assert_eq!(app.tabs[idx].term.highlight_scheme(), HighlightScheme::UnixShell);
}

#[test]
fn changing_scheme_persists_and_updates_tabs() {
    let (mut app, path) = app("set", "default");
    let idx = app.new_tab_plain("t");
    app.set_highlight_scheme(HighlightScheme::Sql);
    assert_eq!(app.tabs[idx].term.highlight_scheme(), HighlightScheme::Sql);

    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["terminal"]["syntaxHighlight"], "sql");
    assert_eq!(raw["terminal"]["fontSize"], 14.5);
    assert_eq!(raw["keep"], 1);
}

#[test]
fn menu_lists_six_schemes_without_per_line() {
    assert_eq!(
        HighlightScheme::MENU.map(HighlightScheme::key),
        ["default", "error_warning", "unix_shell", "cisco", "sql", "standard"]
    );
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test highlight_ui -v`
Expected: FAIL，`highlight_scheme` / `set_highlight_scheme` 不存在。

- [x] **Step 3: 实现**

- `ComtoolApp::new`：`highlight_scheme: HighlightScheme::from_name(&cfg.terminal.syntax_highlight)`。
- `Tab::new` 增加 `scheme` 参数并在构造后 `term.set_highlight_scheme(scheme)`；更新 `app.rs`、`tabs.rs` 测试、`smoke.rs`、`sftp_ui.rs` 内全部调用点（`rg 'Tab::new\('` 必须无遗漏）。
- `new_tab_plain` 及其余 4 个打开函数传 `self.highlight_scheme`。
- `set_highlight_scheme`：遍历 tabs 设置；写 `cfg.terminal.syntax_highlight = scheme.key().into()`；`save_config()`。
- `app_menu::menu_body` 在 `查找` 之后插入 `ui.menu_button("语法高亮", ...)`，六个 `selectable_label`，选中项打勾；点击调 `set_highlight_scheme`。
- `term_view`：计算 `let highlights = tab.term.highlight_cells();`；在字形循环里，若 `(g.row, g.col)` 落在某个 span 且 `g.fg == tab.term.default_fg()`，用该 span 的 `rgb` 绘制字形；宽字符只看起始列。不要改 `CellInfo`、不要改 ANSI 调色板。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test highlight_ui -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/app_menu.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/src/tabs.rs comtool-rs/crates/comtool-app/src/term_view.rs comtool-rs/crates/comtool-app/tests/highlight_ui.rs
git commit -m "feat(rust): 语法高亮菜单与终端绘制接入（M4-WP3）"
```

---

### Task 5: PTY 字节流关键字着色器

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/src/keyword.rs`
- Modify: `comtool-rs/crates/comtool-zmodem/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-zmodem/Cargo.toml`
- Test: `comtool-rs/crates/comtool-zmodem/tests/keyword.rs`

**Interfaces:**
- Produces:
  - `pub struct KeywordHighlighter`；`new()`、`transform(&mut self, &[u8]) -> Vec<u8>`、`flush_pending(&mut self) -> Vec<u8>`、`has_pending(&self) -> bool`
  - 常量 `HOLD_LIMIT = 24`、`FLUSH_MS = 15`

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-zmodem/tests/keyword.rs`：

```rust
use comtool_zmodem::keyword::KeywordHighlighter;

fn s(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn colors_error_and_success_with_sgr() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"error: failed\nsuccess\n"));
    assert!(out.contains("\x1b[38;2;255;107;107merror"));
    assert!(out.contains("\x1b[38;2;126;231;135msuccess"));
    assert!(out.contains("\x1b[39m"));
}

#[test]
fn explicit_ansi_foreground_wins() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"\x1b[31merror\x1b[0m error\n"));
    assert!(out.starts_with("\x1b[31merror\x1b[0m"));
    assert!(out.ends_with("\x1b[38;2;255;107;107merror\x1b[39m\n"));
}

#[test]
fn url_is_underlined_and_boolean_uses_group() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"see https://example.com and [ok] = false\n"));
    assert!(out.contains("\x1b[4mhttps://example.com\x1b[24m"));
    assert!(out.contains("\x1b[38;2;255;107;107mfalse\x1b[39m"));
}

#[test]
fn split_keyword_is_held_then_flushed() {
    let mut h = KeywordHighlighter::new();
    let first = h.transform(b"inf");
    assert!(first.is_empty(), "可能继续为 info，应暂存");
    assert!(h.has_pending());
    let second = s(&h.transform(b"o\n"));
    assert!(second.contains("\x1b[38;2;102;224;255minfo"));
    assert!(!h.has_pending());
}

#[test]
fn pending_is_released_by_flush() {
    let mut h = KeywordHighlighter::new();
    assert!(h.transform(b"i").is_empty());
    let out = s(&h.flush_pending());
    assert_eq!(out, "i");
    assert!(!h.has_pending());
}

#[test]
fn binary_and_invalid_utf8_pass_through() {
    let mut h = KeywordHighlighter::new();
    let raw = b"a\x00error";
    assert_eq!(h.transform(raw), raw.to_vec());
    let gbk = [0xff, 0xfe, b'e', b'r', b'r', b'o', b'r'];
    let out = h.transform(&gbk);
    assert_eq!(out, gbk.to_vec());
}

#[test]
fn escape_sequences_pass_through_untouched() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"\x1b]0;title\x07error\n"));
    assert!(out.starts_with("\x1b]0;title\x07"));
    assert!(out.contains("error"));
}

#[test]
fn long_plain_text_is_not_held() {
    let mut h = KeywordHighlighter::new();
    let text = b"the quick brown fox jumps over the lazy dog";
    let out = h.transform(text);
    assert_eq!(out, text);
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-zmodem --test keyword -v`
Expected: FAIL，模块不存在。

- [x] **Step 3: 实现**

- 在 `Cargo.toml` 增加 `regex = { workspace = true }`。
- 逐条移植 `MobaKeywordHighlighter.cs` 的 8 条规则与颜色；Rust 不支持 lookaround：
  - URL、Error、Success、Warning、Magenta、Cyan 去掉前后断言，匹配后按 C# 字符集合检查左/右边界；
  - 布尔规则用 `[=>"':.,;({[]\s*(false|no|ko)` 捕获组，再手工检查后一字符是否属于 `[]=>"':.,;)} ]` 或文本末尾。
- `transform`：
  1. 含 `0x00` → 原样返回，不改状态。
  2. 拼接 `escape_carry`；逐字节扫描：普通字节进 `text` 缓冲；遇 `0x1b` 先 `flush_text(allow_hold=false)`，再整段透传 CSI（到 `0x40..=0x7e`）或 OSC（`\x07` 或 `ESC \`），未完结存入 `escape_carry`。
  3. `flush_text(allow_hold=true)`：UTF-8 解码（不完整尾部留到下次，非法字节先吐出暂存再原样吐出整段）；`text_carry + decoded`；`find_hold_length` 求尾部暂存；非默认 fg/bg 时原样输出；否则 `emit_highlighted`。
- `find_hold_length` 照 C#：空/换行结尾返回 0；若整段以某 phrase 结尾返回 0；从 `min(24, len)` 往下找“尾部是某 phrase 的前缀”。
- `emit_highlighted`：每条规则按顺序写入 `colors[i]`（`??=` 语义），再按连续同色分段；URL 用 `\x1b[4m`/`\x1b[24m`，其余 `\x1b[38;2;R;G;Bm` / `\x1b[39m`。
- `update_sgr`：照 C# 解析 `0/39/49/30-37/90-97/40-47/100-107/38/48` 与冒号形式，维护 `foreground_default`/`background_default`。
- `export` 到 `lib.rs`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-zmodem --test keyword -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-zmodem/src/keyword.rs comtool-rs/crates/comtool-zmodem/src/lib.rs comtool-rs/crates/comtool-zmodem/Cargo.toml comtool-rs/crates/comtool-zmodem/tests/keyword.rs
git commit -m "feat(rust): PTY 字节流关键字着色器（M4-WP3）"
```

---

### Task 6: 接入 TabZmodem 与 15 ms 补发

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/zmodem_tab.rs`
- Test: `comtool-rs/crates/comtool-app/src/tabs.rs`（模块内测试）

**Interfaces:**
- Consumes: `KeywordHighlighter`。
- Produces:
  - `TabZmodem.keyword: KeywordHighlighter`、`last_inbound: Option<Instant>`
  - `TabZmodem::feed` 对普通终端字节做 `transform`
  - `TabZmodem::poll` 在距最后入站 ≥15 ms 时追加 `flush_pending`
  - `TabZmodem::has_pending_keyword(&self) -> bool`（测试与调试用）

- [x] **Step 1: 写失败测试**

在 `tabs.rs` 测试模块追加：

```rust
#[test]
fn pump_rx_highlights_keywords_and_flushes_pending() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut tab = Tab::new(1, "t", 40, 6, 100, comtool_term::HighlightScheme::Default);
    tab.conn = Some(Box::new(LoopConn {
        rx,
        sent: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
    }));

    tx.send(b"err".to_vec()).unwrap();
    tab.pump_rx();
    assert!(
        tab.zmodem.has_pending_keyword(),
        "err 是 error 的前缀，应仍在暂存"
    );

    std::thread::sleep(std::time::Duration::from_millis(20));
    let flushed = tab.zmodem.poll();
    tab.term.write(&flushed);
    // 着色器本身已在 keyword 单测覆盖；此处验证不丢字节、能补发。
    assert!(tab.term.visible_text().join("").contains("err"));
}

#[test]
fn binary_chunk_is_not_mutated() {
    let mut z = TabZmodem::new();
    let out = z.feed(b"\x00\x01error");
    assert_eq!(out, b"\x00\x01error".to_vec());
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app pump_rx_highlights -v`
Expected: FAIL，`Tab::new` 参数不匹配或 `poll` 未补发。

- [x] **Step 3: 实现**

- `TabZmodem` 增加 `keyword: KeywordHighlighter`、`last_inbound: Option<Instant>`。
- `feed` 的普通分支：`self.last_inbound = Some(Instant::now()); self.keyword.transform(data)` 后再返回；Zmodem 会话分支不经过关键字着色。
- `poll`：去掉 `session.is_none()` 时的提前返回；先处理会话事件得到 `out`，最后若 `last_inbound` 存在且 `elapsed() >= 15 ms` → `out.extend(self.keyword.flush_pending())`、`last_inbound = None`。
- 当 `feed` 返回空但有关键字暂存时，`poll` 的 15 ms 补发仍能送达。
- `app.ui` 里若任一 tab `zmodem.has_pending_keyword()` → `ctx.request_repaint_after(Duration::from_millis(15))`，避免等待下一次输入或 100 ms 低频重绘。
- 每个 `Tab` 的 `TabZmodem` 独立状态。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app tabs::tests -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/zmodem_tab.rs comtool-rs/crates/comtool-app/src/tabs.rs
git commit -m "feat(rust): 关键字着色接入 TabZmodem 并 15ms 补发（M4-WP3）"
```

---

### Task 7: VM 验收与截图

**Files:**
- Create: `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp3-report.md`
- Create: `docs/superpowers/plans/assets/m4-wp3-highlight.png`
- Create: `docs/superpowers/plans/assets/m4-wp3-keyword.png`

- [x] **Step 1: 本机测试与 clippy**

Run: `cargo test --workspace`
Expected: 0 failed。
Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 无告警。

- [x] **Step 2: VM 原生构建**

在 `172.16.66.163` 执行（不终止 C# 进程）：
`set AWS_LC_SYS_PREBUILT_NASM=1 && cargo build -p comtool-app`
Expected: 构建成功。

- [x] **Step 3: 功能验收**

- 方案 `error_warning`：`ls /no/such` 输出 `No such file or directory`，`error`/`not found` 着色；显式 ANSI 彩色输出不被覆盖。
- 方案 `unix_shell`：`# comment`、`$VAR`、`echo`、`if` 着色；与 C# 同规则对照。
- 方案 `cisco`/`sql`/`standard`：各取一条代表行对照。
- 字节流：`printf 'erro' && sleep 0.3 && printf 'r\n'` 在 15 ms 后能补发，不丢字符。
- 方案切换后可见行重染；滚入历史区的行同样按当前方案显示；重启保持。

- [x] **Step 4: 截图**

用 RDP/PrintWindow 保存两张图，记录 SHA-256。

- [x] **Step 5: 回填并提交**

在 report 记录命令、结果、截图哈希、与 C# 同屏颜色对照。提交：

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp3-report.md docs/superpowers/plans/assets/m4-wp3-*.png
git commit -m "docs(rust): M4-WP3 语法高亮验收回填"
```
