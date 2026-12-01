//! M2-WP3 T3：TCP 会话 key/TcpTarget/归一/去重规则（对齐 C# `TcpSessionRules` / `TcpTarget`）。

use comtool_core::config::{AppConfig, TcpSession};
use comtool_core::session::*;

#[test]
fn target_parse_table() {
    let p = |s: &str| TcpTarget::parse(s).map(|t| (t.host, t.port));
    assert_eq!(p("example.com"), Some(("example.com".into(), 80)));
    assert_eq!(p("example.com:"), Some(("example.com".into(), 80)));
    assert_eq!(p(" host: 80 "), Some(("host".into(), 80)));
    assert_eq!(p("host:0080"), Some(("host".into(), 80)));
    assert_eq!(p("HTTP://Host/"), Some(("Host".into(), 80)));
    assert_eq!(p("h：23"), Some(("h".into(), 23)), "全角冒号");
    assert_eq!(p("h:22:23"), None, "host 含冒号");
    assert_eq!(p(":80"), None);
    assert_eq!(p("h:0"), None);
    assert_eq!(p("h:65536"), None);
    assert_eq!(p("http://h/path"), None, "带路径");
    assert_eq!(p("ftp://h"), None, "非 http(s) 方案");
    assert_eq!(p("h/path"), None);
    assert_eq!(p("h:+80"), None, "拒绝符号");
    assert_eq!(TcpTarget::parse("H:81").unwrap().to_string(), "H:81");
}

fn tcp(protocol: &str, mode: &str, target: &str, port: i32) -> TcpSession {
    TcpSession {
        protocol: protocol.into(),
        mode: mode.into(),
        target: target.into(),
        port,
        ..Default::default()
    }
}

#[test]
fn keys_match_csharp_examples() {
    assert_eq!(
        tcp_key("tcp", "client", "example.com:2345", 2345),
        "tcp:client:example.com:2345"
    );
    assert_eq!(tcp_key("tcp", "server", "", 2345), "tcp:server:2345");
    assert_eq!(
        tcp_key("udp", "client", "example.com:9000", 2345),
        "udp:client:2345:example.com:9000"
    );
    assert_eq!(tcp_key("tcp", "server", "", 0), "", "端口非法 → 空 key");
    assert_eq!(tcp_key("tcp", "client", "bad host:1", 1), "");
}

#[test]
fn display_detail_rows() {
    let c = tcp("tcp", "client", "127.0.0.1:2345", 2345);
    assert_eq!(tcp_display_name(&c), "127.0.0.1:2345");
    assert_eq!(tcp_detail(&c), "TCP client");
    assert_eq!(tcp_row_title(&c), "127.0.0.1:2345 (TCP client)");
    let s = tcp("tcp", "server", "", 2345);
    assert_eq!(tcp_display_name(&s), "TCP server :2345");
    assert_eq!(
        tcp_row_title(&s),
        "TCP server :2345 (Listening on 0.0.0.0:2345)"
    );
    let u = tcp("udp", "client", "a:53", 2345);
    assert_eq!(tcp_detail(&u), "Local :2345 -> a:53");
    let u2 = tcp("udp", "server", "a:53", 2345);
    assert_eq!(tcp_display_name(&u2), "UDP server :2345");
}

#[test]
fn clean_rules() {
    let c = clean_tcp_session(&tcp("TCP", "CLIENT", "Example.COM", 9)).unwrap();
    assert_eq!(c.mode, "client");
    assert_eq!(c.target, "Example.COM:80");
    assert_eq!(c.port, 80, "客户端端口来自 target");
    assert_eq!(c.key, "tcp:client:example.com:80");
    let s = clean_tcp_session(&tcp("tcp", "server", "ignored:1", 2345)).unwrap();
    assert_eq!(s.target, "");
    assert_eq!(s.key, "tcp:server:2345");
    assert!(
        clean_tcp_session(&tcp("tcp", "server", "", 0)).is_none(),
        "服务端端口 0 在配置层无效"
    );
    let mut r = tcp("tcp", "client", "h:1", 1);
    r.auto_reconnect = true;
    assert!(clean_tcp_session(&r).unwrap().auto_reconnect);
    let mut srv = tcp("tcp", "server", "", 2345);
    srv.auto_reconnect = true;
    assert!(
        !clean_tcp_session(&srv).unwrap().auto_reconnect,
        "server 强制清标志"
    );
    assert!(
        !clean_tcp_session(&tcp("udp", "client", "h:53", 2345))
            .unwrap()
            .auto_reconnect
    );
    assert!((normalize_reconnect_interval(0.05) - 0.1).abs() < 1e-9);
    assert_eq!(normalize_reconnect_interval(99999.0), 3600.0);
    assert_eq!(normalize_reconnect_interval(f64::NAN), 1.0);
}

#[test]
fn upsert_and_udp_survives_load() {
    let mut cfg = AppConfig::default();
    assert!(
        upsert_tcp_session(&mut cfg, "tcp", "client", "127.0.0.1:2345", 1, true, 1.0).is_some()
    );
    assert_eq!(cfg.tcp_sessions[0].target, "127.0.0.1:2345");
    assert_eq!(cfg.tcp_sessions[0].port, 2345);
    assert!(cfg.tcp_sessions[0].auto_reconnect);
    assert!(upsert_tcp_session(&mut cfg, "tcp", "server", "", 2345, true, 0.05).is_some());
    assert_eq!(cfg.tcp_sessions[1].key, "tcp:server:2345");
    assert!(!cfg.tcp_sessions[1].auto_reconnect);
    assert!((cfg.tcp_sessions[1].auto_reconnect_interval - 0.1).abs() < 1e-9);
    assert!(upsert_tcp_session(&mut cfg, "tcp", "client", "bad host:1", 1, false, 1.0).is_none());
    assert!(upsert_tcp_session(&mut cfg, "udp", "client", "a:53", 0, false, 1.0).is_none());

    let dir = std::env::temp_dir().join(format!("comtool-wp3-tcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        r#"{"tcpSessions":[
      {"protocol":"udp","mode":"client","target":"a:53","port":2345},
      {"protocol":"tcp","mode":"client","target":"h:1","port":1}
    ]}"#,
    )
    .unwrap();
    let loaded = AppConfig::load(&path).unwrap();
    assert_eq!(loaded.tcp_sessions.len(), 2);
    assert_eq!(loaded.tcp_sessions[0].key, "udp:client:2345:a:53");
    assert_eq!(loaded.tcp_sessions[1].key, "tcp:client:h:1");
    assert!(remove_tcp_session(&mut cfg, "tcp:server:2345"));
    let _ = std::fs::remove_dir_all(&dir);
}
