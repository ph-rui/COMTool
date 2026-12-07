//! T2：配置模型 roundtrip 测试（fixture = 用户真实 config.json 脱敏副本）

use std::path::Path;

use comtool_core::config::{AppConfig, ConfigError};
use comtool_core::cred::{CredError, decrypt_password};

fn fixture_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config-sample.json")
}

#[test]
fn load_fixture_fields() {
    let cfg = AppConfig::load(&fixture_path()).unwrap();
    assert_eq!(cfg.version, 3);
    assert_eq!(cfg.skin, "light");
    assert_eq!(cfg.locale, "en");
    assert_eq!(cfg.encoding, "UTF-8");
    assert_eq!(cfg.conn_id, "serial");
    assert_eq!(cfg.serial_sessions.len(), 9);
    assert_eq!(cfg.serial_sessions[0].port, "COM99");
    assert_eq!(cfg.serial_sessions[0].serial.baudrate, 115200);
    assert_eq!(cfg.serial_sessions[0].serial.bytesize, 8);
    assert_eq!(cfg.serial_sessions[0].serial.parity, "None");
    assert_eq!(cfg.serial_sessions[0].serial.stopbits, "1");
    assert_eq!(cfg.serial_sessions[0].serial.flowcontrol, "None");
    assert!(!cfg.serial_sessions[0].serial.rts);
    assert!(!cfg.serial_sessions[0].serial.dtr);
    assert_eq!(cfg.ssh_sessions.len(), 1);
    assert_eq!(cfg.ssh_sessions[0].host, "172.16.66.48");
    assert_eq!(cfg.ssh_sessions[0].port, 22);
    assert_eq!(cfg.ssh_sessions[0].user, "zlgmcu");
    assert!(cfg.ssh_sessions[0].monitor);
    assert_eq!(cfg.servers.http.port, 80);
    assert_eq!(cfg.servers.tftp.port, 69);
    assert_eq!(cfg.servers.ftp.port, 21);
    // C# `SessionSidebarConfig`：fixture 为收缩态、360px。
    assert!(!cfg.session_sidebar.visible);
    assert_eq!(cfg.session_sidebar.width, 360);
    // C# `WindowConfig`：fixture 为 1024×716、最大化。
    assert_eq!(cfg.window.width, 1024);
    assert_eq!(cfg.window.height, 716);
    assert!(cfg.window.maximized);
}

#[test]
fn unknown_top_level_fields_preserved() {
    let cfg = AppConfig::load(&fixture_path()).unwrap();
    for key in [
        "skipVersion",
        "pluginsInfo",
        "activeItem",
        "currItem",
        "serialSessionsMigrated",
        "sshSessionsMigrated",
        "items",
        "recentSessions",
    ] {
        assert!(cfg.extra.contains_key(key), "missing unknown field: {key}");
    }
    // M2-WP3 T1：这两个键已显式建模，不再留在 extra。
    // M4-WP1 T1：remoteMonitor 已建模。
    // M4-WP3 T1：terminal 已建模。
    // M4-WP4 T1：macros 已建模。
    for key in [
        "telnetSessions",
        "tcpSessions",
        "networkScan",
        "portScan",
        "remoteMonitor",
        "terminal",
        "macros",
        "sessionSidebar",
        "window",
    ] {
        assert!(!cfg.extra.contains_key(key), "已显式建模: {key}");
    }
}

#[test]
fn roundtrip_stable() {
    let cfg = AppConfig::load(&fixture_path()).unwrap();
    let mut path = std::env::temp_dir();
    path.push("comtool-rust-cfg-roundtrip.json");
    cfg.save(&path).unwrap();
    let cfg2 = AppConfig::load(&path).unwrap();
    assert_eq!(&cfg, &cfg2);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn saved_file_keeps_unknown_fields() {
    let cfg = AppConfig::load(&fixture_path()).unwrap();
    let mut path = std::env::temp_dir();
    path.push("comtool-rust-cfg-extra.json");
    cfg.save(&path).unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.contains("\"networkScan\""), "networkScan lost on save");
    assert!(
        raw.contains("\"remoteMonitor\""),
        "remoteMonitor lost on save"
    );
    assert!(
        raw.contains("\"recentSessions\""),
        "recentSessions lost on save"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn minimal_config_defaults() {
    let mut path = std::env::temp_dir();
    path.push("comtool-rust-cfg-min.json");
    std::fs::write(&path, "{}").unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    assert_eq!(cfg.version, 3);
    assert_eq!(cfg.skin, "light");
    assert_eq!(cfg.encoding, "UTF-8");
    assert_eq!(cfg.conn_id, "serial");
    assert!(cfg.serial_sessions.is_empty());
    assert!(cfg.ssh_sessions.is_empty());
    assert!(cfg.session_sidebar.visible);
    assert_eq!(cfg.session_sidebar.width, 260);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn corrupt_file_is_err() {
    let mut path = std::env::temp_dir();
    path.push("comtool-rust-cfg-bad.json");
    std::fs::write(&path, "{not json").unwrap();
    let e = AppConfig::load(&path).unwrap_err();
    assert!(matches!(e, ConfigError::Json(_)));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn empty_password_ok() {
    assert_eq!(decrypt_password("").unwrap(), "");
}

#[test]
fn garbage_password_err() {
    // 非法 base64 / 非法 DPAPI blob 都必须返回 Err，不得 panic
    assert!(matches!(
        decrypt_password("!!!!").unwrap_err(),
        CredError::Base64(_)
    ));
    assert!(decrypt_password("QVRFU1RfRFBBUElfQkxPQg==").is_err());
}

#[test]
fn remote_monitor_defaults_and_unknown_keys() {
    let cfg: AppConfig = serde_json::from_str(
        r#"{"remoteMonitor":{"show_cpu":false,"future":1}}"#,
    )
    .unwrap();
    assert!(!cfg.remote_monitor.show_cpu);
    assert!(cfg.remote_monitor.show_host);
    assert!(cfg.remote_monitor.show_net_down);
    assert_eq!(cfg.remote_monitor.extra["future"], 1);

    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains(r#""show_host":true"#));
    assert!(text.contains(r#""future":1"#));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
}

#[test]
fn missing_remote_monitor_uses_csharp_defaults() {
    let cfg: AppConfig = serde_json::from_str("{}").unwrap();
    assert!(cfg.remote_monitor.show_host);
    assert!(cfg.remote_monitor.show_partitions);
    assert!(cfg.remote_monitor.extra.is_empty());
}

#[test]
fn terminal_syntax_highlight_defaults_and_unknown_keys() {
    // fontSize/fontFamily/fontSizeRevision/implicit* 均已建模；未知键经 extra 保留。
    let cfg: AppConfig = serde_json::from_str(
        r#"{"terminal":{"fontSize":14.5,"syntaxHighlight":"cisco","implicitCrInLf":true,"futureKey":1}}"#,
    )
    .unwrap();
    assert_eq!(cfg.terminal.syntax_highlight, "cisco");
    assert!((cfg.terminal.font_size - 14.5).abs() < 1e-9);
    assert!(cfg.terminal.implicit_cr_in_lf);
    assert!(!cfg.terminal.implicit_lf_in_cr);
    assert_eq!(cfg.terminal.extra["futureKey"], 1);

    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains(r#""syntaxHighlight":"cisco""#));
    assert!(text.contains(r#""fontSize":14.5"#));
    assert!(text.contains(r#""implicitCrInLf":true"#));
    assert!(text.contains(r#""implicitLfInCr":false"#));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
}

#[test]
fn missing_terminal_uses_default_scheme() {
    let cfg: AppConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.terminal.syntax_highlight, "default");
    assert!(cfg.terminal.extra.is_empty());
}
