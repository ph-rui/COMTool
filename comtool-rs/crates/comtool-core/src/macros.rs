//! 宏（MobaXterm 风格）：配置模型、旧格式迁移、步骤、按键表、
//! `.mxtmacros` 读写、录制合成与回放状态机。
//!
//! 对应 C# 程序集 `COMTool.Core.Macros`（`MacroStep`、`MacroStepDto`、
//! `MacroDefinition`、`MacroFile`、`MacroMigrator`、`MacroRecorder`、
//! `MacroRunner`）与 `ComtoolConfig.MacroConfig`。
//!
//! 本模块全部为纯逻辑：时间以调用方传入的毫秒数推进（`now_ms`），
//! 便于 headless 测试；UI 每帧 `tick` 一次。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------------------
// 配置 DTO（config.json 的 `macros` 数组）
// ---------------------------------------------------------------------------

/// 一个宏步骤的 JSON 形态；`kind` 为 `text|key|sleep|wait`。
/// 未知键经 `extra` 原样保留（C# `JsonExtensionData` 对等）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroStepDto {
    #[serde(default = "def_step_kind")]
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
    /// 文本步骤的逐字符延迟（ms），0 = 整段发送。
    #[serde(default)]
    pub key_delay_ms: i32,
    /// 按键步骤的键名（见 `MacroKeys::ALL`）。
    #[serde(default)]
    pub key: Option<String>,
    /// sleep 步骤的时长（ms）。
    #[serde(default)]
    pub ms: i32,
    /// wait 步骤的匹配串。
    #[serde(default)]
    pub pattern: Option<String>,
    /// wait 步骤的超时（ms），0 = 默认 30000。
    #[serde(default = "def_wait_timeout")]
    pub timeout_ms: i32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

fn def_step_kind() -> String {
    "text".into()
}
fn def_wait_timeout() -> i32 {
    30_000
}

impl Default for MacroStepDto {
    fn default() -> Self {
        Self {
            kind: def_step_kind(),
            text: None,
            key_delay_ms: 0,
            key: None,
            ms: 0,
            pattern: None,
            timeout_ms: def_wait_timeout(),
            extra: HashMap::new(),
        }
    }
}

/// 一个宏的配置形态（C# `MacroConfig`，字段顺序与之一致）。
/// `text`/`append_enter` 是旧版字段：写回时继续输出，供旧版读取；
/// `steps` 非空时以 `steps` 为准。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroConfig {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub steps: Vec<MacroStepDto>,
    /// 全局热键（如 `F5`、`Ctrl+Shift+M`），空 = 无。
    #[serde(default)]
    pub hotkey: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default = "def_append_enter")]
    pub append_enter: bool,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

fn def_append_enter() -> bool {
    true
}

impl Default for MacroConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            steps: Vec::new(),
            hotkey: None,
            text: String::new(),
            append_enter: def_append_enter(),
            extra: HashMap::new(),
        }
    }
}

/// 把旧版「单条文本 + 可选回车」宏迁移为步骤宏。
///
/// 规则与 C# `MacroMigrator` + 加载期迁移一致：
/// - `steps` 非空时绝不迁移；
/// - `text` 为空字符串时不迁移（C# 外层用 `IsNullOrEmpty`）；
/// - 文本非空白时生成一个 text 步骤（原样保留，含换行）；
/// - `appendEnter` 时追加 `RETURN` 按键步骤（空白/空文本也追加）。
pub fn migrate_legacy_macros(cfg: &mut crate::config::AppConfig) {
    for m in &mut cfg.macros {
        if !m.steps.is_empty() {
            continue;
        }
        if m.text.is_empty() {
            continue;
        }
        if !m.text.trim().is_empty() {
            m.steps.push(MacroStepDto {
                kind: "text".into(),
                text: Some(m.text.clone()),
                ..Default::default()
            });
        }
        if m.append_enter {
            m.steps.push(MacroStepDto {
                kind: "key".into(),
                key: Some("RETURN".into()),
                ..Default::default()
            });
        }
    }
}

// ---------------------------------------------------------------------------
// 运行时步骤模型与按键表
// ---------------------------------------------------------------------------

/// 四类步骤（C# `MacroStepKind`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroStep {
    /// 输入文本；`key_delay_ms` 为 0 时整段发送，否则逐字符间隔发送。
    Text { text: String, key_delay_ms: u32 },
    /// 按一个 xterm 按键（键名见 `MacroKeys::ALL`）。
    Key { key: String },
    /// 等待毫秒数。
    Sleep { ms: u32 },
    /// 等待终端输出出现 `pattern`（支持 `*`/`?` 通配），超时 `timeout_ms` 后跳过。
    Wait { pattern: String, timeout_ms: u32 },
}

impl MacroStep {
    /// 步骤编辑器显示文本（C# `DisplaySummary`）。
    pub fn summary(&self) -> String {
        match self {
            MacroStep::Text { text, .. } => {
                let shown = if text.contains('\n') {
                    format!("{}…", text.split('\n').next().unwrap_or_default())
                } else {
                    text.clone()
                };
                format!("\"{shown}\"")
            }
            MacroStep::Key { key } => key.clone(),
            MacroStep::Sleep { ms } => format!("SLEEP ms={ms}"),
            MacroStep::Wait { pattern, .. } => format!("WAIT \"{pattern}\""),
        }
    }

    pub fn to_dto(&self) -> MacroStepDto {
        let mut dto = MacroStepDto::default();
        match self {
            MacroStep::Text { text, key_delay_ms } => {
                dto.kind = "text".into();
                dto.text = Some(text.clone());
                dto.key_delay_ms = *key_delay_ms as i32;
            }
            MacroStep::Key { key } => {
                dto.kind = "key".into();
                dto.key = Some(key.clone());
            }
            MacroStep::Sleep { ms } => {
                dto.kind = "sleep".into();
                dto.ms = *ms as i32;
            }
            MacroStep::Wait { pattern, timeout_ms } => {
                dto.kind = "wait".into();
                dto.pattern = Some(pattern.clone());
                dto.timeout_ms = *timeout_ms as i32;
            }
        }
        dto
    }

    pub fn from_dto(dto: &MacroStepDto) -> Self {
        match dto.kind.as_str() {
            "text" => MacroStep::Text {
                text: dto.text.clone().unwrap_or_default(),
                key_delay_ms: dto.key_delay_ms.max(0) as u32,
            },
            "key" => MacroStep::Key {
                key: dto.key.clone().unwrap_or_else(|| "RETURN".into()),
            },
            "sleep" => MacroStep::Sleep { ms: dto.ms.max(0) as u32 },
            "wait" => MacroStep::Wait {
                pattern: dto.pattern.clone().unwrap_or_default(),
                // 0 或负数回落默认 30 s（C# `timeoutMs > 0 ? timeoutMs : 30_000`）。
                timeout_ms: if dto.timeout_ms > 0 { dto.timeout_ms as u32 } else { 30_000 },
            },
            _ => MacroStep::Sleep { ms: 0 },
        }
    }
}

/// 26 个按键名与 xterm 序列 / Windows VK 码（照 C# `MacroKeys` 逐项）。
pub struct MacroKeys;

impl MacroKeys {
    /// C# `All` 顺序，步骤编辑器按键面板用。
    pub const ALL: [&str; 26] = [
        "RETURN", "TAB", "BACKSPACE", "ESC",
        "UP", "DOWN", "LEFT", "RIGHT",
        "HOME", "END", "PAGEUP", "PAGEDOWN",
        "INSERT", "DELETE",
        "F1", "F2", "F3", "F4", "F5", "F6",
        "F7", "F8", "F9", "F10", "F11", "F12",
    ];

    fn entry(name: &str) -> Option<(&'static str, u32)> {
        let n = name.to_ascii_uppercase();
        match n.as_str() {
            "RETURN" => Some(("\r", 13)),
            "TAB" => Some(("\t", 9)),
            "BACKSPACE" => Some(("\u{7f}", 8)),
            "ESC" => Some(("\u{1b}", 27)),
            "UP" => Some(("\u{1b}[A", 38)),
            "DOWN" => Some(("\u{1b}[B", 40)),
            "RIGHT" => Some(("\u{1b}[C", 39)),
            "LEFT" => Some(("\u{1b}[D", 37)),
            "HOME" => Some(("\u{1b}[H", 36)),
            "END" => Some(("\u{1b}[F", 35)),
            "PAGEUP" => Some(("\u{1b}[5~", 33)),
            "PAGEDOWN" => Some(("\u{1b}[6~", 34)),
            "INSERT" => Some(("\u{1b}[2~", 45)),
            "DELETE" => Some(("\u{1b}[3~", 46)),
            "F1" => Some(("\u{1b}OP", 112)),
            "F2" => Some(("\u{1b}OQ", 113)),
            "F3" => Some(("\u{1b}OR", 114)),
            "F4" => Some(("\u{1b}OS", 115)),
            "F5" => Some(("\u{1b}[15~", 116)),
            "F6" => Some(("\u{1b}[17~", 117)),
            "F7" => Some(("\u{1b}[18~", 118)),
            "F8" => Some(("\u{1b}[19~", 119)),
            "F9" => Some(("\u{1b}[20~", 120)),
            "F10" => Some(("\u{1b}[21~", 121)),
            "F11" => Some(("\u{1b}[23~", 122)),
            "F12" => Some(("\u{1b}[24~", 123)),
            _ => None,
        }
    }

    /// xterm 转义序列（发送用）；未知键返回 None（不发送）。
    pub fn sequence(name: &str) -> Option<&'static str> {
        Self::entry(name).map(|(s, _)| s)
    }

    /// Windows VK 码（`.mxtmacros` 258 步导出用）；未知键返回 None。
    pub fn vk_code(name: &str) -> Option<u32> {
        Self::entry(name).map(|(_, v)| v)
    }
}

/// 运行时宏对象（C# `MacroDefinition` + 配置往返所需字段）。
/// `text`/`append_enter`/`extra` 仅用于配置序列化，不参与回放。
#[derive(Debug, Clone, PartialEq)]
pub struct Macro {
    pub id: String,
    pub name: String,
    pub steps: Vec<MacroStep>,
    pub hotkey: Option<String>,
    pub text: String,
    pub append_enter: bool,
    pub extra: HashMap<String, Value>,
}

impl Default for Macro {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            steps: Vec::new(),
            hotkey: None,
            text: String::new(),
            append_enter: true,
            extra: HashMap::new(),
        }
    }
}

impl Macro {
    pub fn from_config(cfg: &MacroConfig) -> Self {
        Self {
            id: cfg.id.clone(),
            name: cfg.name.clone(),
            steps: cfg.steps.iter().map(MacroStep::from_dto).collect(),
            hotkey: cfg.hotkey.clone(),
            text: cfg.text.clone(),
            append_enter: cfg.append_enter,
            extra: cfg.extra.clone(),
        }
    }

    pub fn to_config(&self) -> MacroConfig {
        MacroConfig {
            id: self.id.clone(),
            name: self.name.clone(),
            steps: self.steps.iter().map(MacroStep::to_dto).collect(),
            hotkey: self.hotkey.clone(),
            text: self.text.clone(),
            append_enter: self.append_enter,
            extra: self.extra.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// .mxtmacros 导入导出（C# `MacroFile`）
// ---------------------------------------------------------------------------

pub const DEFAULT_MACRO_FILE_NAME: &str = "MobaXterm Macros.mxtmacros";

/// 步骤类型 id（`.mxtmacros` 首段）：`0:0:0:SLEEPEQUAL<ms>`、`12:<delay>:0:<text>`、
/// `258:<vk>:0:<KEY>`、`4:0:<timeout>:WAIT:<pattern>`（wait 编码为 COMTool 自有扩展）。
pub const TYPE_SLEEP: i32 = 0;
pub const TYPE_WAIT: i32 = 4;
pub const TYPE_TEXT: i32 = 12;
pub const TYPE_KEY: i32 = 258;

/// 解析结果：成功导入的宏 + 逐条警告（未知步骤、重复名等，英文原文照 C#）。
pub struct MacroFileResult {
    pub macros: Vec<Macro>,
    pub warnings: Vec<String>,
}

/// 导出 `.mxtmacros` 文本。名称中的换行替换为空格；热键段一律 `名称=0`
/// （MobaXterm 热键编码未公开，导出侧不写非 0 值）。
pub fn export_macros(macros: &[Macro]) -> String {
    let mut out = String::from("[Macros]\n");
    for m in macros {
        out.push_str(&escape_name(&m.name));
        out.push('=');
        for step in &m.steps {
            out.push_str(&encode_step(step));
            out.push('|');
        }
        out.push('\n');
    }
    out.push('\n');
    out.push_str("[MacrosHotkeys]\n");
    for m in macros {
        out.push_str(&escape_name(&m.name));
        out.push_str("=0\n");
    }
    out
}

fn encode_step(step: &MacroStep) -> String {
    match step {
        MacroStep::Text { text, key_delay_ms } => {
            format!("{TYPE_TEXT}:{key_delay_ms}:0:{text}")
        }
        MacroStep::Key { key } => match MacroKeys::vk_code(key) {
            Some(vk) => format!("{TYPE_KEY}:{vk}:0:{key}"),
            None => format!("{TYPE_KEY}:0:0:{key}"),
        },
        MacroStep::Sleep { ms } => format!("{TYPE_SLEEP}:0:0:SLEEPEQUAL{ms}"),
        MacroStep::Wait { pattern, timeout_ms } => format!("{TYPE_WAIT}:0:{timeout_ms}:WAIT:{pattern}"),
    }
}

fn escape_name(name: &str) -> String {
    name.replace(['\n', '\r'], " ")
}

/// 超过 40 字符的警告引用截断为前 40 字符 + `…`（C# `Truncate`）。
fn truncate_for_warning(value: &str) -> String {
    if value.chars().count() <= 40 {
        value.to_string()
    } else {
        let cut: String = value.chars().take(40).collect();
        format!("{cut}…")
    }
}

/// 解析 `.mxtmacros` 文本；未知步骤类型跳过并警告，不中断整个文件。
pub fn parse_macros(content: &str) -> MacroFileResult {
    let mut macros: Vec<Macro> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut hotkeys: HashMap<String, i64> = HashMap::new();
    let mut section = "";

    for line in normalized.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "[Macros]" {
            section = "macros";
            continue;
        }
        if line == "[MacrosHotkeys]" {
            section = "hotkeys";
            continue;
        }
        if line.starts_with('[') {
            section = "";
            continue;
        }
        let Some(eq) = line.find('=') else {
            continue;
        };
        if eq == 0 {
            continue;
        }
        let key = line[..eq].trim();
        let value = line[eq + 1..].trim();
        match section {
            "macros" => {
                if entries.iter().any(|(k, _)| k == key) {
                    warnings.push(format!(
                        "Duplicate macro \"{key}\" in file; keeping the first one."
                    ));
                    continue;
                }
                entries.push((key.to_string(), value.to_string()));
            }
            "hotkeys" => {
                if let Ok(code) = value.parse::<i64>() {
                    hotkeys.insert(key.to_string(), code);
                }
            }
            _ => {}
        }
    }

    for (name, raw_steps) in entries {
        let mut steps: Vec<MacroStep> = Vec::new();
        for raw in raw_steps.split('|') {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            if let Some(step) = decode_step(raw, &name, &mut warnings) {
                steps.push(step);
            }
        }
        if steps.is_empty() {
            warnings.push(format!("Macro \"{name}\": no recognizable steps, skipped."));
            continue;
        }
        let m = Macro { name, steps, ..Default::default() };
        // 热键编码未公开：值非 0 只警告，宏仍导入、热键丢弃。
        if let Some(&code) = hotkeys.get(&m.name)
            && code != 0
        {
            warnings.push(format!(
                "Macro \"{}\": unknown hotkey code {code}, ignored.",
                m.name
            ));
        }
        macros.push(m);
    }

    MacroFileResult { macros, warnings }
}

/// 前两个冒号的位置（C# `idx1`/`idx2` 语义）。
fn first_two_colons(raw: &str) -> Option<(usize, usize)> {
    let idx1 = raw.find(':')?;
    let idx2 = raw[idx1 + 1..].find(':')? + idx1 + 1;
    Some((idx1, idx2))
}

/// 解码单个步骤；按前三个 `:` 切四段，payload 本身可含 `:`。
fn decode_step(raw: &str, name: &str, warnings: &mut Vec<String>) -> Option<MacroStep> {
    // 按前两个 `:` 定位字段；少于两个冒号视为畸形步骤（C# 同判据）。
    let Some((idx1, idx2)) = first_two_colons(raw) else {
        warnings.push(format!(
            "Macro \"{name}\": skipping malformed step \"{}\".",
            truncate_for_warning(raw)
        ));
        return None;
    };
    let type_part = &raw[..idx1];
    let f1 = &raw[idx1 + 1..idx2];
    let after2 = &raw[idx2 + 1..];
    let (f2, payload) = match after2.find(':') {
        Some(idx3) => (&after2[..idx3], &after2[idx3 + 1..]),
        None => (after2, ""),
    };

    let type_id: i32 = match type_part.parse::<i32>() {
        Ok(v) => v,
        Err(_) => {
            warnings.push(format!(
                "Macro \"{name}\": skipping malformed step \"{}\".",
                truncate_for_warning(raw)
            ));
            return None;
        }
    };

    match type_id {
        TYPE_TEXT => {
            let delay = f1.parse::<i64>().unwrap_or(0).max(0) as u32;
            Some(MacroStep::Text { text: payload.to_string(), key_delay_ms: delay })
        }
        TYPE_KEY => {
            let key = if payload.is_empty() { "RETURN".to_string() } else { payload.to_string() };
            Some(MacroStep::Key { key })
        }
        TYPE_SLEEP => {
            let mut body = payload;
            body = body.strip_prefix("SLEEPEQUAL").unwrap_or(body);
            body = body.strip_prefix("SLEEP").unwrap_or(body);
            match body.trim().parse::<i64>() {
                Ok(ms) => Some(MacroStep::Sleep { ms: ms.max(0) as u32 }),
                Err(_) => {
                    warnings.push(format!("Macro \"{name}\": skipping malformed sleep step \"{}\".", truncate_for_warning(raw)));
                    None
                }
            }
        }
        TYPE_WAIT => {
            let pattern = payload.strip_prefix("WAIT:").unwrap_or(payload).to_string();
            let timeout = f2.parse::<i64>().unwrap_or(0);
            Some(MacroStep::Wait { pattern, timeout_ms: if timeout > 0 { timeout as u32 } else { 30_000 } })
        }
        other => {
            warnings.push(format!("Macro \"{name}\": skipping unknown step type {other} (\"{}\").", truncate_for_warning(raw)));
            None
        }
    }
}

// ---------------------------------------------------------------------------
// 录制合成（C# `MacroRecorder`）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct RecordedEvent {
    time_ms: i64,
    is_key: bool,
    value: String,
}

/// 把连续按键合成为步骤：文本相邻段合并；事件间隔超过阈值插 Sleep
/// （10 ms 取整、远离零、上限 `max_sleep_ms`）；Key 步骤切断文本段。
pub struct MacroRecorder {
    gap_threshold_ms: u32,
    max_sleep_ms: u32,
    events: Vec<RecordedEvent>,
}

impl Default for MacroRecorder {
    fn default() -> Self {
        Self::new(1000, 1200)
    }
}

impl MacroRecorder {
    pub fn new(gap_threshold_ms: u32, max_sleep_ms: u32) -> Self {
        Self {
            gap_threshold_ms,
            max_sleep_ms,
            events: Vec::new(),
        }
    }

    /// 录制到的按键文本；控制字符（除 `\t`、`\r`）丢弃。
    pub fn feed_text(&mut self, text: &str, now_ms: i64) {
        for ch in text.chars() {
            if ch.is_control() && ch != '\t' && ch != '\r' {
                continue;
            }
            self.events.push(RecordedEvent {
                time_ms: now_ms,
                is_key: false,
                value: ch.to_string(),
            });
        }
    }

    /// 特殊按键；不在 26 键表内的忽略（与 C# 一致）。
    pub fn feed_key(&mut self, key: &str, now_ms: i64) {
        if !MacroKeys::ALL.iter().any(|k| k.eq_ignore_ascii_case(key)) {
            return;
        }
        self.events.push(RecordedEvent {
            time_ms: now_ms,
            is_key: true,
            value: key.to_ascii_uppercase(),
        });
    }

    pub fn has_input(&self) -> bool {
        !self.events.is_empty()
    }

    fn clamp_gap(&self, ms: i64) -> u32 {
        let v = (ms as f64 / 10.0).round() as i64 * 10;
        (v.max(0) as u32).min(self.max_sleep_ms)
    }

    /// 停止录制，合成步骤列表；无任何输入时返回空（调用方据此放弃保存）。
    pub fn finish(&mut self, stop_ms: i64) -> Vec<MacroStep> {
        let mut steps: Vec<MacroStep> = Vec::new();
        if self.events.is_empty() {
            return steps;
        }
        let mut text_run = String::new();
        let mut last: Option<i64> = None;
        for ev in &self.events {
            if let Some(prev) = last
                && ev.time_ms - prev > self.gap_threshold_ms as i64
            {
                if !text_run.is_empty() {
                    steps.push(MacroStep::Text { text: std::mem::take(&mut text_run), key_delay_ms: 0 });
                }
                steps.push(MacroStep::Sleep { ms: self.clamp_gap(ev.time_ms - prev) });
            }
            if ev.is_key {
                if !text_run.is_empty() {
                    steps.push(MacroStep::Text { text: std::mem::take(&mut text_run), key_delay_ms: 0 });
                }
                steps.push(MacroStep::Key { key: ev.value.clone() });
            } else {
                text_run.push_str(&ev.value);
            }
            last = Some(ev.time_ms);
        }
        if !text_run.is_empty() {
            steps.push(MacroStep::Text { text: text_run, key_delay_ms: 0 });
        }
        // 停止前的尾随间隔同样记录。
        if let Some(t) = last
            && stop_ms - t > self.gap_threshold_ms as i64
        {
            steps.push(MacroStep::Sleep { ms: self.clamp_gap(stop_ms - t) });
        }
        steps
    }
}

// ---------------------------------------------------------------------------
// 回放状态机（C# `MacroRunner` 的逐帧版）
// ---------------------------------------------------------------------------

/// 回放输出目标：`send_text` 把最终字节交给终端；`capture_output`
/// 返回当前屏/回滚文本，供 Wait 步骤轮询。
pub trait MacroSink {
    fn send_text(&mut self, text: &str);
    fn capture_output(&self) -> String;
}

pub const WAIT_POLL_MS: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroRunState {
    Running,
    Completed,
    Cancelled,
}

/// 一次宏回放；`tick(now_ms, sink)` 由 UI 每帧推进（逻辑毫秒，不真实等待）。
pub struct MacroRun {
    pub name: String,
    steps: Vec<MacroStep>,
    index: usize,
    char_index: usize,
    next_at_ms: i64,
    wait_started_ms: Option<i64>,
    last_poll_ms: i64,
    cancelled: bool,
}

impl MacroRun {
    pub fn new(m: &Macro, now_ms: i64) -> Self {
        let mut run = Self {
            name: m.name.clone(),
            steps: m.steps.clone(),
            index: 0,
            char_index: 0,
            next_at_ms: now_ms,
            wait_started_ms: None,
            last_poll_ms: now_ms - WAIT_POLL_MS,
            cancelled: false,
        };
        if !run.steps.is_empty() {
            run.begin_step(now_ms);
        }
        run
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub fn state(&self) -> MacroRunState {
        if self.cancelled {
            MacroRunState::Cancelled
        } else if self.index >= self.steps.len() {
            MacroRunState::Completed
        } else {
            MacroRunState::Running
        }
    }

    fn begin_step(&mut self, now_ms: i64) {
        match &self.steps[self.index] {
            MacroStep::Text { key_delay_ms, .. } if *key_delay_ms > 0 => {
                self.char_index = 0;
                // 首字符立即发送，之后每个字符间隔 delay（C# 同序）。
                self.next_at_ms = now_ms;
            }
            MacroStep::Sleep { ms } if *ms > 0 => {
                self.next_at_ms = now_ms + *ms as i64;
            }
            MacroStep::Wait { pattern, .. } if !pattern.is_empty() => {
                self.wait_started_ms = Some(now_ms);
                // 置为 now-50，使首次 tick 立即轮询（C# 进入时先查一次）。
                self.last_poll_ms = now_ms - WAIT_POLL_MS;
            }
            _ => {}
        }
    }

    /// 推进当前步骤；返回 true 表示该步骤完成（调用方进入下一步）。
    fn step_done(&mut self, now_ms: i64, sink: &mut dyn MacroSink) -> bool {
        let step = self.steps[self.index].clone();
        match step {
            MacroStep::Text { text, key_delay_ms } => {
                if key_delay_ms == 0 || text.is_empty() {
                    if !text.is_empty() {
                        sink.send_text(&text);
                    }
                    return true;
                }
                let chars: Vec<char> = text.chars().collect();
                while now_ms >= self.next_at_ms && self.char_index < chars.len() {
                    sink.send_text(&chars[self.char_index].to_string());
                    self.char_index += 1;
                    // 与 C# 一致：每个字符后都等一拍，含最后一个。
                    self.next_at_ms = now_ms + i64::from(key_delay_ms);
                }
                self.char_index >= chars.len() && now_ms >= self.next_at_ms
            }
            MacroStep::Key { key } => {
                if let Some(seq) = MacroKeys::sequence(&key) {
                    sink.send_text(seq);
                }
                true
            }
            MacroStep::Sleep { .. } => now_ms >= self.next_at_ms,
            MacroStep::Wait { pattern, timeout_ms } => {
                if pattern.is_empty() {
                    return true;
                }
                let started = self.wait_started_ms.unwrap_or(now_ms);
                if now_ms - self.last_poll_ms >= WAIT_POLL_MS {
                    self.last_poll_ms = now_ms;
                    let output = sink.capture_output();
                    if output_matches(&output, &pattern) {
                        return true;
                    }
                    // 超时跳过，不阻塞后续步骤（C# 同语义）。
                    if now_ms - started >= i64::from(timeout_ms) {
                        return true;
                    }
                }
                false
            }
        }
    }

    pub fn tick(&mut self, now_ms: i64, sink: &mut dyn MacroSink) -> MacroRunState {
        if self.cancelled {
            return MacroRunState::Cancelled;
        }
        loop {
            if self.index >= self.steps.len() {
                return MacroRunState::Completed;
            }
            if self.step_done(now_ms, sink) {
                self.index += 1;
                if self.index < self.steps.len() {
                    self.begin_step(now_ms);
                }
            } else {
                return MacroRunState::Running;
            }
        }
    }
}

/// Wait 步骤的匹配语义（C# `OutputMatches`，偏离 11）：
/// 无通配符 → 整段子串包含（大小写不敏感，可跨行）；
/// 含 `*`/`?` → 按行匹配：非空段按序出现即命中。
pub fn output_matches(output: &str, pattern: &str) -> bool {
    if output.is_empty() || pattern.is_empty() {
        return false;
    }
    let pattern_l = pattern.to_lowercase();
    if !pattern_l.contains('*') && !pattern_l.contains('?') {
        return output.to_lowercase().contains(&pattern_l);
    }
    let segs: Vec<&str> = pattern_l
        .split(['*', '?'])
        .filter(|s| !s.is_empty())
        .collect();
    for line in output.split_inclusive('\n') {
        let line_l = line.to_lowercase();
        let mut pos = 0usize;
        let mut ok = true;
        for seg in &segs {
            match line_l[pos..].find(seg) {
                Some(i) => pos += i + seg.len(),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            return true;
        }
    }
    false
}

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
        assert_eq!(MacroKeys::sequence("Backspace"), Some("\u{7f}"));
        assert_eq!(MacroKeys::sequence("F1"), Some("\u{1b}OP"));
        assert_eq!(MacroKeys::sequence("F12"), Some("\u{1b}[24~"));
        assert_eq!(MacroKeys::sequence("PAGEUP"), Some("\u{1b}[5~"));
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

    #[test]
    fn unknown_key_is_ignored() {
        let mut r = MacroRecorder::default();
        r.feed_key("NOPE", 0);
        assert!(!r.has_input(), "未知键不记事件");
        r.feed_text("x", 5);
        assert!(r.has_input());
        assert!(!MacroRecorder::new(1000, 1200).has_input());
    }

    #[test]
    fn migration_is_idempotent() {
        use crate::config::AppConfig;
        let mut cfg: AppConfig =
            serde_json::from_str(r#"{"macros":[{"id":"a","name":"n","text":"ls","appendEnter":true}]}"#)
                .unwrap();
        migrate_legacy_macros(&mut cfg);
        migrate_legacy_macros(&mut cfg);
        assert_eq!(cfg.macros[0].steps.len(), 2, "二次迁移不得重复追加");
    }
}
