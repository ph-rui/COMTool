# M4-WP4 宏核心实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** 在 `comtool-core` 实现宏的持久化模型、旧配置迁移、四类步骤、按键表、`.mxtmacros` 读写、录制合成与逐帧回放状态机。

**Architecture:** 新增 `comtool-core/src/macros.rs`，全部为纯逻辑（可直接 headless 测试）；`AppConfig` 增加 `macros: Vec<MacroConfig>`，加载时在内存完成旧格式迁移；回放做成 `MacroRun::tick(now, sink)` 状态机，由 UI 每帧推进，便于测试与取消。

**Tech Stack:** Rust 2024 / `regex` 工作区依赖 / `serde` / `serde_json`。不引入新 crate。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.5、§4、§5、§7、§8）。C# 行为源：`avalonia/src/COMTool.Core/Macros/{MacroStep,MacroStepDto,MacroDefinition,MacroFile,MacroMigrator,MacroRecorder,MacroRunner}.cs`、`avalonia/src/COMTool.Core/Config/ComtoolConfig.cs`（`MacroConfig`）。

## Global Constraints

- 依赖仅限 MIT/Apache-2.0/BSD；仅新增工作区已有的 `regex` 到 `comtool-core`。
- 配置键与 C# 完全一致：`macros[].id/name/steps/hotkey/text/appendEnter`；步骤 `kind/text/keyDelayMs/key/ms/pattern/timeoutMs`；未知键经 `extra` 保留。
- 旧字段 `text`、`appendEnter` 写回时继续输出（兼容旧版读取）。
- 录制：事件间隔 >1000 ms 插 Sleep，按 10 ms 取整（远离零），上限 1200 ms；文本段合并，Key 步骤切断文本段；控制字符（除 `\t`、`\r`）丢弃。
- 回放：Text 的 `KeyDelayMs=0` 整段发送；>0 逐字符并等待；Key 发 xterm 序列；Sleep 等待；Wait 每 50 ms 轮询、支持 `*`/`?`、超时默认 30 s 后跳过继续。
- `.mxtmacros` 编码：`0:0:0:SLEEPEQUAL<ms>`、`12:<delay>:0:<text>`、`258:<vk>:0:<KEY>`、`4:0:<timeout>:WAIT:<pattern>`；`[MacrosHotkeys]` 每行 `名称=0`。
- 新增代码 `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- 中文注释；提交信息用 `feat(rust):` / `test(rust):` / `fix(rust):` / `docs(rust):`。

## Review Focus

1. **迁移边界**：`steps` 非空时绝不迁移；`text` 为空字符串时不迁移（C# `IsNullOrEmpty`），仅有空白时不生成文本步骤但仍按 `appendEnter` 追加 `RETURN`；迁移只在内存，首次保存写回 `steps` 且保留旧字段。
2. **格式往返**：文本含 `:`、换行、Unicode 时 `.mxtmacros` 导出/导入保持一致；未知步骤类型跳过并给警告，不中断整个文件。
3. **录制取整**：1004 ms → 1000 ms，1005 ms → 1010 ms（远离零），5000 ms → 1200 ms；停止前尾随间隔同样记录。
4. **回放不卡 UI**：Wait 超时后继续后续步骤；取消在任意步骤边界生效；Sleep 0 不等待。
5. **通配符**：`*`/`?` 与 C# 同一拆分语义（两者都当 `.*`），大小写不敏感；无通配符时按整段子串包含；含通配符时逐行匹配。C# 的 `^…$` 未开多行，实际只命中首行；Rust 按行匹配（偏离 11）。
6. **按键表**：26 个键名大小写不敏感；VK 与 xterm 序列逐项与 C# 一致；未知键不发送。
7. **配置兼容**：旧 `macros` 数组读入不丢字段；新写回保持数组顺序。

---

### Task 1: 宏配置模型与旧格式迁移

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`
- Modify: `comtool-rs/crates/comtool-core/src/lib.rs`
- Create: `comtool-rs/crates/comtool-core/src/macros.rs`（先放 DTO 与迁移）
- Modify: `comtool-rs/crates/comtool-core/Cargo.toml`
- Test: `comtool-rs/crates/comtool-core/tests/macros_config.rs`

**Interfaces:**
- Produces:
  - `MacroStepDto { kind: String, text: Option<String>, key_delay_ms: i32, key: Option<String>, ms: i32, pattern: Option<String>, timeout_ms: i32, extra: HashMap<String, Value> }`
  - `MacroConfig { id: String, name: String, steps: Vec<MacroStepDto>, hotkey: Option<String>, text: String, append_enter: bool, extra: HashMap<String, Value> }`
  - `AppConfig.macros: Vec<MacroConfig>`（JSON 键 `macros`）
  - `pub fn migrate_legacy_macros(cfg: &mut AppConfig)`
  - 顶层导出 `MacroConfig`、`MacroStepDto`

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-core/tests/macros_config.rs`：

```rust
use comtool_core::{AppConfig, MacroConfig, MacroStepDto};

#[test]
fn legacy_macro_migrates_to_steps_but_keeps_old_fields() {
    let mut cfg: AppConfig = serde_json::from_str(
        r#"{"macros":[{"id":"a","name":"old","text":"ls -l","appendEnter":true,"future":9}]}"#,
    )
    .unwrap();
    comtool_core::migrate_legacy_macros(&mut cfg);

    let m = &cfg.macros[0];
    assert_eq!(m.steps.len(), 2, "文本 + RETURN");
    assert_eq!(m.steps[0].kind, "text");
    assert_eq!(m.steps[0].text.as_deref(), Some("ls -l"));
    assert_eq!(m.steps[1].kind, "key");
    assert_eq!(m.steps[1].key.as_deref(), Some("RETURN"));
    assert_eq!(m.text, "ls -l");
    assert!(m.append_enter);
    assert_eq!(m.extra["future"], 9);
}

#[test]
fn steps_present_is_never_migrated() {
    let mut cfg: AppConfig = serde_json::from_str(
        r#"{"macros":[{"id":"a","name":"n","text":"legacy","appendEnter":true,
            "steps":[{"kind":"sleep","ms":10}]}]}"#,
    )
    .unwrap();
    comtool_core::migrate_legacy_macros(&mut cfg);
    assert_eq!(cfg.macros[0].steps.len(), 1);
    assert_eq!(cfg.macros[0].steps[0].kind, "sleep");
}

#[test]
fn blank_text_and_false_append_enter() {
    let mut cfg: AppConfig = serde_json::from_str(
        r#"{"macros":[{"id":"a","name":"n","text":"   ","appendEnter":false},
                         {"id":"b","name":"m","text":"","appendEnter":true},
                         {"id":"c","name":"w","text":"   ","appendEnter":true}]}"#,
    )
    .unwrap();
    comtool_core::migrate_legacy_macros(&mut cfg);
    assert!(cfg.macros[0].steps.is_empty());
    assert!(cfg.macros[1].steps.is_empty(), "空字符串不触发迁移（C# 外层用 IsNullOrEmpty）");
    assert_eq!(cfg.macros[2].steps.len(), 1, "空白文本 + appendEnter 只留 RETURN");
    assert_eq!(cfg.macros[2].steps[0].kind, "key");
    assert_eq!(cfg.macros[2].steps[0].key.as_deref(), Some("RETURN"));
}

#[test]
fn config_roundtrip_preserves_macro_unknown_fields() {
    let cfg: AppConfig = serde_json::from_str(
        r#"{"macros":[{"id":"a","name":"n","hotkey":"F5","text":"x",
            "appendEnter":true,"steps":[{"kind":"wait","pattern":"ok","timeoutMs":500,"x":1}]}]}"#,
    )
    .unwrap();
    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains(r#""timeoutMs":500"#));
    assert!(text.contains(r#""x":1"#));
    assert!(text.contains(r#""appendEnter":true"#));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);

    let m: &MacroConfig = &cfg.macros[0];
    assert_eq!(m.hotkey.as_deref(), Some("F5"));
    let dto: &MacroStepDto = &m.steps[0];
    assert_eq!(dto.extra["x"], 1);
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-core --test macros_config -v`
Expected: FAIL，`macros` 字段/类型不存在。

- [x] **Step 3: 实现**

- `Cargo.toml` 增加 `regex = { workspace = true }`（任务 5 使用）。
- 在 `macros.rs` 定义 `MacroStepDto`、`MacroConfig`（均 `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`，`AppConfig` 的 `assert_eq!` 依赖 `PartialEq`）；`Default`：
  - `MacroStepDto.kind = "text"`、`timeout_ms = 30000`；
  - `MacroConfig.append_enter = true`。
- `MacroConfig` 字段顺序按 C#：`id`、`name`、`steps`、`hotkey`、`text`、`appendEnter`。
- `migrate_legacy_macros`：
  ```rust
  for m in &mut cfg.macros {
      if !m.steps.is_empty() { continue; }
      if m.text.is_empty() { continue; } // C# 外层用 IsNullOrEmpty
      if !m.text.trim().is_empty() {
          m.steps.push(MacroStepDto { kind: "text".into(), text: Some(m.text.clone()), ..Default::default() });
      }
      if m.append_enter {
          m.steps.push(MacroStepDto { kind: "key".into(), key: Some("RETURN".into()), ..Default::default() });
      }
  }
  ```
- `AppConfig` 增加 `#[serde(rename = "macros", default)] pub macros: Vec<MacroConfig>`，`Default` 为空。
- `AppConfig::load` 解析后调用 `crate::macros::migrate_legacy_macros(&mut cfg)`（在 session normalize 之后）。
- `lib.rs` 增加 `pub mod macros;` 与导出。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-core --test macros_config -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core/src/config.rs comtool-rs/crates/comtool-core/src/lib.rs comtool-rs/crates/comtool-core/src/macros.rs comtool-rs/crates/comtool-core/Cargo.toml comtool-rs/crates/comtool-core/tests/macros_config.rs
git commit -m "feat(rust): 宏配置模型与旧格式迁移（M4-WP4）"
```

---

### Task 2: 四类步骤、按键表与显示摘要

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/macros.rs`
- Test: `comtool-rs/crates/comtool-core/src/macros.rs`（模块内测试）

**Interfaces:**
- Produces:
  - `pub enum MacroStep { Text { text: String, key_delay_ms: u32 }, Key { key: String }, Sleep { ms: u32 }, Wait { pattern: String, timeout_ms: u32 } }`（`#[derive(Debug, Clone, PartialEq)]`）
  - `impl MacroStep { pub fn summary(&self) -> String; pub fn from_dto(&MacroStepDto) -> Self; pub fn to_dto(&self) -> MacroStepDto; }`
  - `pub struct Macro { pub id: String, pub name: String, pub steps: Vec<MacroStep>, pub hotkey: Option<String>, pub text: String, pub append_enter: bool, pub extra: HashMap<String, Value> }`（`#[derive(Debug, Clone, PartialEq)]`；`Default` 的 `append_enter = true`；`text`/`append_enter`/`extra` 仅为配置往返保留）
  - `pub struct MacroKeys;`：`ALL: [&str; 26]`、`sequence(name: &str) -> Option<&'static str>`、`vk_code(name: &str) -> Option<u32>`
  - `Macro::from_config`、`Macro::to_config`

- [x] **Step 1: 写失败测试**

在 `macros.rs` 末尾追加：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_match_csharp() {
        assert_eq!(MacroStep::Text { text: "echo hi".into(), key_delay_ms: 0 }.summary(), "\"echo hi\"");
        assert_eq!(
            MacroStep::Text { text: "line1\nline2".into(), key_delay_ms: 0 }.summary(),
            "\"line1…\""
        );
        assert_eq!(MacroStep::Key { key: "RETURN".into() }.summary(), "RETURN");
        assert_eq!(MacroStep::Sleep { ms: 1200 }.summary(), "SLEEP ms=1200");
        assert_eq!(
            MacroStep::Wait { pattern: "done".into(), timeout_ms: 30_000 }.summary(),
            "WAIT \"done\""
        );
    }

    #[test]
    fn dto_roundtrip_for_every_kind() {
        let cases = vec![
            MacroStep::Text { text: "a:b".into(), key_delay_ms: 15 },
            MacroStep::Key { key: "F12".into() },
            MacroStep::Sleep { ms: 1200 },
            MacroStep::Wait { pattern: "ok*".into(), timeout_ms: 500 },
        ];
        for step in cases {
            assert_eq!(MacroStep::from_dto(&step.to_dto()), step);
        }
    }

    #[test]
    fn unknown_dto_kind_becomes_noop_sleep() {
        let dto = MacroStepDto { kind: "bogus".into(), ..Default::default() };
        assert_eq!(MacroStep::from_dto(&dto), MacroStep::Sleep { ms: 0 });
        let wait = MacroStepDto { kind: "wait".into(), pattern: Some("p".into()), timeout_ms: 0, ..Default::default() };
        assert_eq!(MacroStep::from_dto(&wait), MacroStep::Wait { pattern: "p".into(), timeout_ms: 30_000 });
    }

    #[test]
    fn keys_table_matches_csharp() {
        assert_eq!(MacroKeys::ALL.len(), 26);
        assert_eq!(MacroKeys::sequence("return"), Some("\r"));
        assert_eq!(MacroKeys::sequence("Backspace"), Some("\x7f"));
        assert_eq!(MacroKeys::sequence("F1"), Some("\x1bOP"));
        assert_eq!(MacroKeys::sequence("F12"), Some("\x1b[24~"));
        assert_eq!(MacroKeys::sequence("PAGEUP"), Some("\x1b[5~"));
        assert_eq!(MacroKeys::vk_code("RETURN"), Some(13));
        assert_eq!(MacroKeys::vk_code("F5"), Some(116));
        assert_eq!(MacroKeys::sequence("NOPE"), None);
    }

    #[test]
    fn macro_config_conversion_preserves_id_name_hotkey() {
        let cfg = MacroConfig {
            id: "id1".into(),
            name: "name".into(),
            steps: vec![MacroStep::Text { text: "x".into(), key_delay_ms: 0 }.to_dto()],
            hotkey: Some("F5".into()),
            ..Default::default()
        };
        let m = Macro::from_config(&cfg);
        assert_eq!((m.id.as_str(), m.name.as_str(), m.hotkey.as_deref()), ("id1", "name", Some("F5")));
        let back = m.to_config();
        assert_eq!(back.id, "id1");
        assert_eq!(back.steps.len(), 1);
    }
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-core macros::tests -v`
Expected: FAIL。

- [x] **Step 3: 实现**

- `MacroStep::summary` 照 C#：Text 含 `\n` 取首行加 `…`；Key 原文；Sleep `SLEEP ms=N`；Wait `WAIT "pattern"`。
- `to_dto` 与 `from_dto` 按 C# 映射；`wait` 的 `timeout_ms == 0` → 30000；text/bool 字段默认。
- `MacroKeys` 的 26 个键与 VK/序列照抄 C# `Map`；`ALL` 顺序照 C#。
- `Macro::from_config` 用 `steps.iter().map(MacroStep::from_dto)`；`to_config` 反向，保留 `text`、`append_enter`、`extra`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-core macros::tests -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core/src/macros.rs
git commit -m "feat(rust): 宏四类步骤与按键表（M4-WP4）"
```

---

### Task 3: `.mxtmacros` 导入导出

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/macros.rs`
- Test: `comtool-rs/crates/comtool-core/tests/macro_file.rs`

**Interfaces:**
- Produces:
  - `pub const DEFAULT_MACRO_FILE_NAME: &str = "MobaXterm Macros.mxtmacros";`
  - `pub struct MacroFileResult { pub macros: Vec<Macro>, pub warnings: Vec<String> }`
  - `pub fn export_macros(macros: &[Macro]) -> String`
  - `pub fn parse_macros(content: &str) -> MacroFileResult`
  - 常量 `TYPE_SLEEP=0`、`TYPE_TEXT=12`、`TYPE_KEY=258`、`TYPE_WAIT=4`

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-core/tests/macro_file.rs`：

```rust
use comtool_core::macros::{
    DEFAULT_MACRO_FILE_NAME, Macro, MacroStep, export_macros, parse_macros,
};

fn sample() -> Vec<Macro> {
    vec![Macro {
        id: "a".into(),
        name: "deploy".into(),
        steps: vec![
            MacroStep::Text { text: "make: all".into(), key_delay_ms: 12 },
            MacroStep::Key { key: "RETURN".into() },
            MacroStep::Sleep { ms: 1200 },
            MacroStep::Wait { pattern: "done*".into(), timeout_ms: 5000 },
        ],
        hotkey: Some("F5".into()),
        ..Default::default()
    }]
}

#[test]
fn roundtrip_uses_csharp_encoding() {
    let text = export_macros(&sample());
    assert!(text.contains("[Macros]"));
    assert!(text.contains("deploy=12:12:0:make: all|258:13:0:RETURN|0:0:0:SLEEPEQUAL1200|4:0:5000:WAIT:done*|"));
    assert!(text.contains("[MacrosHotkeys]"));
    assert!(text.contains("deploy=0"));
    assert_eq!(DEFAULT_MACRO_FILE_NAME, "MobaXterm Macros.mxtmacros");

    let parsed = parse_macros(&text);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.macros.len(), 1);
    assert_eq!(parsed.macros[0].steps, sample()[0].steps);
    assert_eq!(parsed.macros[0].hotkey, None, "热键编码未公开，导入丢弃");
}

#[test]
fn unknown_steps_are_skipped_with_warning() {
    let text = "[Macros]\nbad=999:0:0:X|12:0:0:ok|\n";
    let parsed = parse_macros(text);
    assert_eq!(parsed.macros.len(), 1);
    assert_eq!(parsed.macros[0].steps.len(), 1);
    assert!(parsed.warnings[0].contains("unknown step type 999"));
}

#[test]
fn malformed_and_empty_macros_are_skipped() {
    let text = "[Macros]\nempty=|\nbroken=12\nfine=12:0:0:x|\n";
    let parsed = parse_macros(text);
    assert_eq!(parsed.macros.len(), 1);
    assert_eq!(parsed.macros[0].name, "fine");
    assert!(parsed.warnings.iter().any(|w| w.contains("no recognizable steps")));
    assert!(parsed.warnings.iter().any(|w| w.contains("malformed step")));
}

#[test]
fn duplicate_names_keep_first_and_warn() {
    let text = "[Macros]\ndup=12:0:0:a|\ndup=12:0:0:b|\n";
    let parsed = parse_macros(text);
    assert_eq!(parsed.macros.len(), 1);
    assert_eq!(parsed.macros[0].steps, vec![MacroStep::Text { text: "a".into(), key_delay_ms: 0 }]);
    assert!(parsed.warnings.iter().any(|w| w.contains("Duplicate macro")));
}

#[test]
fn sleep_accepts_plain_and_equal_forms() {
    for payload in ["SLEEPEQUAL900", "SLEEP900"] {
        let parsed = parse_macros(&format!("[Macros]\nm=0:0:0:{payload}|\n"));
        assert_eq!(parsed.macros[0].steps, vec![MacroStep::Sleep { ms: 900 }]);
    }
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-core --test macro_file -v`
Expected: FAIL。

- [x] **Step 3: 实现**

- `export_macros` 逐行 `名称=步骤|...`；名称把 `\n`/`\r` 换成空格；空行后 `[MacrosHotkeys]` 每行 `名称=0`；行尾 `\n`。
- `parse_macros`：
  - `content.replace("\r\n","\n").replace('\r','\n')` 后按行切；trim；识别 `[Macros]`、`[MacrosHotkeys]`，未知 `[` 段忽略。
  - `=` 位置 `<=0` 跳过；key trim；重复宏保留第一个并警告 `Duplicate macro "X" in file; keeping the first one.`。
  - 步骤按 `|` 切，去空；用前三个 `:` 切四段；类型解析失败/未知 → 警告 `Macro "X": skipping unknown step type N ("...").` 并跳过。
  - sleep 支持 `SLEEPEQUAL`/`SLEEP` 前缀；文本 `f1` 解析延迟并 `max(0)`；wait 的 `f2` 为 timeout（>0 才用）。
  - 无步骤 → `Macro "X": no recognizable steps, skipped.`。
  - 热键段：值非 0 → 警告 `Macro "X": unknown hotkey code N, ignored.`，宏仍导入、`hotkey=None`。
- 警告字符串照 C# 英文原文。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-core --test macro_file -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core/src/macros.rs comtool-rs/crates/comtool-core/tests/macro_file.rs
git commit -m "feat(rust): .mxtmacros 导入导出（M4-WP4）"
```

---

### Task 4: 录制合成

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/macros.rs`
- Test: `comtool-rs/crates/comtool-core/src/macros.rs`（模块内测试）

**Interfaces:**
- Produces:
  - `pub struct MacroRecorder { gap_threshold_ms: u32, max_sleep_ms: u32, events: Vec<RecordedEvent> }`
  - `MacroRecorder::new(gap_threshold_ms, max_sleep_ms)`、`Default` = `(1000, 1200)`
  - `feed_text(&mut self, text: &str, now_ms: i64)`、`feed_key(&mut self, key: &str, now_ms: i64)`
  - `finish(&mut self, stop_ms: i64) -> Vec<MacroStep>`
  - `has_input(&self) -> bool`

- [x] **Step 1: 写失败测试**

追加：

```rust
#[test]
fn recording_merges_text_and_splits_on_keys() {
    let mut r = MacroRecorder::default();
    r.feed_text("ls", 0);
    r.feed_text(" -l", 10);
    r.feed_key("RETURN", 20);
    r.feed_text("pwd", 30);
    let steps = r.finish(40);
    assert_eq!(
        steps,
        vec![
            MacroStep::Text { text: "ls -l".into(), key_delay_ms: 0 },
            MacroStep::Key { key: "RETURN".into() },
            MacroStep::Text { text: "pwd".into(), key_delay_ms: 0 },
        ]
    );
}

#[test]
fn gaps_insert_clamped_sleeps() {
    let mut r = MacroRecorder::default();
    r.feed_text("a", 0);
    r.feed_text("b", 1_004);
    let steps = r.finish(1_005);
    assert_eq!(
        steps,
        vec![
            MacroStep::Text { text: "a".into(), key_delay_ms: 0 },
            MacroStep::Sleep { ms: 1_000 },
            MacroStep::Text { text: "b".into(), key_delay_ms: 0 },
        ]
    );
}

#[test]
fn gap_rounding_and_cap() {
    let mut r = MacroRecorder::default();
    r.feed_key("RETURN", 0);
    r.feed_key("TAB", 1_005);
    r.feed_key("ESC", 6_000);
    r.feed_key("ESC", 12_000);
    let steps = r.finish(12_000);
    assert!(steps.contains(&MacroStep::Sleep { ms: 1_010 }));
    assert!(steps.contains(&MacroStep::Sleep { ms: 1_200 }));
}

#[test]
fn trailing_gap_is_recorded_and_empty_recording_is_empty() {
    let mut r = MacroRecorder::default();
    assert!(r.finish(10_000).is_empty());

    r.feed_text("x", 0);
    let steps = r.finish(2_000);
    assert_eq!(steps[1], MacroStep::Sleep { ms: 1_200 });
}

#[test]
fn control_chars_are_dropped_except_tab_and_cr() {
    let mut r = MacroRecorder::default();
    r.feed_text("a\u{0001}b\tc\rd", 0);
    let steps = r.finish(0);
    assert_eq!(steps, vec![MacroStep::Text { text: "ab\tc\rd".into(), key_delay_ms: 0 }]);
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-core macros::tests::recording -v`
Expected: FAIL。

- [x] **Step 3: 实现**

- `RecordedEvent { time_ms: i64, is_key: bool, value: String }`。
- `feed_text`：按字符遍历；`ch.is_control() && ch != '\t' && ch != '\r'` 跳过；每个字符一条事件（同 C#）。
- `feed_key`：`MacroKeys::ALL` 大小写不敏感匹配；不匹配忽略。
- `finish`：若空返回空；遍历事件，若与前一条间隔 `> threshold`：先 flush 文本，再 `Sleep(clamp(gap))`；Key 前 flush 文本；最后 flush；停止前尾随间隔 `> threshold` 同样 `Sleep`。
- `clamp(ms) = min(max_sleep, max(0, round_away_from_zero(ms / 10) * 10))`；Rust 用 `(ms as f64 / 10.0).round()`（Rust `round` 远离零）。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-core macros::tests -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core/src/macros.rs
git commit -m "feat(rust): 宏录制合成（M4-WP4）"
```

---

### Task 5: 逐帧回放状态机与通配符

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/macros.rs`
- Test: `comtool-rs/crates/comtool-core/tests/macro_run.rs`

**Interfaces:**
- Produces:
  - `pub trait MacroSink { fn send_text(&mut self, text: &str); fn capture_output(&self) -> String; }`
  - `pub enum MacroRunState { Running, Completed, Cancelled }`
  - `pub struct MacroRun { pub name: String, steps: Vec<MacroStep>, index: usize, char_index: usize, next_at_ms: i64, wait_started_ms: Option<i64>, last_poll_ms: i64, cancelled: bool }`
  - `MacroRun::new(macro: &Macro, now_ms: i64)`、`tick(&mut self, now_ms: i64, sink: &mut dyn MacroSink) -> MacroRunState`、`cancel(&mut self)`
  - `pub fn output_matches(output: &str, pattern: &str) -> bool`
  - 常量 `WAIT_POLL_MS = 50`

- [x] **Step 1: 写失败测试**

新建 `crates/comtool-core/tests/macro_run.rs`：

```rust
use comtool_core::macros::{Macro, MacroRun, MacroRunState, MacroSink, MacroStep, output_matches};

struct FakeSink {
    sent: String,
    output: String,
}

impl MacroSink for FakeSink {
    fn send_text(&mut self, text: &str) {
        self.sent.push_str(text);
    }
    fn capture_output(&self) -> String {
        self.output.clone()
    }
}

fn mac(steps: Vec<MacroStep>) -> Macro {
    Macro { id: "i".into(), name: "m".into(), steps, hotkey: None, ..Default::default() }
}

#[test]
fn zero_delay_text_and_keys_send_in_one_tick() {
    let mut sink = FakeSink { sent: String::new(), output: String::new() };
    let mut run = MacroRun::new(
        &mac(vec![
            MacroStep::Text { text: "ls -l".into(), key_delay_ms: 0 },
            MacroStep::Key { key: "RETURN".into() },
        ]),
        0,
    );
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Completed);
    assert_eq!(sink.sent, "ls -l\r");
}

#[test]
fn delayed_text_sends_one_char_per_interval() {
    let mut sink = FakeSink { sent: String::new(), output: String::new() };
    let mut run = MacroRun::new(&mac(vec![MacroStep::Text { text: "ab".into(), key_delay_ms: 100 }]), 0);
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Running);
    assert_eq!(sink.sent, "a");
    assert_eq!(run.tick(50, &mut sink), MacroRunState::Running);
    assert_eq!(sink.sent, "a");
    assert_eq!(run.tick(100, &mut sink), MacroRunState::Running);
    assert_eq!(sink.sent, "ab");
    assert_eq!(run.tick(200, &mut sink), MacroRunState::Completed);
}

#[test]
fn sleep_waits_until_deadline() {
    let mut sink = FakeSink { sent: String::new(), output: String::new() };
    let mut run = MacroRun::new(&mac(vec![MacroStep::Sleep { ms: 500 }]), 0);
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Running);
    assert_eq!(run.tick(499, &mut sink), MacroRunState::Running);
    assert_eq!(run.tick(500, &mut sink), MacroRunState::Completed);
}

#[test]
fn wait_matches_or_times_out_and_continues() {
    let mut sink = FakeSink { sent: String::new(), output: "READY".into() };
    let mut run = MacroRun::new(
        &mac(vec![
            MacroStep::Wait { pattern: "ready".into(), timeout_ms: 1000 },
            MacroStep::Text { text: "next".into(), key_delay_ms: 0 },
        ]),
        0,
    );
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Completed);
    assert_eq!(sink.sent, "next", "命中后继续发送后续步骤");

    let mut sink = FakeSink { sent: String::new(), output: "nope".into() };
    let mut run = MacroRun::new(&mac(vec![MacroStep::Wait { pattern: "ready".into(), timeout_ms: 100 }]), 0);
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Running);
    assert_eq!(run.tick(100, &mut sink), MacroRunState::Completed, "超时跳过");
}

#[test]
fn cancel_stops_before_next_step() {
    let mut sink = FakeSink { sent: String::new(), output: String::new() };
    let mut run = MacroRun::new(&mac(vec![MacroStep::Sleep { ms: 1000 }]), 0);
    run.cancel();
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Cancelled);
}

#[test]
fn wildcard_matching_matches_csharp_semantics() {
    assert!(output_matches("build DONE.", "done"));
    assert!(output_matches("abc123xyz", "abc*xyz"));
    assert!(output_matches("aXb", "a?b"));
    assert!(output_matches("header\nabc123xyz", "abc*xyz"), "同一行内命中");
    assert!(!output_matches("abc\nxyz", "abc*xyz"), "通配符不跨行（C# 正则默认不跨行）");
    assert!(output_matches("abc\nxyz", "abc"), "无通配符仍按整段子串包含");
    assert!(!output_matches("abc", "def"));
    assert!(!output_matches("", "x"));
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-core --test macro_run -v`
Expected: FAIL。

- [x] **Step 3: 实现**

- `tick` 循环直到有等待动作或结束：
  - `cancelled` → `Cancelled`。
  - 越界 → `Completed`。
  - Text：delay 0 整段发送并 index+1；delay >0 时若 `now >= next_at` 发送第 `char_index` 个字符（按 `chars()`），`char_index+1`，并设 `next_at = now + delay`；发完最后一个字符后仍要等完这一拍，下一次 `now >= next_at` 才 index+1。第一次 tick 立即发首字符（`next_at` 初始为 `now_ms`）。
  - Key：`MacroKeys::sequence` 有值则发，index+1；无值也 index+1。
  - Sleep：首次进入设 `next_at = now + ms`（ms=0 直接跳过）；`now < next_at` 返回 Running；否则 index+1。
  - Wait：首次进入记 `wait_started = now`、`last_poll = now - 50`；每 tick 若 `now - last_poll >= 50` 检查 `output_matches`；命中或 `now - started >= timeout` → index+1；否则返回 Running。
- `output_matches`：空任一 → false；无 `*`/`?` → `to_lowercase().contains`（可跨行）；否则把输出按 `\n` 切行，任一行按 `['*','?']` 切分非空段、转小写后顺序查找，全部找到即 true（等价把 C# `^.*(seg1.*seg2).*$` 的 `^`/`$` 应用到每一行；C# 未开多行时只命中首行，见 spec 偏离 11）。
- 测试中的 500 ms/100 ms 都是 `now_ms` 逻辑时间，不真实 sleep。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-core --test macro_run -v`
Expected: PASS。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-core/src/macros.rs comtool-rs/crates/comtool-core/tests/macro_run.rs
git commit -m "feat(rust): 宏回放状态机与通配符（M4-WP4）"
```

---

### Task 6: 全量测试、clippy 与配置互通回填

**Files:**
- Create: `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp4-report.md`

- [x] **Step 1: 本机全量测试与 clippy**

Run: `cargo test --workspace`
Expected: 0 failed。
Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 无告警。

- [x] **Step 2: 配置互通核对**

用 C# 版生成或手工构造的 `config.json`（含旧 `text` 宏、`steps` 宏、未知键）：
1. Rust 加载 → `Macro::from_config` 迁移旧宏 → 保存。
2. 检查保存后的 JSON 同时有 `steps` 与旧的 `text`/`appendEnter`，未知键仍在。
3. 用 C# 版读取该文件，确认宏列表、名称、热键可读（不启动/终止 10.0.9.2 上的进程；在 VM 会话 1 之外用独立临时配置目录验证）。

- [x] **Step 3: `.mxtmacros` 对照**

用 C# 导出的 `.mxtmacros` 样例（或按 C# `MacroFile` 手写的样例）导入 Rust，再导出并用文本比较：名称、步骤顺序、文本内 `:`/换行保持一致；热键按已知限制丢弃。

- [x] **Step 4: 回填报告**

在 `2026-12-02-comtool-rust-m4-wp4-report.md` 记录命令、结果、配置与文件对照结论、与 C# 的两处有意偏离（逐行通配符、编辑/迁移边界）。

- [x] **Step 5: 提交**

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp4-report.md
git commit -m "docs(rust): M4-WP4 宏核心验收回填"
```
