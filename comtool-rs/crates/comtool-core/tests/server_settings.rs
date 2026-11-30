//! M2-WP2 T1：`servers` 配置段显式建模 + 未知段/未知键保留。

use comtool_core::config::{
    AppConfig, FtpServerSettings, HttpServerSettings, TftpServerSettings,
};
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
    for key in ["ssh", "telnet", "nfs", "vnc", "cron", "iperf"] {
        assert!(
            cfg.servers.extra.contains_key(key),
            "missing servers.{key}"
        );
    }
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
