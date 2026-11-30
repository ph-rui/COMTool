//! 真实 config.json 往返不丢字段验证（opt-in）。
//!
//! 通过环境变量 COMTOOL_REAL_CONFIG 指向一份真实 C# 版 config.json
//! （如 VM 的 %APPDATA%\COMTool-Avalonia\config.json）；未设置时跳过。
//! 验收项：Rust 版读写后 C# 版读回不丢字段。

use comtool_core::AppConfig;

/// expected 的所有键值必须原样出现在 actual 中（actual 允许多出默认值补齐的键）。
fn no_loss(expected: &serde_json::Value, actual: &serde_json::Value, path: &str) -> Vec<String> {
    let mut errs = vec![];
    match (expected, actual) {
        (serde_json::Value::Object(e), serde_json::Value::Object(a)) => {
            for (k, v) in e {
                match a.get(k) {
                    Some(av) => errs.extend(no_loss(v, av, &format!("{path}.{k}"))),
                    None => errs.push(format!("{path}: 键 {k} 往返后丢失")),
                }
            }
        }
        (serde_json::Value::Array(e), serde_json::Value::Array(a)) => {
            if e.len() != a.len() {
                errs.push(format!("{path}: 数组长度 {} -> {}", e.len(), a.len()));
            }
            for (i, (ev, av)) in e.iter().zip(a.iter()).enumerate() {
                errs.extend(no_loss(ev, av, &format!("{path}[{i}]")));
            }
        }
        (e, a) => {
            if e != a {
                errs.push(format!("{path}: {} != {}", e, a));
            }
        }
    }
    errs
}

#[test]
fn real_config_roundtrip_no_field_loss() {
    let path = match std::env::var("COMTOOL_REAL_CONFIG") {
        Ok(p) => p,
        Err(_) => {
            eprintln!("skipped: COMTOOL_REAL_CONFIG not set");
            return;
        }
    };
    let raw = std::fs::read_to_string(&path).expect("读取真实 config");
    let before: serde_json::Value = serde_json::from_str(&raw).expect("解析真实 config");
    let cfg: AppConfig = serde_json::from_str(&raw).expect("AppConfig 解析");
    let after_str = serde_json::to_string(&cfg).expect("序列化 AppConfig");
    let after: serde_json::Value = serde_json::from_str(&after_str).expect("解析序列化结果");
    let errs = no_loss(&before, &after, "$");
    assert!(
        errs.is_empty(),
        "字段丢失或值改变（{} 处）:\n{}",
        errs.len(),
        errs.join("\n")
    );
}
