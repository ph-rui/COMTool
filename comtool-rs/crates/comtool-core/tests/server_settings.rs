//! M2-WP2 T1：`servers` 配置段显式建模 + 未知段/未知键保留。

use comtool_core::config::{AppConfig, FtpServerSettings, HttpServerSettings, TftpServerSettings};
use std::path::Path;

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config-sample.json")
}

#[test]
fn defaults_match_csharp() {
    let h = HttpServerSettings::default();
    assert_eq!(h.port, 80);
    assert_eq!(h.root_directory, "");
    assert!(h.allow_directory_listing);
    assert!(h.enable_runtime_limit);
    assert_eq!(h.runtime_seconds, 3600);

    let t = TftpServerSettings::default();
    assert_eq!(t.port, 69);
    assert!(t.show_download_info);
    assert!(t.show_upload_info);
    assert!(t.enable_runtime_limit);
    assert_eq!(t.runtime_seconds, 3600);

    let f = FtpServerSettings::default();
    assert_eq!(f.port, 21);
    assert_eq!(f.username, "");
    assert_eq!(f.password, "");
    assert!(f.allow_anonymous);
    assert!(!f.use_utf8);
    assert!(f.prompt_on_connect);
    assert!(f.enable_runtime_limit);
    assert_eq!(f.runtime_seconds, 3600);

    let s = comtool_core::config::SshServerSettings::default();
    assert_eq!(s.port, 22);
    assert_eq!(s.root_directory, "");
    assert!(s.enable_runtime_limit);
    assert_eq!(s.runtime_seconds, 3600);

    let t = comtool_core::config::TelnetServerSettings::default();
    assert_eq!(t.port, 23);
    assert_eq!(t.password, "");
    assert!(t.prompt_on_connect);
    assert!(t.enable_runtime_limit);
    assert_eq!(t.runtime_seconds, 3600);

    let n = comtool_core::config::NfsServerSettings::default();
    assert_eq!(n.port, 2049);
    assert_eq!(n.root_directory, "");
    assert!(n.enable_runtime_limit);
    assert_eq!(n.runtime_seconds, 3600);

    let v = comtool_core::config::VncServerSettings::default();
    assert_eq!(v.port, 5900);
    assert_eq!(v.password, "");
    assert_eq!(v.http_port, 5800);
    assert!(v.enable_runtime_limit);
    assert_eq!(v.runtime_seconds, 3600);

    let c = comtool_core::config::CronServerSettings::default();
    assert_eq!(c.cron_expression, "*/5 * * * *");
    assert_eq!(c.command, "");
    assert!(!c.start_with_app);
    assert!(c.enable_runtime_limit);
    assert_eq!(c.runtime_seconds, 3600);

    let i = comtool_core::config::IperfServerSettings::default();
    assert_eq!(i.port, 5201);
    assert!(i.enable_runtime_limit);
    assert_eq!(i.runtime_seconds, 3600);
}

#[test]
fn fixture_servers_are_typed() {
    let cfg = AppConfig::load(&fixture()).unwrap();
    assert_eq!(cfg.servers.http.port, 80);
    assert!(cfg.servers.http.allow_directory_listing);
    assert_eq!(cfg.servers.http.runtime_seconds, 3600);
    assert_eq!(cfg.servers.tftp.port, 69);
    assert!(cfg.servers.tftp.show_download_info);
    assert_eq!(cfg.servers.ftp.port, 21);
    assert!(cfg.servers.ftp.allow_anonymous);
    assert_eq!(cfg.servers.ssh.port, 22);
    assert_eq!(cfg.servers.ssh.root_directory, "");
    assert_eq!(cfg.servers.telnet.port, 23);
    assert_eq!(cfg.servers.nfs.port, 2049);
    assert_eq!(cfg.servers.vnc.http_port, 5800);
    assert_eq!(cfg.servers.cron.cron_expression, "*/5 * * * *");
    assert_eq!(cfg.servers.iperf.port, 5201);
    assert!(cfg.servers.extra.is_empty(), "fixture 不应残留未知段");
}

#[test]
fn nfs_vnc_cron_iperf_typed_and_unknown_section_kept() {
    let raw = r#"{
      "servers": {
        "nfs": {"port": 2049, "rootDirectory": "D:/nfs"},
        "vnc": {"port": 5901, "httpPort": 5801, "password": "p"},
        "cron": {"cronExpression": "0 3 * * *", "command": "echo hi", "startWithApp": true},
        "iperf": {"port": 5202},
        "future": {"port": 9999}
      }
    }"#;
    let cfg: AppConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.servers.nfs.root_directory, "D:/nfs");
    assert_eq!(cfg.servers.vnc.http_port, 5801);
    assert_eq!(cfg.servers.vnc.password, "p");
    assert_eq!(cfg.servers.cron.cron_expression, "0 3 * * *");
    assert_eq!(cfg.servers.cron.command, "echo hi");
    assert!(cfg.servers.cron.start_with_app);
    assert_eq!(cfg.servers.iperf.port, 5202);
    assert!(cfg.servers.extra.contains_key("future"));

    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains("\"cronExpression\":\"0 3 * * *\""));
    assert!(text.contains("future"));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
}

#[test]
fn ssh_telnet_typed_and_keep_unknown_keys() {
    let raw = r#"{
      "servers": {
        "ssh": {"port": 2222, "rootDirectory": "D:/share", "extraSsh": 1},
        "telnet": {"port": 2323, "password": "p", "promptOnConnect": false},
        "nfs": {"port": 2049}
      }
    }"#;
    let cfg: AppConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.servers.ssh.port, 2222);
    assert_eq!(cfg.servers.ssh.root_directory, "D:/share");
    assert!(cfg.servers.ssh.extra.contains_key("extraSsh"));
    assert_eq!(cfg.servers.telnet.port, 2323);
    assert_eq!(cfg.servers.telnet.password, "p");
    assert!(!cfg.servers.telnet.prompt_on_connect);
    assert_eq!(cfg.servers.nfs.port, 2049);

    let text = serde_json::to_string(&cfg).unwrap();
    assert!(text.contains("\"rootDirectory\":\"D:/share\""));
    assert!(text.contains("extraSsh"));
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
}

#[test]
fn servers_roundtrip_keeps_unknown_inner_and_sibling() {
    let raw = r#"{
      "servers": {
        "http": {"port": 8080, "customInner": {"a": 1}},
        "tftp": {"showDownloadInfo": false},
        "ftp": {},
        "customServer": {"port": 9999}
      }
    }"#;
    let cfg: AppConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.servers.http.port, 8080);
    assert!(cfg.servers.http.allow_directory_listing); // 缺省取 C# 默认
    assert_eq!(cfg.servers.http.runtime_seconds, 3600);
    assert!(!cfg.servers.tftp.show_download_info);
    assert!(cfg.servers.http.extra.contains_key("customInner"));
    assert!(cfg.servers.extra.contains_key("customServer"));

    let text = serde_json::to_string(&cfg).unwrap();
    let back: AppConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(cfg, back);
    assert!(text.contains("customInner"));
    assert!(text.contains("customServer"));
    assert!(text.contains("\"allowDirectoryListing\":true"));
}

#[test]
fn real_fixture_roundtrip_is_stable() {
    let cfg = AppConfig::load(&fixture()).unwrap();
    let mut p = std::env::temp_dir();
    p.push("comtool-rust-servers-roundtrip.json");
    cfg.save(&p).unwrap();
    let back = AppConfig::load(&p).unwrap();
    assert_eq!(cfg, back);
    let _ = std::fs::remove_file(&p);
}
