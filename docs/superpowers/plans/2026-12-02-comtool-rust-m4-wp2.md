# M4-WP2 查找、主题与关于实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 补上终端内查找（Ctrl+Shift+F、计数、上一个/下一个、循环、命中高亮）、明暗主题切换与持久化、`☰` 应用菜单、About COMTool 对话框。

**Architecture:** `comtool-term` 增加跨回滚的只读查找索引与滚动定位；`comtool-app` 增加 `theme.rs`（主题结构与 egui `Visuals`）、`find_ui.rs`（查找状态与底部浮条）、`about.rs`（关于窗口）以及标签栏左侧应用菜单。主题只改界面资源，终端 ANSI 调色板不变。

**Tech Stack:** Rust 2024 / egui 0.37 / `alacritty_terminal` 0.26 grid 访问 / 既有 `serde_json`、`rfd`。本 WP 不新增第三方 crate。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.2、§3.3、§3.6、§4、§5、§7、§8）。C# 行为源：`avalonia/src/COMTool.App/Views/MainWindow.axaml`（SearchBar、TitleBar 菜单）、`MainWindow.axaml.cs`（查找条、`ShowAboutAsync`、`ApplyTheme`）、`avalonia/src/COMTool.App/Styles/ThemeLight.axaml`、`ThemeDark.axaml`。

## Global Constraints

- 依赖仅限 MIT/Apache-2.0/BSD；本 WP 不新增 crate。
- 用户可见文案照 spec/C# 原文：`查找`、`输入查找文本，Enter 下一个`、`上一个`、`下一个`、`关闭`、`Light theme`、`Dark theme`、`About COMTool`。
- 查找上限 `MAX_SEARCH_HITS = 10000`（来源：`XTerm.NET.dll` 中 `XTerm.Search.BufferSearch.MaxHits` 常量 `0x2710`）；超过时计数追加 `+`。
- 命中匹配大小写不敏感、按行匹配、跨回滚、末尾循环；不跨行拼接。
- 主题规范化：忽略大小写，仅 `"dark"` 为深色，其余回落浅色；切换立即写盘。
- 查找与主题都不改终端 16 色 ANSI 调色板。
- 新增代码 `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- 中文注释；提交信息用 `feat(rust):` / `test(rust):` / `fix(rust):` / `docs(rust):`。

## Review Focus

1. **跨回滚命中**：写到 10000 行回滚上限后，历史区仍可搜到；滚动出屏的命中计数不丢。
2. **循环边界**：最后一个命中按“下一个”回到第一个，第一个按“上一个”回到最后一个；无命中时按钮不改变计数。
3. **滚动定位**：命中行必须滚入可见区；定位不改变缓冲区内容，不触发终端重排。
4. **输入门控**：查找条聚焦时按键只进输入框，不写入终端；关闭后终端恢复输入。
5. **宽字符映射**：CJK 命中按 cell 宽度覆盖两格；计数按“命中次数”而不是格数。
6. **主题一致**：切换后标签栏、侧栏、SFTP 面板、工具窗口、对话框同步换色；重启后保持。
7. **关于窗口**：路径取实际 `cfg_path`，未加载显示 `(not loaded)`；5 个链接可点击；`OK` 右对齐。

---

### Task 1: 终端查找索引与滚动定位

**Files:**
- Modify: `comtool-rs/crates/comtool-term/src/term.rs`
- Modify: `comtool-rs/crates/comtool-term/src/lib.rs`
- Test: `comtool-rs/crates/comtool-term/src/term.rs`（模块内测试）

**Interfaces:**
- Produces:
  - `pub struct SearchMatch { pub line: i32, pub start: u16, pub end: u16 }`（`end` 为开区间，单位 cell 列）
  - `pub fn search(&self, needle: &str, limit: usize) -> (Vec<SearchMatch>, bool)`：`bool = truncated`
  - `pub fn scroll_to_line(&mut self, line: i32)`
  - `pub fn display_offset(&self) -> usize`

- [x] **Step 1: 写失败测试**

在 `term.rs` 的 `#[cfg(test)] mod tests` 追加：

```rust
#[test]
fn search_is_case_insensitive_and_keeps_scrollback() {
    let mut term = Term::new(20, 4, 100);
    term.write(b"first HELLO\r\nsecond hello\r\nthird\r\n");
    let (hits, truncated) = term.search("hello", 10_000);
    assert!(!truncated);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].line, 0);
    assert_eq!((hits[0].start, hits[0].end), (6, 11));
    assert_eq!(hits[1].line, 1);
}

#[test]
fn search_reports_truncation_and_handles_cjk() {
    let mut term = Term::new(20, 4, 100);
    term.write("中文中文\r\n".as_bytes());
    let (hits, _) = term.search("中文", 1);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].start, hits[0].end), (0, 4), "两个宽字符覆盖 4 格");
    let (hits, truncated) = term.search("中文", 1);
    assert!(truncated, "命中数超过 limit 必须标记截断");
    let _ = hits;
}

#[test]
fn scroll_to_line_moves_history_into_view() {
    let mut term = Term::new(20, 4, 100);
    for i in 0..40 {
        term.write(format!("line {i}\r\n").as_bytes());
    }
    let (hits, _) = term.search("line 5", 10);
    let target = hits[0].line;
    assert!(target < 0, "该行应已滚入历史: {target}");
    term.scroll_to_line(target);
    let offset = term.display_offset();
    assert!(offset > 0, "必须滚入历史区");
    assert!(
        (0..4).any(|row| term.visible_text()[row].contains("line 5")),
        "目标行必须可见: {:?}",
        term.visible_text()
    );
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-term search_is_case_insensitive -v`
Expected: FAIL，`search` 未定义。

- [x] **Step 3: 实现**

- `search`：`let top = self.term.grid().topmost_line().0; let bottom = self.term.grid().bottommost_line().0;` 逐行构建 `Vec<(char, u16 start, u16 width)>`（`Flags::WIDE_CHAR_SPACER`/`LEADING_WIDE_CHAR_SPACER` 跳过）。
- 每行去掉尾部空格后，用 `char_eq_fold`（`a == b || a.to_lowercase().eq(b.to_lowercase())`，单字符展开取首个）做滑窗比较；命中 `start = cells[i].1`，`end = cells[i + n - 1].1 + cells[i + n - 1].2`，这样 CJK 双宽字符覆盖 2 格而不是按字符数计。
- 每行最多补充到 `limit`；不足一行时也按字符推进，不重复计数；累计达到 `limit` 且仍有剩余命中 → `truncated = true`。
- `scroll_to_line`：目标 `offset = (rows as i32 / 2) - line`，钳位 `0..=grid.history_size()`，调 `self.scroll(offset - current)`（走公共滚动入口，保证高亮缓存版本号推进）。
- `display_offset` 返回 `self.term.grid().display_offset()`。
- `lib.rs` 的 `pub use term::{...}` 增加 `SearchMatch`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-term -v`
Expected: PASS（原有用例不回归）。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-term/src/term.rs comtool-rs/crates/comtool-term/src/lib.rs
git commit -m "feat(rust): 终端跨回滚查找索引与定位（M4-WP2）"
```

---

### Task 2: 主题结构与 egui 视觉映射

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/theme.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Test: `comtool-rs/crates/comtool-app/src/theme.rs`（模块内测试）

**Interfaces:**
- Produces:
  - `pub enum Skin { Light, Dark }`（`#[derive(Clone, Copy, Debug, PartialEq, Eq)]`）、`pub fn normalize_skin(raw: &str) -> Skin`
  - `pub struct Theme { pub window_bg, window_text, border, titlebar_bg, titlebar_fg, rail_bg, rail_active, panel_bg, section_text, tab_bar_bg, tab_unsel_bg, tab_sel_bg, tab_sel_fg, status_bg, mon_seg_bg, mon_seg_border, mon_seg_hot, accent, danger, selection, search_hit, search_current: egui::Color32 }`
  - `impl Theme { pub fn for_skin(skin: Skin) -> Self; pub fn visuals(&self) -> egui::Visuals }`
  - `pub fn apply(ctx: &egui::Context, theme: &Theme)`

- [x] **Step 1: 写失败测试**

在 `theme.rs` 末尾追加：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_normalization_matches_csharp() {
        assert!(matches!(normalize_skin("dark"), Skin::Dark));
        assert!(matches!(normalize_skin("DARK"), Skin::Dark));
        assert!(matches!(normalize_skin(" dark "), Skin::Dark));
        assert!(matches!(normalize_skin("light"), Skin::Light));
        assert!(matches!(normalize_skin(""), Skin::Light));
        assert!(matches!(normalize_skin("whatever"), Skin::Light));
    }

    #[test]
    fn key_colors_match_theme_resources() {
        let light = Theme::for_skin(Skin::Light);
        assert_eq!(light.window_bg, egui::Color32::from_rgb(0xff, 0xff, 0xff));
        assert_eq!(light.window_text, egui::Color32::from_rgb(0x1c, 0x1c, 0x1c));
        assert_eq!(light.border, egui::Color32::from_rgb(0xb4, 0xb4, 0xb4));
        assert_eq!(light.status_bg, egui::Color32::from_rgb(0xf0, 0xf0, 0xf0));
        assert_eq!(light.rail_bg, egui::Color32::from_rgb(0xe6, 0xe6, 0xe6));

        let dark = Theme::for_skin(Skin::Dark);
        assert_eq!(dark.window_bg, egui::Color32::from_rgb(0x21, 0x21, 0x21));
        assert_eq!(dark.window_text, egui::Color32::from_rgb(0xbc, 0xbc, 0xbd));
        assert_eq!(dark.border, egui::Color32::from_rgb(0x3a, 0x3a, 0x3a));
        assert_eq!(dark.status_bg, egui::Color32::from_rgb(0x21, 0x21, 0x21));
        assert_eq!(dark.rail_bg, egui::Color32::from_rgb(0x26, 0x26, 0x26));
        assert_eq!(dark.tab_sel_bg, egui::Color32::from_rgb(0x0f, 0x88, 0xeb));
    }

    #[test]
    fn visuals_follow_theme_text_and_panel() {
        let light = Theme::for_skin(Skin::Light);
        let v = light.visuals();
        assert_eq!(v.panel_fill, light.window_bg);
        assert_eq!(v.window_fill, light.window_bg);
        assert_eq!(v.override_text_color, Some(light.window_text));

        let dark = Theme::for_skin(Skin::Dark);
        assert!(dark.visuals().dark_mode);
        assert!(!light.visuals().dark_mode);
    }
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app theme::tests -v`
Expected: FAIL，`theme` 模块不存在。

- [x] **Step 3: 实现**

- `normalize_skin`：`raw.trim().eq_ignore_ascii_case("dark")` → `Dark`，否则 `Light`。
- 颜色按下表写死（来源 `ThemeLight.axaml` / `ThemeDark.axaml`）：

| 字段 | Light | Dark |
|---|---|---|
| `window_bg` / `panel_bg` | `#ffffff` | `#212121` |
| `window_text` | `#1c1c1c` | `#bcbcbd` |
| `border` | `#b4b4b4` | `#3a3a3a` |
| `titlebar_bg` | `#ffffff` | `#212121` |
| `titlebar_fg` | `#000000` | `#ffffff` |
| `rail_bg` | `#e6e6e6` | `#262626` |
| `rail_active` | `#0f88eb` | `#0f88eb` |
| `section_text` | `#3c4043` | `#d0d0d0` |
| `tab_bar_bg` | `#ffffff` | `#212121` |
| `tab_unsel_bg` | `#e6e6e6` | `#2d2d2d` |
| `tab_sel_bg` | `#ffffff` | `#0f88eb` |
| `tab_sel_fg` | `#1c1c1c` | `#ffffff` |
| `status_bg` | `#f0f0f0` | `#212121` |
| `mon_seg_bg` | `#ffffff` | `#2b2b2b` |
| `mon_seg_border` | `#d0d0d0` | `#3a3a3a` |
| `mon_seg_hot` | `#d84a2f` | `#ff6b6b` |
| `accent` | `#0f88eb` | `#0f88eb` |
| `danger` | `#d13438` | `#ff6b6b` |
| `selection` | `(70,120,255,90)` | `(70,120,255,120)` |
| `search_hit` | `#fff3b0` | `#5c4b00` |
| `search_current` | `#ffb74d` | `#b35c00` |

- `visuals()`：以 `egui::Visuals::light()/dark()` 为底，设 `panel_fill`、`window_fill`、`extreme_bg_color`、`faint_bg_color`、`override_text_color`、`widgets.noninteractive.bg_stroke` / `widgets.inactive.bg_stroke` 用 `border`，`selection.bg_fill` 用 `accent` 加透明度。
- `apply`：`ctx.set_visuals(theme.visuals())`。
- `lib.rs` 增加 `pub mod theme;`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app theme::tests -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/theme.rs comtool-rs/crates/comtool-app/src/lib.rs
git commit -m "feat(rust): 明暗主题结构与 egui 视觉映射（M4-WP2）"
```

---

### Task 3: 应用菜单、主题切换与持久化

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/app_menu.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Test: `comtool-rs/crates/comtool-app/tests/theme_ui.rs`

**Interfaces:**
- Consumes: `theme::{Skin, Theme, normalize_skin, apply}`。
- Produces:
  - `ComtoolApp.theme: Theme`、`ComtoolApp.applied_skin: Option<Skin>`、`ComtoolApp.about_open: bool`。`find: FindState` 在 Task 4 加入，本任务不建该字段。
  - `pub fn menu_button(app: &mut ComtoolApp, ui: &mut egui::Ui)`
  - `ComtoolApp::set_skin(&mut self, skin: Skin)`：改 `cfg.skin`、`self.theme`、`save_config()`。
  - `ComtoolApp::save_config` 已存在（`app.rs`），直接调用；失败只记 `eprintln!`，不阻断 UI。

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-app/tests/theme_ui.rs`：

```rust
use comtool_core::AppConfig;

fn app(tag: &str, skin: &str) -> (comtool_app::app::ComtoolApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-theme-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, format!(r#"{{"skin":"{skin}","keep":1}}"#)).unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().unwrap();
    (comtool_app::app::ComtoolApp::new(cfg, fonts, path.clone()), path)
}

#[test]
fn set_skin_persists_and_preserves_unknown_keys() {
    let (mut app, path) = app("persist", "light");
    app.set_skin(comtool_app::theme::Skin::Dark);
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["skin"], "dark");
    assert_eq!(raw["keep"], 1);
    assert_eq!(app.cfg.skin, "dark");
    assert!(app.theme.visuals().dark_mode);
}

#[test]
fn app_starts_with_config_skin() {
    let (app, _) = app("start", "dark");
    assert!(app.theme.visuals().dark_mode);
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test theme_ui -v`
Expected: FAIL，`set_skin` / `theme` 不存在。

- [x] **Step 3: 实现**

- `ComtoolApp::new`：`theme: Theme::for_skin(normalize_skin(&cfg.skin))`、`applied_skin: None`、`about_open: false`。
- `set_skin`：`normalize_skin` 后写 `cfg.skin = match skin { Dark => "dark", Light => "light" }.into()`，更新 `theme`，`save_config()`。
- `app.ui` 开头：若 `applied_skin != Some(normalize_skin(&cfg.skin))` → `theme::apply(ui.ctx(), &self.theme)`、`applied_skin = Some(...)`。
- 标签栏：在 `egui::Panel::top("comtool_tabs")` 的 `ui.horizontal` 最前面加 `app_menu::menu_button(self, ui)`（按钮文本 `☰`，`on_hover_text("应用菜单")`）。同一 `Panel::top` 的返回 `response` 上挂 `.context_menu(|ui| app_menu::menu_body(app, ui))`，实现右键标签栏打开同一菜单。
- `menu_body` 顺序：`Light theme`、`Dark theme`、分隔线、`查找`（本任务先 `add_enabled(false, ...)` 占位，Task 4 接入 `find.open`）、分隔线、`About COMTool`（置 `about_open = true`）。WP3 在此插入 `语法高亮` 子菜单；WP5 插入 `宏` 子菜单。
- `theme_ui` 测试只覆盖保存与启动；菜单绘制在 WP5 截图验收覆盖。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test theme_ui -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/app_menu.rs comtool-rs/crates/comtool-app/src/lib.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/tests/theme_ui.rs
git commit -m "feat(rust): 应用菜单与主题切换持久化（M4-WP2）"
```

---

### Task 4: 查找状态机与底部查找条

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/find_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs`
- Test: `comtool-rs/crates/comtool-app/tests/find_ui.rs`

**Interfaces:**
- Consumes: `comtool_term::SearchMatch`、`Term::search/scroll_to_line/display_offset`。
- Produces:
  - `pub const MAX_SEARCH_HITS: usize = 10_000;`
  - `pub struct FindState { pub open: bool, pub query: String, pub hits: Vec<SearchMatch>, pub current: Option<usize>, pub truncated: bool, focus_next: bool }`
  - `FindState::open()`、`close()`、`refresh(&mut self, term: &mut Term)`、`next(&mut self, term: &mut Term)`、`previous(&mut self, term: &mut Term)`、`count_text(&self) -> String`
  - `FindState::highlight_rows(&self, term: &Term) -> Vec<(u16, u16, u16, bool)>`：`(row, start_col, end_col, is_current)`，只返回可见行。
  - `pub fn draw_find_bar(app: &mut ComtoolApp, ui: &mut egui::Ui)`

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-app/tests/find_ui.rs`：

```rust
use comtool_app::find_ui::{FindState, MAX_SEARCH_HITS};

fn term_with(lines: &[&str]) -> comtool_term::Term {
    let mut t = comtool_term::Term::new(20, 4, 100);
    for line in lines {
        t.write(format!("{line}\r\n").as_bytes());
    }
    t
}

#[test]
fn refresh_locates_first_hit_and_counts() {
    let mut term = term_with(&["error here", "all good", "ERROR again"]);
    let mut f = FindState::default();
    f.open();
    f.query = "error".into();
    f.refresh(&mut term);
    assert_eq!(f.hits.len(), 2);
    assert_eq!(f.current, Some(0));
    assert_eq!(f.count_text(), "1/2");
    assert!(!f.truncated);
}

#[test]
fn next_and_previous_wrap() {
    let mut term = term_with(&["x", "hit", "y", "hit"]);
    let mut f = FindState::default();
    f.open();
    f.query = "hit".into();
    f.refresh(&mut term);
    assert_eq!(f.current, Some(0));
    f.next(&mut term);
    assert_eq!(f.current, Some(1));
    f.next(&mut term);
    assert_eq!(f.current, Some(0), "末尾循环到首个");
    f.previous(&mut term);
    assert_eq!(f.current, Some(1), "首个循环到末尾");
}

#[test]
fn truncation_appends_plus_and_empty_query_clears() {
    let mut term = term_with(&["hit", "hit", "hit"]);
    let mut f = FindState::default();
    f.open();
    f.query = "hit".into();
    f.hits = vec![];
    f.truncated = true;
    f.current = Some(0);
    // truncated 由 refresh 决定；此处直接验证格式。
    f.hits = vec![comtool_term::SearchMatch { line: 0, start: 0, end: 3 }];
    assert_eq!(f.count_text(), "1/1+");

    f.query.clear();
    f.refresh(&mut term);
    assert!(f.hits.is_empty());
    assert_eq!(f.current, None);
    assert_eq!(f.count_text(), "", "空查询不显示计数（C# 同）");

    f.query = "zzz".into();
    f.refresh(&mut term);
    assert_eq!(f.count_text(), "0/0", "有查询无命中显示 0/0");
}

#[test]
fn limit_is_csharp_constant() {
    assert_eq!(MAX_SEARCH_HITS, 10_000);
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test find_ui -v`
Expected: FAIL，`find_ui` 不存在。

- [x] **Step 3: 实现**

- `FindState::default`：关闭、空查询、空命中、`current=None`、`truncated=false`、`focus_next=false`。
- `open()`：`open=true`、清空 query/hits/current/truncated、`focus_next=true`。
- `close()`：`open=false`、清空命中与当前。
- `refresh`：query 为空 → 清空查询、命中、`current`、`truncated`；否则 `term.search(&query, MAX_SEARCH_HITS)`，`current = 首个命中`，若存在则 `term.scroll_to_line(hit.line)`（统一用 `refresh(&mut self, term: &mut Term)`）。
- `next/previous`：命中为空直接返回；`current = (i ± 1 + len) % len` 后 `scroll_to_line`。
- `count_text`：`query.is_empty()` → `""`；命中为空 → `"0/0"`；否则 `format!("{}/{}{}", cur+1, hits.len(), if truncated {"+"} else {""})`。
- `highlight_rows`：`row = hit.line + term.display_offset() as i32`，只要 `0 <= row < rows`；当前命中 `is_current`。
- `draw_find_bar`：取 `let rect = ui.max_rect();`（终端区），用 `egui::Area::new("comtool_find_bar")`，`fixed_pos(egui::pos2(rect.left() + 9.0, rect.bottom() - 38.0 - 9.0))`，内容宽度 `rect.width() - 18.0`；`Frame` 白底（`theme.panel_bg`）、1 px `theme.border`、`corner_radius(3)`、`inner_margin(8,4)`、固定高 38；内容：`查找`、`TextEdit::singleline(&mut query).hint_text("输入查找文本，Enter 下一个").desired_width(220)`、计数（橙色 `#e65100`）、`上一个`（60×26）、`下一个`（60×26）、`关闭`（56×26）。`Area` 用屏幕坐标，虽在 `CentralPanel` 内调用也不会占布局。
- 打开时 `focus_next` → `response.request_focus()`，清标记。
- 输入变化 → `refresh(term)`；`Enter` → next（Shift 为 previous）；`Esc` → `close()`；`关闭` 同 `Esc`。仅在输入框拥有焦点时处理 Enter/Esc，避免抢占终端按键。
- `open()` 后若活动 tab 已存在，立即清空并聚焦输入框；`focus_next` 只在绘制后请求一次焦点。
- `app.ui` 顶部先处理 `Ctrl+Shift+F`（`i.modifiers.command/ctrl && shift && key_pressed(F)`）→ `find.open()`；若任一标签存在则打开。绘制顺序：`CentralPanel` 内 `draw_term` 后调用 `find_ui::draw_find_bar(self, ui)`（`Area` 以屏幕坐标定位，不占布局）。
- `draw_term` 的 `input_enabled` 改为 `!self.dialog_open && !self.find.open`。
- `term_view::draw_term` 末尾绘制查找高亮：遍历 `find.highlight_rows(&tab.term)`，命中背景 `theme.search_hit`，当前 `theme.search_current`，用 `rect_filled` 画在字形之后、光标之前/之后均可；不改 `CellInfo`。
- `draw_term` 签名增加 `highlight_rows: &[(u16,u16,u16,bool)]` 与 `hit_color/current_color`，由 app 传入，避免 term_view 依赖 app 状态。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test find_ui -v`
Expected: PASS。
Run: `cargo test -p comtool-term -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/find_ui.rs comtool-rs/crates/comtool-app/src/lib.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/src/term_view.rs comtool-rs/crates/comtool-app/tests/find_ui.rs
git commit -m "feat(rust): 终端查找状态机与底部查找条（M4-WP2）"
```

---

### Task 5: 关于窗口

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/about.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Test: `comtool-rs/crates/comtool-app/tests/about_ui.rs`

**Interfaces:**
- Consumes: `ComtoolApp.about_open`、`cfg_path`、`theme`。
- Produces: `pub fn draw_about(app: &mut ComtoolApp, ctx: &egui::Context)`、`pub const LINKS: [(&str, &str); 5]`。

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-app/tests/about_ui.rs`：

```rust
#[test]
fn about_links_and_copy_match_csharp() {
    let links = comtool_app::about::LINKS;
    assert_eq!(links.len(), 5);
    assert_eq!(links[0], ("GitHub", "https://github.com/Neutree/COMTool"));
    assert_eq!(links[1].0, "Releases");
    assert_eq!(links[2].0, "Issues");
    assert_eq!(links[3].0, "LGPL-3.0");
    assert_eq!(links[4].0, "Donate");
    assert_eq!(comtool_app::about::TAGLINE_LINES.len(), 3);
    assert_eq!(comtool_app::about::CONFIG_PATH_PREFIX, "Config path:");
    assert_eq!(comtool_app::about::LICENSE_LINE, "License: LGPL-3.0");
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test about_ui -v`
Expected: FAIL，`about` 模块不存在。

- [x] **Step 3: 实现**

- 常量（均为 `pub const`，供测试与绘制引用）：
  - `TAGLINE_LINES = ["A cross-platform serial port and SSH terminal.", "Open source, created by Neucrack and contributors.", "Welcome to improve it together and add plugins."]`
  - `CONFIG_PATH_PREFIX = "Config path:"`、`LICENSE_LINE = "License: LGPL-3.0"`、`DONATE_LINE = "You can buy me half a cup of coffee if this software helps."`
  - `LINKS` 见测试。
- `draw_about`：`egui::Window::new("About COMTool").open(&mut app.about_open).collapsible(false).resizable(false).default_width(560)`；内容：
  - `COMTool`：`RichText::new("COMTool").size(26.0).strong().color(Color32::from_rgb(0x00,0x96,0x88))`
  - `v0.01`：同色粗体
  - 三行简介
  - `Config path:` 换行 + `app.cfg_path.display()`；路径不存在时显示 `(not loaded)`
  - `License: LGPL-3.0` + 捐赠说明
  - `ui.horizontal_wrapped` 放 5 个 `ui.hyperlink_to(name, url)`
  - 右对齐 `OK`：`ui.with_layout(Layout::right_to_left(Align::Center), |ui| if ui.button("OK").clicked() { app.about_open = false; })`
- `app.ui` 末尾调用 `about::draw_about(self, &ctx)`。
- 菜单 `About COMTool` 已在 Task 3 置位。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test about_ui -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/about.rs comtool-rs/crates/comtool-app/src/lib.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/tests/about_ui.rs
git commit -m "feat(rust): About COMTool 对话框（M4-WP2）"
```

---

### Task 6: 现有硬编码颜色接入主题

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`
- Modify: `comtool-rs/crates/comtool-app/src/sftp_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/net_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/servers_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/sftp_windows.rs`
- Modify: `comtool-rs/crates/comtool-app/src/monitor_ui.rs`

**Interfaces:**
- Consumes: `Theme` 字段。

- [x] **Step 1: 盘点硬编码色**

Run: `grep -rn "Color32::from_rgb|Color32::WHITE|Color32::BLACK|Color32::from_gray" comtool-rs/crates/comtool-app/src`
Expected: 列出全部命中，逐条决定替换为 `app.theme.*` 或保留（终端 ANSI 色、语义红绿不换）。

- [x] **Step 2: 替换**

- 标签栏选中/未选中背景与文字、侧栏轨道与边框、SFTP 面板选中行/警告条、工具窗口底色与边框、对话框底色，改用 `theme` 对应字段。
- 状态栏指标盒改用 `theme.mon_seg_bg` / `mon_seg_border` / `mon_seg_hot`，替换 WP1 的浅/深色内联常量。
- 深浅两套都要能读：不在模块内写死单套色。
- 终端 `default_bg`/ANSI 色不动。

- [x] **Step 3: 手工核对**

Run: `cargo test --workspace`
Expected: 0 failed。
启动 `cargo run -p comtool-app`，依次切换 Light/Dark；核对标签栏、侧栏、SFTP、扫描窗口、服务器窗口、关于窗口无残留浅色块。

- [x] **Step 4: 提交**

```bash
git add comtool-rs/crates/comtool-app/src
git commit -m "feat(rust): 界面硬编码颜色接入主题（M4-WP2）"
```

---

### Task 7: VM 验收与截图

**Files:**
- Create: `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp2-report.md`
- Create: `docs/superpowers/plans/assets/m4-wp2-find.png`
- Create: `docs/superpowers/plans/assets/m4-wp2-dark.png`
- Create: `docs/superpowers/plans/assets/m4-wp2-about.png`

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

- SSH 会话中 `Ctrl+Shift+F`，搜 `root`：计数 >0，`下一个`/`上一个` 循环，Esc 关闭后终端可输入。
- 浅/深主题切换：整窗换色，重启后保持；`config.json` 的 `skin` 与未知键正确。
- About：文案、路径、5 个链接、OK 对齐与 C# 截图一致。

- [x] **Step 4: 截图**

用 RDP/PrintWindow 保存三张图，记录 SHA-256。

- [x] **Step 5: 回填并提交**

在 report 记录命令、结果、截图哈希、C# 对照差异。提交：

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp2-report.md docs/superpowers/plans/assets/m4-wp2-*.png
git commit -m "docs(rust): M4-WP2 查找主题关于验收回填"
```
