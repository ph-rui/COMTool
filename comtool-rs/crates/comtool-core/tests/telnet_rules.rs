//! M2-WP3 T2：Telnet 会话 key/显示/归一/去重规则（对齐 C# `TelnetSessionRules` / `TelnetSessionStore`）。

use comtool_core::config::{AppConfig, TelnetSession};
use comtool_core::session::*;

#[test]
fn key_and_port_normalization() {
    assert_eq!(
        telnet_key("Example.COM ", 0, " root "),
        "telnet:root@example.com:23"
    );
    assert_eq!(telnet_key("h", 70000, ""), "telnet:@h:23");
    assert_eq!(telnet_key("h", 65535, "u"), "telnet:u@h:65535");
}

fn sess(host: &str, port: i32, user: &str, alias: &str) -> TelnetSession {
    TelnetSession {
        host: host.into(),
        port,
        user: user.into(),
        alias: alias.into(),
        ..Default::default()
    }
}

#[test]
fn display_detail_title() {
    let s = sess("192.168.1.12", 23, "root", "lab");
    assert_eq!(telnet_display_name(&s), "lab");
    assert_eq!(telnet_detail(&s), "root@192.168.1.12:23");
    assert_eq!(telnet_row_title(&s), "lab (root@192.168.1.12:23)");
    let s2 = sess("192.168.1.12", 23, "", "");
    assert_eq!(telnet_detail(&s2), "192.168.1.12:23");
    let s3 = TelnetSession {
        alias: "root@h:23".into(),
        ..sess("h", 23, "root", "")
    };
    assert_eq!(
        telnet_row_title(&s3),
        "root@h:23",
        "name==detail 时只出 name"
    );
}

#[test]
fn clean_drops_empty_host_and_lowercases_key_only() {
    let raw = TelnetSession {
        key: String::new(),
        host: " Example.COM ".into(),
        port: 0,
        user: " u ".into(),
        ..Default::default()
    };
    let c = clean_telnet_session(&raw).unwrap();
    assert_eq!(c.transport, "telnet");
    assert_eq!(c.host, "Example.COM", "显示保留原大小写");
    assert_eq!(c.key, "telnet:u@example.com:23");
    assert!(clean_telnet_session(&sess("  ", 23, "", "")).is_none());
}

#[test]
fn load_dedupes_keeping_first_position() {
    let dir = std::env::temp_dir().join(format!("comtool-wp3-telnet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        r#"{"telnetSessions":[
      {"host":"h","port":23,"user":"u","alias":"first"},
      {"host":"z","port":23,"user":"u","alias":"other"},
      {"host":"H","port":23,"user":"u","alias":"last"}
    ]}"#,
    )
    .unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    assert_eq!(cfg.telnet_sessions.len(), 2);
    assert_eq!(
        cfg.telnet_sessions[0].alias, "last",
        "同 key 末次值、首次位置"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn upsert_keeps_password_when_none() {
    let mut cfg = AppConfig::default();
    let i = upsert_telnet_session(&mut cfg, "h", 23, "u", "a", Some("enc1")).unwrap();
    assert_eq!(i, 0);
    assert_eq!(cfg.telnet_sessions[0].key, "telnet:u@h:23");
    upsert_telnet_session(&mut cfg, "h", 23, "u", "b", None).unwrap();
    assert_eq!(cfg.telnet_sessions.len(), 1);
    assert_eq!(cfg.telnet_sessions[0].passwd_enc, "enc1");
    assert_eq!(cfg.telnet_sessions[0].alias, "b");
    upsert_telnet_session(&mut cfg, "h", 23, "u", "b", Some("")).unwrap();
    assert_eq!(cfg.telnet_sessions[0].passwd_enc, "", "Some(\"\") 清空");
    cfg.telnet_sessions[0]
        .extra
        .insert("k".into(), serde_json::json!(1));
    upsert_telnet_session(&mut cfg, "h", 23, "u", "c", None).unwrap();
    assert_eq!(cfg.telnet_sessions[0].extra["k"], 1, "upsert 保留未知键");
    assert!(upsert_telnet_session(&mut cfg, "  ", 23, "u", "", None).is_none());
    assert!(remove_telnet_session(&mut cfg, "telnet:u@h:23"));
    assert!(!remove_telnet_session(&mut cfg, "telnet:u@h:23"));
}
