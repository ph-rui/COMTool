use comtool_core::AppConfig;

fn app(tag: &str) -> (comtool_app::app::ComtoolApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-mon-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        r#"{"sshSessions":[{"key":"u@h:22","host":"h","user":"u","monitor":false,"custom":7}]}"#,
    )
    .unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().unwrap();
    (comtool_app::app::ComtoolApp::new(cfg, fonts, path.clone()), path)
}

#[test]
fn monitor_toggle_persists_and_preserves_extra() {
    let (mut app, path) = app("persist");
    app.set_session_monitor("u@h:22", true);
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["sshSessions"][0]["monitor"], true);
    assert_eq!(raw["sshSessions"][0]["custom"], 7);
}

#[test]
fn cpu_history_keeps_last_28_samples() {
    let mut state = comtool_app::monitor_ui::MonitorUiState::new();
    for i in 0..40 {
        state.push_cpu(Some(i as f64));
    }
    assert_eq!(state.cpu_history.len(), 28);
    assert_eq!(state.cpu_history.front().copied(), Some(12.0));
    assert_eq!(state.cpu_history.back().copied(), Some(39.0));
}

#[test]
fn monitor_target_matches_only_active_tab() {
    use comtool_app::monitor_ui::monitor_target_matches;
    assert!(monitor_target_matches(7, Some(7)));
    assert!(!monitor_target_matches(7, Some(8)), "切走后旧句柄必须停");
    assert!(!monitor_target_matches(7, None));
}

#[test]
fn formatted_uses_remote_monitor_options() {
    let mut state = comtool_app::monitor_ui::MonitorUiState::new();
    state.snapshot = Some(comtool_conn::remote_monitor::MonitorSnapshot {
        host: Some("box".into()),
        cpu_percent: Some(10.0),
        ram: None,
        net_up_mbps: None,
        net_down_mbps: None,
        uptime: None,
        partitions: None,
    });
    let cfg = comtool_core::RemoteMonitorConfig {
        show_cpu: false,
        ..Default::default()
    };
    assert_eq!(state.formatted(&cfg), "box");
}

use std::time::{Duration, UNIX_EPOCH};

#[test]
fn default_file_name_is_utc_compact() {
    // 2026-12-02 03:04:05 UTC
    let t = UNIX_EPOCH + Duration::from_secs(1_796_180_645);
    assert_eq!(
        comtool_app::monitor_ui::default_monitor_file_name(t),
        "remote-monitor-20261202-030405.txt"
    );
}

#[test]
fn save_text_creates_utf8_file() {
    let dir = std::env::temp_dir().join(format!("comtool-mon-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.txt");
    comtool_app::monitor_ui::save_monitor_text(&path, "↑1.00Mb/s").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "↑1.00Mb/s");
}
