//! M2-WP3 T1：`telnetSessions` / `tcpSessions` 显式建模。
//!
//! 断言：与 C# 一致的默认值、缺键补默认、未知键（含 UDP 会话）读写不丢。

use comtool_core::config::{AppConfig, TcpSession, TelnetSession};

#[test]
fn defaults_match_csharp() {
    let t = TcpSession::default();
    assert_eq!(
        (t.protocol.as_str(), t.mode.as_str(), t.port),
        ("tcp", "client", 2345)
    );
    assert!(!t.auto_reconnect);
    assert_eq!(t.auto_reconnect_interval, 1.0);
    let n = TelnetSession::default();
    assert_eq!((n.transport.as_str(), n.port), ("telnet", 23));
    assert_eq!(
        (n.host.as_str(), n.user.as_str(), n.alias.as_str()),
        ("", "", "")
    );
}

#[test]
fn missing_keys_take_defaults() {
    let c: AppConfig =
        serde_json::from_str(r#"{"tcpSessions":[{}],"telnetSessions":[{}]}"#).unwrap();
    assert_eq!(c.tcp_sessions[0].port, 2345);
    assert_eq!(c.tcp_sessions[0].protocol, "tcp");
    assert_eq!(c.telnet_sessions[0].port, 23);
    assert_eq!(c.telnet_sessions[0].transport, "telnet");
}

#[test]
fn unknown_keys_survive_save() {
    let dir = std::env::temp_dir().join(format!("comtool-wp3-netcfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        r#"{
      "version": 3, "customTop": 7,
      "tcpSessions": [{ "protocol": "udp", "key": "udp:client:2345:a:53",
                        "mode": "client", "target": "a:53", "port": 2345,
                        "futureField": {"x": 1} }],
      "telnetSessions": [{ "transport": "telnet", "key": "telnet:@h:2323",
                           "host": "h", "port": 2323, "passwd_enc": "",
                           "extraX": true }]
    }"#,
    )
    .unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    assert_eq!(
        cfg.tcp_sessions[0].extra["futureField"],
        serde_json::json!({"x": 1})
    );
    assert_eq!(
        cfg.telnet_sessions[0].extra["extraX"],
        serde_json::json!(true)
    );
    assert_eq!(cfg.telnet_sessions[0].port, 2323);
    assert!(!cfg.extra.contains_key("telnetSessions"), "已显式建模");
    cfg.save(&path).unwrap();
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["customTop"], 7);
    assert_eq!(
        raw["tcpSessions"][0]["futureField"],
        serde_json::json!({"x": 1})
    );
    assert_eq!(
        raw["tcpSessions"][0]["auto_reconnect"], false,
        "缺省键补默认值"
    );
    assert_eq!(raw["telnetSessions"][0]["extraX"], true);
    assert_eq!(raw["telnetSessions"][0]["port"], 2323);
    let _ = std::fs::remove_dir_all(&dir);
}
