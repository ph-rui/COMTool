# M4-WP5 宏界面实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把 WP4 的宏逻辑接到界面：侧栏宏页、录制横幅、宏编辑器与步骤编辑、命名/删除/提示对话框、窗口级热键、`Ctrl+Space` 弹层、导入导出以及应用菜单入口。

**Architecture:** 新增 `comtool-app/src/macro_hotkey.rs`（热键解析与匹配，纯逻辑）与 `macro_ui.rs`（界面状态、editor 工作副本、录制/回放包装、对话框与绘制）。`ComtoolApp` 持有 `Vec<Macro>` 与各对话框状态；录制在 `term_view` 的输入事件路径上旁路采集，不改终端收发；回放由每帧 `tick_macro_at` 推进，目标 tab 在开始时固定。

**Tech Stack:** Rust 2024 / egui 0.37 / `comtool-core::macros`（WP4）/ `rfd`（工作区已有）。本 WP 不新增第三方 crate。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.5、§4、§5、§7、§8）。C# 行为源：`avalonia/src/COMTool.App/Views/SessionSidebar.axaml`、`MainWindow.axaml`（宏横幅、Ctrl+Space 弹层）、`MainWindow.axaml.cs`（录制/热键/导入导出/对话框）、`MacroEditorWindow.*`、`MacroStepEditorDialog.*`、`ViewModels/MainViewModel.Macros.cs`、`Services/MacroHotkey.cs`、`Services/MacroRecordingSession.cs`。

## Global Constraints

- 依赖仅限 MIT/Apache-2.0/BSD；不新增 crate。
- 用户可见文案照 C# 原文：`录制新宏`、`停止录制宏`、`已保存的宏`、`宏编辑`、`编辑选定的行`、`在上方插入新行`、`在下方插入新行`、`删除行`、`快捷键:`、`或使用 Ctrl+SPACE 显示宏弹出菜单`、`文本`、`按键`、`睡眠`、`等待字符串`、`要发送的文本`、`按键之间的延迟:`、`模式（可用 * / ? 通配符）`、`确定`、`取消`、`是(Y)`、`否(N)`、`请为此宏输入一个名称`、`确定删除宏 "X" 吗？`、`导入宏`、`导出宏`、`导入 {n} 个宏`、`宏已导出到 "{path}"`。
- 录制横幅固定为 `● 正在录制新宏: 您在当前终端中键入的所有内容都将被保存。`，右侧按钮 `停止`。
- 热键为应用窗口级；可用范围照 C# 下拉：`F5`–`F12`、`Ctrl+Shift+A`–`Z`、`Ctrl+Alt+A`–`Z`，另含 `<none>`。保留组合：`Ctrl+Space`、`F11`、`Ctrl+W`、`Ctrl+T`、`Ctrl+N`、`Ctrl+S`。
- 宏持久化由 `AppConfig.macros` 承担；每次增删改、改热键、导入后立即写盘，未知键经 `Macro.extra` 保留。
- 宏名去空格后不得为空；复制后缀 ` (copy)`，导入冲突循环追加 ` (imported)`。
- 新增代码 `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- 中文注释；提交信息用 `feat(rust):` / `test(rust):` / `fix(rust):` / `docs(rust):`。

## Review Focus

1. **录制目标固定**：开始录制时记下活动 tab id；中途切 tab 不改变目标，停止时仍按该 tab 的输入合成。
2. **录制去重**：特殊键走 Key 步骤，可打印字符走 Text 步骤；同一帧内 Enter/Tab 的文本事件不得重复生成步骤。
3. **热键判定**：大小写不敏感、归一化后再比较；保留组合与已被其他宏占用都必须拒绝，清空用 `<none>`。
4. **编辑器取消**：编辑窗口在副本上操作，取消不改原宏；确定时先校验热键，冲突则保留窗口并提示。
5. **弹层门控**：`Ctrl+Space` 仅在无模态、无查找条、无编辑器、终端无文本焦点时切换；弹层打开时上下/回车/Esc 只作用于弹层。
6. **回放不重入**：录制中或回放中不启动新回放；目标 tab 关闭即取消，不串到新活动 tab。
7. **导入导出**：文本含 `:`、换行、Unicode 时 roundtrip 一致；同名导入循环加后缀；解析告警取前 3 条。
8. **持久化**：新增宏写回 `steps`，旧字段 `text`/`appendEnter` 与宏内未知键继续保留。

---

### Task 1: 应用宏状态、热键规则与持久化

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/macro_hotkey.rs`
- Create: `comtool-rs/crates/comtool-app/src/macro_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Test: `comtool-rs/crates/comtool-app/tests/macros_ui.rs`

**Interfaces:**
- Consumes: `comtool_core::macros::{Macro, MacroStep, MacroConfig}`（WP4）。
- Produces:
  - `macro_hotkey::{Hotkey, HotkeyKey}`；`Hotkey::parse(&str) -> Option<Hotkey>`、`Hotkey::to_string()`、`Hotkey::options() -> Vec<String>`、`Hotkey::is_reserved(&self) -> bool`、`Hotkey::matches_egui(&self, egui::Key, &egui::Modifiers) -> bool`、`is_taken(macros: &[Macro], candidate: &str, except: Option<usize>) -> bool`。
  - `macro_ui` 类型与常量：
    - `MacroRecording { pub target_tab_id: u64, pub recorder: comtool_core::macros::MacroRecorder }`
    - `MacroExecution { pub target_tab_id: u64, pub run: comtool_core::macros::MacroRun }`
    - `MacroPopup { pub selected: usize }`（`Default` = 0）
    - `StepKind { Text, Key, Sleep, Wait }`、`StepEditor { kind, text, key_delay_ms, key, sleep_ms, pattern, editing: Option<usize>, insert_at: usize }`
    - `MacroEditor { index, name, steps, hotkey, selected: Option<usize>, step_editor: Option<StepEditor> }`
    - `MacroNameDialog { pub value: String, pub purpose: NamePurpose }`、`NamePurpose { Rename(usize), SaveRecording(Vec<MacroStep>) }`
    - `MacroConfirm { pub kind: MacroConfirmKind }`、`MacroConfirmKind { Delete(usize), Export }`
    - `MacroInfoDialog { pub title: String, pub message: String, pub kind: InfoKind }`、`InfoKind { Info, ExportWarning }`
    - `MacroPathDialog { pub purpose: PathPurpose, pub value: String }`、`PathPurpose { Import, Export }`（非 Windows 文件选择用）
    - `default_recorded_name(steps: &[MacroStep]) -> String`、`now_ms() -> i64`
    - `RECORDING_BANNER_TEXT`、`RECORDING_STOP_LABEL`
  - `ComtoolApp` 字段：`macros: Vec<Macro>`、`macro_selected: Option<usize>`、`macro_recording: Option<MacroRecording>`、`macro_execution: Option<MacroExecution>`、`macro_popup: Option<MacroPopup>`、`macro_editor: Option<MacroEditor>`、`macro_name_dialog: Option<MacroNameDialog>`、`macro_confirm: Option<MacroConfirm>`、`macro_info: Option<MacroInfoDialog>`、`macro_path_dialog: Option<MacroPathDialog>`。
  - `ComtoolApp::{add_macro(name: &str, steps: Vec<MacroStep>, hotkey: Option<&str>) -> Option<usize>, duplicate_macro(index: usize) -> Option<usize>, rename_macro(index: usize, name: &str) -> bool, delete_macro(index: usize), assign_hotkey(index: usize, hotkey: Option<&str>) -> bool, save_macros()}`。

- [ ] **Step 1: 写失败测试**

新建 `crates/comtool-app/tests/macros_ui.rs`：

```rust
use comtool_app::macro_hotkey::{Hotkey, is_taken};
use comtool_app::macro_ui::default_recorded_name;
use comtool_core::AppConfig;
use comtool_core::macros::{Macro, MacroStep};

fn app(tag: &str, body: &str) -> (comtool_app::app::ComtoolApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-macro-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, body).unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().unwrap();
    (comtool_app::app::ComtoolApp::new(cfg, fonts, path.clone()), path)
}

#[test]
fn crud_persists_and_preserves_unknown_fields() {
    let (mut app, path) = app(
        "crud",
        r#"{"macros":[{"id":"a","name":"old","steps":[{"kind":"text","text":"ls","future":1}],
            "text":"ls","appendEnter":true,"future":2}]}"#,
    );
    assert_eq!(app.macros.len(), 1);
    assert_eq!(app.macros[0].extra["future"], 2);

    let idx = app
        .add_macro("new", vec![MacroStep::Sleep { ms: 10 }], None)
        .unwrap();
    assert_eq!(app.macros[idx].name, "new");
    assert_eq!(app.macros[idx].hotkey, None);

    let dup = app.duplicate_macro(idx).unwrap();
    assert_eq!(app.macros[dup].name, "new (copy)");
    assert_ne!(app.macros[dup].id, app.macros[idx].id);
    assert_eq!(app.macros[dup].hotkey, None);

    assert!(app.rename_macro(dup, "  three  "));
    assert_eq!(app.macros[dup].name, "three");
    assert!(!app.rename_macro(dup, "   "));

    app.delete_macro(dup);
    assert_eq!(app.macros.len(), 2);

    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["macros"].as_array().unwrap().len(), 2);
    assert_eq!(raw["macros"][0]["future"], 2);
    assert_eq!(raw["macros"][1]["steps"][0]["kind"], "sleep");
    assert_eq!(raw["macros"][1]["steps"][0]["ms"], 10);
}

#[test]
fn hotkey_parse_format_and_reserved() {
    let parsed = Hotkey::parse("ctrl+shift+a").unwrap();
    assert_eq!(parsed.to_string(), "Ctrl+Shift+A");
    assert_eq!(Hotkey::parse("F5").unwrap().to_string(), "F5");
    assert_eq!(Hotkey::parse("<none>"), None);
    assert_eq!(Hotkey::parse("Ctrl+Shift"), None);

    let options = Hotkey::options();
    assert_eq!(options.len(), 61, "<none> + F5..F12 + 2×26");
    assert_eq!(options[0], "<none>");
    assert_eq!(options[1], "F5");
    assert!(options.contains(&"Ctrl+Alt+Z".to_string()));

    for reserved in ["Ctrl+Space", "F11", "Ctrl+W", "Ctrl+T", "Ctrl+N", "Ctrl+S"] {
        assert!(Hotkey::parse(reserved).unwrap().is_reserved(), "{reserved}");
    }
    for usable in ["F5", "F12", "Ctrl+Shift+A", "Ctrl+Alt+Z"] {
        assert!(!Hotkey::parse(usable).unwrap().is_reserved(), "{usable}");
    }
}

#[test]
fn hotkey_matches_egui_and_rejects_conflicts() {
    let h = Hotkey::parse("Ctrl+Shift+A").unwrap();
    let mods = egui::Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    assert!(h.matches_egui(egui::Key::A, &mods));
    assert!(!h.matches_egui(egui::Key::A, &egui::Modifiers::NONE));

    let a = Macro {
        id: "a".into(),
        name: "a".into(),
        hotkey: Some("F5".into()),
        ..Default::default()
    };
    let b = Macro {
        id: "b".into(),
        name: "b".into(),
        ..Default::default()
    };
    assert!(is_taken(&[a.clone(), b.clone()], "f5", None));
    assert!(!is_taken(&[a.clone(), b.clone()], "ctrl+shift+a", None));
    assert!(!is_taken(&[a.clone(), b], "F5", Some(0)));
}

#[test]
fn assign_hotkey_rejects_reserved_and_taken() {
    let (mut app, path) = app("hotkey", "{}");
    let a = app
        .add_macro("a", vec![MacroStep::Sleep { ms: 1 }], None)
        .unwrap();
    let b = app
        .add_macro("b", vec![MacroStep::Sleep { ms: 1 }], None)
        .unwrap();

    assert!(!app.assign_hotkey(a, Some("Ctrl+Space")));
    assert!(!app.assign_hotkey(a, Some("F11")));
    assert!(app.assign_hotkey(a, Some("f5")), "小写应归一化后接受");
    assert_eq!(app.macros[a].hotkey.as_deref(), Some("F5"));
    assert!(!app.assign_hotkey(b, Some("F5")), "同键冲突");
    assert!(app.assign_hotkey(b, Some("Ctrl+Shift+Z")));
    assert!(app.assign_hotkey(a, Some("<none>")));
    assert_eq!(app.macros[a].hotkey, None);

    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["macros"][0]["hotkey"], serde_json::Value::Null);
    assert_eq!(raw["macros"][1]["hotkey"], "Ctrl+Shift+Z");
}

#[test]
fn default_recorded_name_uses_first_text_line() {
    assert_eq!(
        default_recorded_name(&[MacroStep::Text {
            text: "  ls -l \npwd".into(),
            key_delay_ms: 0
        }]),
        "ls -l"
    );
    assert_eq!(
        default_recorded_name(&[MacroStep::Key {
            key: "RETURN".into()
        }]),
        "RETURN"
    );
    assert_eq!(default_recorded_name(&[]), "Macro");
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test macros_ui -v`
Expected: FAIL，`macro_hotkey` / `macro_ui` 不存在。

- [ ] **Step 3: 实现**

- `macro_hotkey.rs`：
  - `HotkeyKey` 用 `Key(String)` 存归一化键名（`A`–`Z`、`0`–`9`、`F1`–`F12`、`SPACE`、`ENTER` 等）；`Hotkey` 持 `key/ctrl/shift/alt`。
  - `parse`：按 `+` 切分，修饰键大小写不敏感；键名单字符字母/数字转大写，`F` 数字校验 1..12，其余转大写并接受 `SPACE`、`ENTER`、`ESC`、方向键、`HOME`、`END`、`PAGEUP`、`PAGEDOWN`、`INSERT`、`DELETE`；`<none>` 返回 `None`。
  - `options` 顺序与 C# 一致：`<none>`、`F5`..`F12`、再按字母 `Ctrl+Shift+A`..`Ctrl+Alt+A`..（C# 循环是先 `Ctrl+Shift+X` 后 `Ctrl+Alt+X`）。
  - `is_reserved` 照 C#；`matches_egui` 把 `egui::Key` 映射为同名字符串再比较，字母与 F 键直接覆盖，其余键用 Debug 名大写（`Space`→`SPACE`）。
  - `is_taken` 解析候选后逐宏比较归一化后的键与修饰键，跳过 `except` 与空热键。
- `macro_ui.rs`：
  - 结构与默认值见上；`StepEditor::new(existing, insert_at)` 在 Task 4 补全，先建立类型与 `StepKind`。
  - `default_recorded_name`：取首个非空 Text 步骤的首行并 trim；否则取首步 `summary()`；空列表返回 `"Macro"`。
  - `now_ms()` 用 `SystemTime::UNIX_EPOCH` 毫秒。
- `app.rs`：
  - `ComtoolApp::new`：`macros: cfg.macros.iter().map(Macro::from_config).collect()`，`macro_selected: None`，其余状态字段置 `None`。
  - `new_macro_id()`：`AtomicU64` 计数 + 毫秒时间戳，格式成 32 位十六进制（C# GUID 长度）。
  - `add_macro`：名称 trim 后为空或步骤为空 → 返回 `None`；`hotkey` 若给出且通过 `Hotkey::parse`、非保留、未被占用，则写归一化值，否则写 `None`（不拒绝导入/录制）；id 用 `new_macro_id`；`append_enter` 用 `Macro::default()` 的 `true`；push 后 `save_macros` 并返回索引。
  - `duplicate_macro`：`index` 越界返回 `None`；复制步骤、`name + " (copy)"`、`hotkey = None`、新 id；保存后返回新索引。
  - `rename_macro`：trim 后非空才写入并保存。
  - `delete_macro`：`remove` 后保存。
  - `assign_hotkey`：`None` / `<none>` 清空；否则 `Hotkey::parse`、`is_reserved`、`is_taken` 全部通过后写归一化字符串并保存。
  - `save_macros`：`self.cfg.macros = self.macros.iter().map(Macro::to_config).collect(); self.save_config();`
- `lib.rs` 增加 `pub mod macro_hotkey; pub mod macro_ui;`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test macros_ui -v`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/macro_hotkey.rs comtool-rs/crates/comtool-app/src/macro_ui.rs comtool-rs/crates/comtool-app/src/lib.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/tests/macros_ui.rs
git commit -m "feat(rust): 宏状态、热键规则与持久化（M4-WP5）"
```

---

### Task 2: 录制接入终端输入与红色横幅

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/macro_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs`
- Test: `comtool-rs/crates/comtool-app/tests/macros_ui.rs`

**Interfaces:**
- Consumes: `comtool_core::macros::MacroRecorder`。
- Produces:
  - `MacroRecording { pub target_tab_id: u64, pub recorder: MacroRecorder }`
  - `ComtoolApp::{start_recording, stop_recording, stop_recording_at, is_recording, recording_target}`。
  - `record_key_name(egui::Key) -> Option<&'static str>`
  - `text_is_recordable(s: &str) -> bool`：至少含一个非 `\r` 非 `\t` 字符（纯控制文本由 Key 路径记录）。
  - `RECORDING_BANNER_TEXT`、`RECORDING_STOP_LABEL`。
  - `term_view::draw_term(..., record: Option<&mut MacroRecorder>)`。

- [ ] **Step 1: 写失败测试**

在 `tests/macros_ui.rs` 追加：

```rust
use comtool_app::macro_ui::{RECORDING_BANNER_TEXT, record_key_name, text_is_recordable};

#[test]
fn only_printable_text_is_recorded() {
    assert!(text_is_recordable("ls"));
    assert!(text_is_recordable("a\tb"), "含可打印字符即记录");
    assert!(!text_is_recordable("\r"));
    assert!(!text_is_recordable("\t"));
    assert!(!text_is_recordable("\r\n"));
}

#[test]
fn record_key_name_maps_special_keys() {
    assert_eq!(record_key_name(egui::Key::Enter), Some("RETURN"));
    assert_eq!(record_key_name(egui::Key::Backspace), Some("BACKSPACE"));
    assert_eq!(record_key_name(egui::Key::ArrowUp), Some("UP"));
    assert_eq!(record_key_name(egui::Key::PageDown), Some("PAGEDOWN"));
    assert_eq!(record_key_name(egui::Key::F12), Some("F12"));
    assert_eq!(record_key_name(egui::Key::A), None);
    assert!(RECORDING_BANNER_TEXT.starts_with("● 正在录制新宏"));
}

#[test]
fn start_stop_recording_returns_steps_and_clears() {
    let (mut app, _) = app("rec", "{}");
    assert!(!app.start_recording(), "无 tab 不可录制");
    app.new_tab_plain("t");
    assert!(app.start_recording());
    assert!(app.is_recording());
    assert_eq!(app.recording_target(), Some(app.tabs[app.active].id));
    assert!(!app.start_recording(), "录制中不可重入");

    {
        let r = &mut app.macro_recording.as_mut().unwrap().recorder;
        r.feed_text("ls", 0);
        r.feed_key("RETURN", 10);
    }
    let steps = app.stop_recording_at(10).unwrap();
    assert_eq!(
        steps,
        vec![
            MacroStep::Text { text: "ls".into(), key_delay_ms: 0 },
            MacroStep::Key { key: "RETURN".into() },
        ]
    );
    assert!(!app.is_recording());
}

#[test]
fn empty_recording_is_discarded() {
    let (mut app, _) = app("rec-empty", "{}");
    app.new_tab_plain("t");
    assert!(app.start_recording());
    assert_eq!(app.stop_recording_at(100), None);
    assert!(!app.is_recording());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test macros_ui record -v`
Expected: FAIL。

- [ ] **Step 3: 实现**

- `start_recording`：要求 `tabs.get(active).is_some()`、`macro_recording.is_none()`、`macro_execution.is_none()`；存入目标 tab id 与 `MacroRecorder::default()`。
- `stop_recording_at(now_ms)`：取出 recording，`recorder.finish(now_ms)`；空返回 `None`，否则 `Some(steps)`。`stop_recording()` 用 `now_ms()` 调它。
- `term_view::draw_term` 增加 `record: Option<&mut MacroRecorder>` 参数：
  - `Event::Text(s)` 且无 Ctrl/Alt 时，先 `tab.send_text(&s)`；若 `text_is_recordable(&s)`，再 `recorder.feed_text(&s, now_ms())`（纯 `\r`/`\t` 的文本事件丢弃，避免与 Key 步骤重复）。
  - `Event::Key { pressed, repeat, .. }` 且 `pressed && !repeat`：`record_key_name(key)` 有值则 `feed_key`，然后照旧 `handle_key`。
  - 输入事件仍只在 `input_enabled` 时消费。
- `app.ui` 调用处：
  ```rust
  let target = self.macro_recording.as_ref().map(|r| r.target_tab_id);
  let recording = target.is_some_and(|id| self.tabs.get(self.active).is_some_and(|t| t.id == id));
  let record = if recording {
      self.macro_recording.as_mut().map(|r| &mut r.recorder)
  } else {
      None
  };
  ```
  与 `self.tabs.get_mut(self.active)`、`&self.fonts` 分开借用字段，避免整 `self` 借用冲突；切到其他 tab 时不采集输入。
- 横幅：在 `CentralPanel` 内、`draw_term` 之前，若 `is_recording()` 则画一条 26 px 高、`fill #fff3f3`、上边框 `#e03131` 的横条；左侧文本 `RECORDING_BANNER_TEXT`（`#c92a2a`，11 px），右侧 64×20 `停止` 按钮；点击调 `stop_recording()`，有步骤则 `macro_name_dialog = Some(MacroNameDialog { value: default_recorded_name(&steps), purpose: NamePurpose::SaveRecording(steps) })`。对话框绘制在 Task 6 接入，本任务只落状态，测试不依赖绘制。
- `record_key_name` 映射：`Enter`→`RETURN`、`Tab`→`TAB`、`Backspace`→`BACKSPACE`、`Escape`→`ESC`、方向键、`Home`、`End`、`PageUp`、`PageDown`、`Insert`、`Delete`、`F1`–`F12`；其余 `None`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test macros_ui -v`
Expected: PASS。
Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 无告警。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/macro_ui.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/src/term_view.rs comtool-rs/crates/comtool-app/tests/macros_ui.rs
git commit -m "feat(rust): 宏录制接入终端输入与横幅（M4-WP5）"
```

---

### Task 3: 侧栏宏页

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`
- Test: `comtool-rs/crates/comtool-app/src/sidebar.rs`（模块内测试）

**Interfaces:**
- Consumes: `ComtoolApp.macros`、`is_recording`、`start_recording`、`stop_recording`。
- Produces:
  - `SidebarTab::Macros`
  - `pub fn macro_row_text(m: &Macro) -> (String, Option<String>)`
  - `fn draw_macros(app: &mut ComtoolApp, ui: &mut egui::Ui)`

- [ ] **Step 1: 写失败测试**

在 `sidebar.rs` 的测试模块追加：

```rust
#[test]
fn macro_row_text_carries_name_and_hotkey() {
    let m = comtool_core::macros::Macro {
        name: "deploy".into(),
        hotkey: Some("F5".into()),
        ..Default::default()
    };
    assert_eq!(macro_row_text(&m), ("deploy".into(), Some("F5".into())));
    let plain = comtool_core::macros::Macro {
        name: "plain".into(),
        ..Default::default()
    };
    assert_eq!(macro_row_text(&plain), ("plain".into(), None));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app sidebar::tests macro_row_text -v`
Expected: FAIL，函数不存在。

- [ ] **Step 3: 实现**

- `SidebarTab` 增加 `Macros`；轨道按钮顺序改为 `≡`（会话）、`⚙`（工具）、`▶`（宏，tooltip `宏（命令一键发送）`），再 `SF`。
- `draw_macros`：
  - 顶部通栏按钮：`录制新宏` / `停止录制宏`；`enabled = tabs.get(active).is_some() && (is_recording() || macro_execution.is_none())`；tooltip `录制新宏 / 停止录制`。点击在 `start_recording()` 与 `stop_recording()` 之间切换；停止有步骤时写入 `macro_name_dialog` 的 `SaveRecording`（Task 2 已接）。
  - 分组条 `已保存的宏`：有宏时 `theme.section_text`，空时 `#9e9e9e`。
  - 列表：每行高约 22 px，左侧 13 px 灰环 + 蓝色 `▶`（用 `◯` + `▶` 文本拼合），名称，右侧热键（11 px，弱色）。单击把索引写入 `app.macro_selected`，选中行高亮。
  - 本任务只做页面与选中；右键 9 项菜单、双击执行、导入导出统一在 Task 6 接入，保证本任务结束时可编译并测试。
- `macro_row_text` 直接返回 `(name.clone(), hotkey.clone())`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app sidebar::tests -v`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/sidebar.rs
git commit -m "feat(rust): 侧栏宏页与录制入口（M4-WP5）"
```

---

### Task 4: 宏编辑器与步骤编辑对话框

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/macro_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Test: `comtool-rs/crates/comtool-app/tests/macros_ui.rs`

**Interfaces:**
- Consumes: `MacroStep`、`MacroKeys::ALL`、`Hotkey::options`。
- Produces:
  - `StepKind { Text, Key, Sleep, Wait }`
  - `StepEditor { kind, text, key_delay_ms, key, sleep_ms, pattern, editing: Option<usize>, insert_at: usize }`；`new(Option<&MacroStep>, usize)`、`to_step() -> MacroStep`
  - `MacroEditor { index, name, steps, hotkey, selected, step_editor }`；`open(index, &Macro)`、`delete_selected()`、`replace_selected(MacroStep)`、`insert_step(usize, MacroStep)`
  - `ComtoolApp::{request_edit, apply_editor}`、`draw_macro_editor`、`draw_step_editor`。

- [ ] **Step 1: 写失败测试**

在 `tests/macros_ui.rs` 追加：

```rust
use comtool_app::macro_ui::{MacroEditor, StepEditor, StepKind};

fn sample_macro(steps: Vec<MacroStep>) -> Macro {
    Macro {
        id: "id".into(),
        name: "m".into(),
        steps,
        hotkey: Some("F5".into()),
        ..Default::default()
    }
}

#[test]
fn editor_works_on_copy_and_cancel_keeps_original() {
    let original = sample_macro(vec![
        MacroStep::Text { text: "ls".into(), key_delay_ms: 0 },
        MacroStep::Key { key: "RETURN".into() },
    ]);
    let mut editor = MacroEditor::open(3, &original);
    assert_eq!(editor.name, "m");
    assert_eq!(editor.hotkey.as_deref(), Some("F5"));
    assert_eq!(editor.selected, Some(0));

    editor.delete_selected();
    assert_eq!(editor.steps.len(), 1);
    assert_eq!(editor.steps[0], MacroStep::Key { key: "RETURN".into() });
    assert_eq!(editor.selected, Some(0));

    editor.insert_step(1, MacroStep::Sleep { ms: 5 });
    assert_eq!(editor.steps.len(), 2);
    editor.selected = Some(1);
    editor.replace_selected(MacroStep::Key { key: "TAB".into() });
    assert_eq!(editor.steps[1], MacroStep::Key { key: "TAB".into() });
    assert_eq!(original.steps.len(), 2, "原宏不得被修改");
}

#[test]
fn step_editor_defaults_and_maps_each_kind() {
    let fresh = StepEditor::new(None, 0);
    assert_eq!(fresh.kind, StepKind::Text);
    assert_eq!(
        fresh.to_step(),
        MacroStep::Text { text: String::new(), key_delay_ms: 0 }
    );

    let key = StepEditor::new(
        Some(&MacroStep::Key { key: "F12".into() }),
        0,
    );
    assert_eq!(key.kind, StepKind::Key);
    assert_eq!(key.key, "F12");

    let sleep = StepEditor::new(Some(&MacroStep::Sleep { ms: 600_000 }), 0);
    assert_eq!(sleep.to_step(), MacroStep::Sleep { ms: 600_000 });

    let wait = StepEditor::new(
        Some(&MacroStep::Wait { pattern: "done*".into(), timeout_ms: 500 }),
        0,
    );
    assert_eq!(wait.kind, StepKind::Wait);
    assert_eq!(wait.pattern, "done*");
    assert_eq!(
        wait.to_step(),
        MacroStep::Wait { pattern: "done*".into(), timeout_ms: 30_000 },
        "步骤对话框不提供超时输入，确定时回默认 30 s"
    );
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test macros_ui editor -v`
Expected: FAIL。

- [ ] **Step 3: 实现**

- `StepEditor::new`：新建默认 `Text`、空文本、延迟 0、`key = "RETURN"`、`sleep_ms = 1000`、空 pattern；编辑已有步骤时按 kind 回填。`to_step` 对 text 延迟 `clamp(0, 5000)`、sleep `clamp(0, 600_000)`。
- `MacroEditor::open`：复制名称、步骤、热键；步骤非空时 `selected = Some(0)`，否则 `None`；`step_editor = None`。
- `request_edit(index)`：`macro_editor = Some(MacroEditor::open(index, &self.macros[index]))`。
- `apply_editor()`：取 editor；`macro_editor = None` 前先校验 hotkey：
  - 热键与当前不同时先调 `assign_hotkey(index, Some(hotkey))`；失败则保留窗口并 `macro_info` 提示 `快捷键不可用（保留组合或已被其他宏占用），未分配。`，步骤与热键都不提交。
  - 成功则将 `editor.steps` 写回 `self.macros[index].steps`、`save_macros()`。
  - 与 C# 的差异：C# 在关闭窗口后先写入步骤再校验热键，冲突时改动只留在内存、不写盘；Rust 改为先校验、冲突不提交，避免界面状态与配置不一致。此差异在验收报告中记录。
- `draw_macro_editor(ctx)`：`egui::Window::new("宏编辑")`，`default_width(560).default_height(400).resizable(false)`，居中；顶部宏名 13 px 粗体；中部左右分栏：`ScrollArea` + `selectable_label` 步骤列表（`summary()`），右侧 132 px 宽四个按钮，文案照 C#；底部 `快捷键:` + `ComboBox`（`Hotkey::options()`，`<none>` 映射 `None`）+ 灰色提示 + 右对齐 `确定`/`取消`。
- `draw_step_editor(ctx)`：`egui::Window::new("宏编辑")`，440×300，四个 `radio_value`；文本框/下拉/DragValue 按 C# 范围；`确定` 调 `to_step` 后 `replace_selected` 或 `insert_step`，`取消` 清 `step_editor`。
- 列表选中行不存在时，`编辑选定的行`/`删除行` 禁用；`在上方插入新行` 无选中插到 0，`在下方插入新行` 无选中插到末尾。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test macros_ui editor -v`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/macro_ui.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/tests/macros_ui.rs
git commit -m "feat(rust): 宏编辑器与步骤编辑对话框（M4-WP5）"
```

---

### Task 5: 窗口级热键、Ctrl+Space 弹层与回放

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/macro_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/tabs.rs`
- Modify: `comtool-rs/crates/comtool-term/src/term.rs`
- Modify: `comtool-rs/crates/comtool-term/src/lib.rs`
- Test: `comtool-rs/crates/comtool-app/tests/macros_ui.rs`
- Test: `comtool-rs/crates/comtool-term/src/term.rs`（模块内测试）

**Interfaces:**
- Consumes: `comtool_core::macros::{MacroRun, MacroRunState, MacroSink}`。
- Produces:
  - `Term::transcript(&self) -> String`
  - `MacroPopup { selected: usize }`
  - `ComtoolApp::{start_macro, start_macro_at, tick_macro, tick_macro_at, cancel_macro, macro_popup_toggle, macro_popup_move, macro_popup_selected, macro_popup_take, hotkey_for}`。

- [ ] **Step 1: 写失败测试**

在 `term.rs` 测试模块追加：

```rust
#[test]
fn transcript_joins_history_and_drops_trailing_blanks() {
    let mut term = Term::new(20, 3, 100);
    for i in 0..6 {
        term.write(format!("line {i}\r\n").as_bytes());
    }
    let text = term.transcript();
    assert!(text.contains("line 0"), "回滚区仍应包含: {text}");
    assert!(text.contains("line 5"));
    assert!(!text.ends_with("\n\n"), "末尾空行应省略: {text:?}");
}
```

在 `tests/macros_ui.rs` 追加：

```rust
use comtool_app::macro_ui::MacroPopup;

#[test]
fn macro_execution_sends_to_captured_tab() {
    let (mut app, _) = app("run", "{}");
    let first = app.new_tab_plain("a");
    let idx = app
        .add_macro(
            "m",
            vec![MacroStep::Text { text: "hello".into(), key_delay_ms: 0 }],
            None,
        )
        .unwrap();
    app.active = first;
    assert!(app.start_macro_at(idx, 0));
    assert!(!app.start_macro_at(idx, 0), "执行中不可重入");

    let second = app.new_tab_plain("b");
    app.tick_macro_at(0);
    assert!(app.tabs[first].term.visible_text().join("").contains("hello"));
    assert!(!app.tabs[second].term.visible_text().join("").contains("hello"));
    assert!(app.macro_execution.is_none());
}

#[test]
fn popup_selection_wraps_and_take_closes() {
    let (mut app, _) = app("popup", "{}");
    app.add_macro("a", vec![MacroStep::Sleep { ms: 1 }], None);
    app.add_macro("b", vec![MacroStep::Sleep { ms: 1 }], None);
    app.macro_popup = Some(MacroPopup::default());
    assert_eq!(app.macro_popup_selected(), Some(0));
    app.macro_popup_move(1);
    assert_eq!(app.macro_popup_selected(), Some(1));
    app.macro_popup_move(1);
    assert_eq!(app.macro_popup_selected(), Some(0), "末尾循环");
    app.macro_popup_move(-1);
    assert_eq!(app.macro_popup_selected(), Some(1), "首个向前循环到末尾");
    assert_eq!(app.macro_popup_take(), Some(1));
    assert!(app.macro_popup.is_none());
}

#[test]
fn popup_does_not_open_without_macros() {
    let (mut app, _) = app("popup-empty", "{}");
    app.macro_popup_toggle();
    assert!(app.macro_popup.is_none());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test macros_ui macro_execution -v`
Run: `cargo test -p comtool-term transcript_joins -v`
Expected: FAIL。

- [ ] **Step 3: 实现**

- `Term::transcript`：从 `grid.topmost_line().0` 到 `bottommost_line().0` 逐行取 `grid[Line(i)]`，跳过 `WIDE_CHAR_SPACER`/`LEADING_WIDE_CHAR_SPACER`，去掉行尾空格；从末尾回退跳过空白行，再逐行 `\n` 连接。
- `start_macro_at(index, now_ms)`：要求活动 tab 存在、`macro_recording.is_none()`、`macro_execution.is_none()`；记录目标 `tab.id` 与 `MacroRun::new(&self.macros[index], now_ms)`。
- `tick_macro_at(now_ms)`：
  - 无 execution 直接返回；
  - 目标 tab 已关闭 → `cancel_macro()`；
  - 否则取 `macro_execution.as_mut()` 与目标 `Tab`，构造 `TabSink { tab }`（`send_text` 调 `tab.send_text`，`capture_output` 调 `tab.term.transcript()`），调 `run.tick(now_ms, &mut sink)`；
  - `Completed` / `Cancelled` 后清空 `macro_execution`，请求重绘。
- `cancel_macro`：`macro_execution = None`；`close_tab` 里若关闭的是执行目标 tab，调用它。
- `macro_popup_toggle`：已打开则关闭；否则仅当 `!macros.is_empty()` 且未录制、未执行时置 `Some(MacroPopup::default())`。
- `macro_popup_move(delta)`：弹层存在且宏非空时按 `len` 环绕更新 `selected`；`macro_popup_selected` 返回 `min(selected, len-1)`；`macro_popup_take` 关闭并返回选中索引。
- `app.ui` 每帧顺序：
  1. 任一对话框（`dialog_open`、`ssh_prompt`、`remove_confirm`、`find.open`、`macro_editor`、`macro_name_dialog`、`macro_confirm`、`macro_info`、`macro_path_dialog`）存在时跳过宏键盘处理；
  2. `Ctrl+Space` 切换弹层（仅当 `macros` 非空、`macro_recording.is_none()`、`macro_execution.is_none()` 且 `ctx.memory(|m| m.focused().is_none())`）；
  3. 弹层打开时 `ArrowUp/ArrowDown/Enter/Escape` 只操作弹层并吞掉；
  4. 否则遍历 `self.macros`，用 `Hotkey::parse` + `matches_egui` 匹配当前按键，命中即 `start_macro`；录制中的按键只录制、不触发热键；
  5. `tick_macro()`。
- `draw_macro_popup(ctx)`：`egui::Area` 居中，宽 300，`Frame` 用 `theme.panel_bg` + 1 px `theme.border`；每行名称 + 热键，选中行 `fill(theme.selection)`；点击执行并关闭。
- `start_macro`/`tick_macro` 用 `now_ms()` 包装确定性版本。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test macros_ui -v`
Run: `cargo test -p comtool-term -v`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/macro_ui.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/src/tabs.rs comtool-rs/crates/comtool-term/src/term.rs comtool-rs/crates/comtool-term/src/lib.rs comtool-rs/crates/comtool-app/tests/macros_ui.rs
git commit -m "feat(rust): 宏热键、Ctrl+Space 弹层与回放（M4-WP5）"
```

---

### Task 6: 命名/删除/提示对话框、导入导出与应用菜单

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/macro_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app_menu.rs`
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`
- Test: `comtool-rs/crates/comtool-app/tests/macros_ui.rs`

**Interfaces:**
- Consumes: `comtool_core::macros::{export_macros, parse_macros}`；`rfd` 仅在 `#[cfg(windows)]` 下使用。
- Produces:
  - `MacroNameDialog { value, purpose }`、`NamePurpose { Rename(usize), SaveRecording(Vec<MacroStep>) }`、`MacroNameDialog::take_trimmed() -> Option<String>`
  - `MacroConfirm { kind }`、`MacroConfirmKind { Delete(usize), Export }`
  - `MacroInfoDialog { title, message, kind }`、`InfoKind { Info, ExportWarning }`
  - `MacroPathDialog { purpose: PathPurpose, value: String }`、`PathPurpose { Import, Export }`
  - `ComtoolApp::{request_rename, request_delete, confirm_delete, import_macros_text, import_macros_file, export_macros_text, export_macros_file, apply_name, start_import, start_export, confirm_export_warning, finish_export, draw_macro_dialogs, draw_macro_path_dialog}`。

- [ ] **Step 1: 写失败测试**

在 `tests/macros_ui.rs` 追加：

```rust
use comtool_app::macro_ui::{MacroConfirm, MacroConfirmKind, MacroNameDialog, NamePurpose};

#[test]
fn import_appends_suffix_until_unique() {
    let (mut app, _) = app("import", "{}");
    let text = "[Macros]\ndeploy=12:0:0:ls -l|258:13:0:RETURN|\n";
    let (n, warnings) = app.import_macros_text(text);
    assert_eq!((n, warnings.len()), (1, 0));
    assert_eq!(app.macros[0].name, "deploy");

    app.import_macros_text(text);
    assert_eq!(app.macros[1].name, "deploy (imported)");
    app.import_macros_text(text);
    assert_eq!(app.macros[2].name, "deploy (imported) (imported)");
}

#[test]
fn export_roundtrips_through_import() {
    let (mut app, _) = app("export", "{}");
    app.add_macro(
        "deploy",
        vec![
            MacroStep::Text { text: "make: all".into(), key_delay_ms: 12 },
            MacroStep::Key { key: "RETURN".into() },
            MacroStep::Sleep { ms: 1200 },
        ],
        Some("F5".into()),
    );
    let text = app.export_macros_text();
    assert!(text.contains("deploy=12:12:0:make: all|258:13:0:RETURN|0:0:0:SLEEPEQUAL1200|"));
    assert!(text.contains("[MacrosHotkeys]"));

    let parsed = comtool_core::macros::parse_macros(&text);
    assert_eq!(parsed.macros[0].steps, app.macros[0].steps);
}

#[test]
fn name_dialog_trims_and_delete_confirms() {
    let dialog = MacroNameDialog {
        value: "  new name  ".into(),
        purpose: NamePurpose::Rename(2),
    };
    assert_eq!(dialog.take_trimmed().as_deref(), Some("new name"));

    let (mut app, _) = app("delete", "{}");
    app.add_macro("one", vec![MacroStep::Sleep { ms: 1 }], None);
    app.request_delete(0);
    assert!(matches!(
        app.macro_confirm.as_ref(),
        Some(MacroConfirm { kind: MacroConfirmKind::Delete(0) })
    ));
    app.confirm_delete();
    assert!(app.macros.is_empty());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app --test macros_ui import -v`
Expected: FAIL。

- [ ] **Step 3: 实现**

- `request_rename(i)`：`macro_name_dialog = Some(MacroNameDialog { value: name, purpose: Rename(i) })`。
- `request_delete(i)`：`macro_confirm = Some(MacroConfirm { kind: Delete(i) })`；`confirm_delete` 调 `delete_macro` 并清状态。
- `apply_name`：取 `take_trimmed`；`Rename(i)` 调 `rename_macro`；`SaveRecording(steps)` 调 `add_macro(&name, steps, None)`。空名不关闭对话框。
- `import_macros_text`：`parse_macros`；逐个在重名时循环加 ` (imported)`，新 id，push；全部完成后 `save_macros`；返回 `(导入数, 警告)`。
- `export_macros_text`：`export_macros(&self.macros)`。
- `start_import`：Windows 用 `rfd::FileDialog::new().add_filter("Macros file", &["mxtmacros"]).pick_file()`（调用放在 `#[cfg(windows)]` 分支）；其他平台 `macro_path_dialog = Some(MacroPathDialog { purpose: Import, value: String::new() })`。拿到路径后读文本：失败 `macro_info = Info("导入宏", "读取宏文件失败：...")`；成功 `macro_info = Info("导入宏", message)`，message 为：
  - 首行 `导入 {n} 个宏`；
  - 有警告时追加 `，警告 {m} 条：\n` + 前 3 条，`m > 3` 再追加 `\n…`（照 C#）。
- `start_export`：先 `macro_info = Some(MacroInfoDialog { title: "导出宏".into(), message: EXPORT_WARNING.into(), kind: ExportWarning })`。
- `confirm_export_warning`：`InfoKind::ExportWarning` 的 `是(Y)` 调 `finish_export`；`否(N)` 只清 `macro_info`。
- `finish_export`：Windows 用 `rfd::FileDialog::new().set_file_name("MobaXterm Macros.mxtmacros").save_file()`（`#[cfg(windows)]` 分支）；其他平台 `macro_path_dialog = Some(MacroPathDialog { purpose: Export, value: "MobaXterm Macros.mxtmacros".into() })`。写 `export_macros_text()`；成功 `macro_info = Info("导出宏", "宏已导出到 \"path\"")`，失败 `导出宏失败：...`。
- `draw_macro_path_dialog(ctx)`：460×170，单行路径输入，`确定` 按 purpose 调 `start_import`/`finish_export` 的路径版本（抽成 `import_macros_file(path)`、`export_macros_file(path)` 便于测试与复用），`取消` 清状态。
- `draw_macro_dialogs(ctx)`：
  - 命名：`egui::Window::new("COMTool")` 460×200，提示 `请为此宏输入一个名称` + 单行输入（首次绘制请求全选），底部 `确定`/`取消`；空名时确定按钮禁用。
  - 删除：460×170，`确定删除宏 "X" 吗？` + `是(Y)`/`否(N)`。
  - 提示/导出警告：460×190/200；`ExportWarning` 文案 `警告：宏将在不加密的情况下导出。如果宏包含机密信息，这可能是危险的。您确定要继续吗？` + `是(Y)`/`否(N)`；`Info` 只留 `确定`。
- `app_menu::menu_body` 在 `语法高亮` 子菜单之后插入 `宏` 子菜单：`录制新宏`/`停止录制宏`（按录制状态二选一或都显示并各自置灰）、分隔线、每个宏名（无宏时禁用占位 `（无宏）`；点击调 `start_macro(i)`）、分隔线、`导入宏...`、`导出宏...`。
- `sidebar` 宏页接入完整右键菜单与双击执行：
  - 顺序 9 项：`重命名 "X"`、`编辑 "X"`、`复制 "X"`、`删除 "X"`、分隔线、`分配快捷键 "X"`（同编辑器）、`执行 "X"`、`创建桌面快捷方式(W)`（禁用，hover `暂不支持（框架已预留）`）、分隔线、`导入宏(Y)`、`导出宏(Z)`。
  - 动作分别调 `request_rename`、`request_edit`、`duplicate_macro`、`request_delete`、`request_edit`、`start_macro`、`start_import`、`start_export`；双击行调 `start_macro`。
- `app.ui` 末尾调用 `macro_ui::draw_macro_editor`、`draw_step_editor`、`draw_macro_popup`、`draw_macro_dialogs`、`draw_macro_path_dialog`。
- 常量 `EXPORT_WARNING = "警告：宏将在不加密的情况下导出。如果宏包含机密信息，这可能是危险的。您确定要继续吗？"`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app --test macros_ui -v`
Expected: PASS。
Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 无告警。

- [ ] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/macro_ui.rs comtool-rs/crates/comtool-app/src/app.rs comtool-rs/crates/comtool-app/src/app_menu.rs comtool-rs/crates/comtool-app/src/sidebar.rs comtool-rs/crates/comtool-app/tests/macros_ui.rs
git commit -m "feat(rust): 宏对话框、导入导出与应用菜单（M4-WP5）"
```

---

### Task 7: VM 验收与截图

**Files:**
- Create: `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp5-report.md`
- Create: `docs/superpowers/plans/assets/m4-wp5-macros.png`
- Create: `docs/superpowers/plans/assets/m4-wp5-editor.png`
- Create: `docs/superpowers/plans/assets/m4-wp5-popup.png`
- Create: `docs/superpowers/plans/assets/m4-wp5-recording.png`

- [ ] **Step 1: 本机测试与 clippy**

Run: `cargo test --workspace`
Expected: 0 failed。
Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 无告警。

- [ ] **Step 2: VM 原生构建**

在 `172.16.66.163` 执行（不终止 C# 进程）：
`set AWS_LC_SYS_PREBUILT_NASM=1 && cargo build -p comtool-app`
Expected: 构建成功。

- [ ] **Step 3: 功能验收**

- 打开本地或 SSH 终端，点 `录制新宏`，输入 `echo hi` 回车；停止后命名 `demo`；列表出现 `demo`，`config.json` 的 `macros` 含 `text` + `RETURN` 两步。
- 编辑器：插入 `睡眠 500 ms`、`等待字符串 "hi"`，确定后列表摘要正确；取消不写盘。
- 分配 `F5`，打开另一个 tab 后回到原 tab 按 `F5`，回放发送到开始执行时的活动 tab；执行中切 tab 不改变目标。冲突热键提示文案正确。
- `Ctrl+Space` 弹出宏列表，上下选择、回车执行、Esc 关闭；查找条或对话框打开时不弹出。
- 右键宏行：9 项顺序与禁用项正确；复制后缀、重命名去空格、删除确认、导入同名后缀均生效。
- 导入/导出各做一次 roundtrip，导出前出现明文警告；重启后宏与热键保持。

- [ ] **Step 4: 截图**

用 RDP/PrintWindow 保存四张图，记录 SHA-256。

- [ ] **Step 5: 回填并提交**

在 report 记录命令、结果、截图哈希、与 C# 的逐项差异。提交：

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp5-report.md docs/superpowers/plans/assets/m4-wp5-*.png
git commit -m "docs(rust): M4-WP5 宏界面验收回填"
```
