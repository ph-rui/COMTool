//! `.mxtmacros` 导入导出（M4-WP4 Task 3）。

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
    assert_eq!(parsed.macros[0].name, "deploy");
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
    assert_eq!(
        parsed.macros[0].steps,
        vec![MacroStep::Text { text: "a".into(), key_delay_ms: 0 }]
    );
    assert!(parsed.warnings.iter().any(|w| w.contains("Duplicate macro")));
}

#[test]
fn sleep_accepts_plain_and_equal_forms() {
    for payload in ["SLEEPEQUAL900", "SLEEP900"] {
        let parsed = parse_macros(&format!("[Macros]\nm=0:0:0:{payload}|\n"));
        assert_eq!(parsed.macros[0].steps, vec![MacroStep::Sleep { ms: 900 }]);
    }
}

#[test]
fn unknown_hotkey_code_is_warned_and_dropped() {
    let text = "[Macros]\nm=12:0:0:x|\n[MacrosHotkeys]\nm=7\n";
    let parsed = parse_macros(text);
    assert_eq!(parsed.macros.len(), 1);
    assert_eq!(parsed.macros[0].hotkey, None);
    assert!(parsed.warnings.iter().any(|w| w.contains("unknown hotkey code 7")));
}

#[test]
fn text_payload_may_contain_colons_and_unknown_section_ignored() {
    let text = "[Other]\njunk=1:2:3:4|\n[Macros]\nm=12:5:0:a:b:c|\n";
    let parsed = parse_macros(text);
    assert_eq!(parsed.macros.len(), 1);
    assert_eq!(
        parsed.macros[0].steps,
        vec![MacroStep::Text { text: "a:b:c".into(), key_delay_ms: 5 }]
    );
    assert!(parsed.warnings.is_empty());
}

#[test]
fn export_escapes_newlines_in_names() {
    let mut m = Macro { id: "a".into(), name: "a\nb".into(), ..Default::default() };
    m.steps = vec![MacroStep::Sleep { ms: 1 }];
    let text = export_macros(&[m]);
    assert!(text.starts_with("[Macros]\na b=0:0:0:SLEEPEQUAL1|"));
}
