//! `macros` 配置模型与旧格式迁移（M4-WP4 Task 1）。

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

#[test]
fn load_migrates_and_save_keeps_both_shapes() {
    let dir = std::env::temp_dir().join(format!("comtool-macros-interop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        r#"{"version":3,"skin":"light","macros":[
            {"id":"a","name":"legacy","text":"ls -l","appendEnter":true,"future":7},
            {"id":"b","name":"stepped","text":"","appendEnter":false,
             "steps":[{"kind":"text","text":"make","keyDelayMs":0},
                      {"kind":"key","key":"RETURN"},
                      {"kind":"sleep","ms":1200},
                      {"kind":"wait","pattern":"done*","timeoutMs":5000}]}
        ],"unknownKey":1}"#,
    )
    .unwrap();

    let cfg = AppConfig::load(&path).unwrap();
    assert_eq!(cfg.macros[0].steps.len(), 2, "load 时迁移旧宏");
    assert_eq!(cfg.macros[1].steps.len(), 4, "已有 steps 不迁移");

    // 互通产物（若指定了 MACROS_INTEROP_OUT 就拷一份给 VM 用 C# 验证）。
    if let Ok(out) = std::env::var("MACROS_INTEROP_OUT") {
        cfg.save(std::path::Path::new(&out)).unwrap();
    }
    cfg.save(&path).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#""steps""#), "写回含 steps");
    assert!(text.contains(r#""appendEnter": true"#), "写回保留旧字段");
    assert!(text.contains(r#""future": 7"#), "写回保留未知键");
    assert!(text.contains(r#""unknownKey": 1"#));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(back, cfg, "save→load 往返一致");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_macros_key_defaults_to_empty() {
    let cfg: AppConfig = serde_json::from_str(r#"{"skin":"dark"}"#).unwrap();
    assert!(cfg.macros.is_empty());
}

#[test]
fn macro_step_dto_defaults_match_csharp() {
    let dto = MacroStepDto::default();
    assert_eq!(dto.kind, "text");
    assert_eq!(dto.timeout_ms, 30_000);
    assert!(dto.text.is_none());
    assert!(dto.key.is_none());
    assert_eq!(dto.key_delay_ms, 0);
    assert_eq!(dto.ms, 0);
    let cfg = MacroConfig::default();
    assert!(cfg.append_enter);
    assert_eq!(cfg.id, "");
}
