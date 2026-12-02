//! M3-WP6 T6：`networkScan` / `portScan` 显式建模、默认值与未知键保留。

use comtool_core::config::AppConfig;

#[test]
fn scan_settings_defaults_and_roundtrip() {
    let cfg = AppConfig::default();
    assert_eq!(cfg.network_scan.octet1, "192");
    assert_eq!(cfg.network_scan.octet2, "168");
    assert_eq!(cfg.network_scan.octet3, "1");
    assert_eq!(cfg.network_scan.from, "1");
    assert_eq!(cfg.network_scan.to, "254");
    assert_eq!(cfg.port_scan.ip, "127.0.0.1");
    assert_eq!(cfg.port_scan.from, "1");
    assert_eq!(cfg.port_scan.to, "65535");

    let json = serde_json::to_string(&cfg).unwrap();
    assert!(json.contains("\"networkScan\""));
    assert!(json.contains("\"portScan\""));
    let back: AppConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(back, cfg);
}

#[test]
fn scan_settings_preserve_unknown_keys_and_other_sections() {
    let raw = r#"{"version":3,"networkScan":{"octet1":"10","octet2":"1","octet3":"2","from":"3","to":"9","extraKey":"x"},"portScan":{"ip":"10.1.2.3","from":"1","to":"2"},"customTop":true}"#;
    let mut cfg: AppConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.network_scan.from, "3");
    cfg.network_scan.to = "20".into();
    let out = serde_json::to_string(&cfg).unwrap();
    assert!(out.contains("\"extraKey\":\"x\""));
    assert!(out.contains("\"customTop\":true"));
    assert!(out.contains("\"to\":\"20\""));
    assert!(out.contains("\"networkScan\""));
}

#[test]
fn loads_csharp_four_space_file_and_keeps_leading_zeros() {
    let dir = std::env::temp_dir().join(format!("comtool-scan-cfg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let raw = r#"{
    "version": 3,
    "networkScan": {
        "octet1": "010",
        "octet2": "020",
        "octet3": "030",
        "from": "001",
        "to": "002"
    },
    "portScan": {
        "ip": "10.0.0.1",
        "from": "1",
        "to": "1024"
    },
    "servers": {
        "http": { "port": 8080 }
    }
}"#;
    std::fs::write(&path, raw).unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    assert_eq!(cfg.network_scan.octet1, "010");
    assert_eq!(cfg.network_scan.from, "001");
    assert_eq!(cfg.port_scan.to, "1024");
    cfg.save(&path).unwrap();
    let reloaded = AppConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);
    let _ = std::fs::remove_dir_all(&dir);
}
