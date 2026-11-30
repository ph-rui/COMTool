//! M2-WP2 T6：服务器宿主状态机（启动/停止/根目录/日志）。

use comtool_app::servers_ui::{ServerKind, ServerManager};
use comtool_core::config::AppConfig;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "comtool-servers-it-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn http_config(root: &Path) -> AppConfig {
    let mut cfg = AppConfig::default();
    cfg.servers.http.port = 0;
    cfg.servers.http.root_directory = root.to_string_lossy().into_owned();
    cfg
}

#[test]
fn start_http_port_zero_reports_running() {
    let dir = TempDir::new();
    let cfg = http_config(dir.path());
    let mut manager = ServerManager::new();

    assert!(manager.start(ServerKind::Http, &cfg));
    assert!(manager.row(ServerKind::Http).running);
    manager.pump_logs();
    assert!(
        manager
            .row(ServerKind::Http)
            .lines
            .iter()
            .any(|line| line.ends_with("HTTP server started")),
        "{:?}",
        manager.row(ServerKind::Http).lines
    );

    manager.stop_all();
    assert!(!manager.any_running());
}

#[test]
fn missing_root_is_logged_and_not_started() {
    let dir = TempDir::new();
    let missing = dir.path().join("does-not-exist");
    let cfg = http_config(&missing);
    let mut manager = ServerManager::new();

    assert!(!manager.start(ServerKind::Http, &cfg));
    assert!(!manager.row(ServerKind::Http).running);
    let line = manager.row(ServerKind::Http).lines.front().unwrap();
    assert!(line.contains("根目录不存在："), "{line}");
}

#[test]
fn stop_writes_stopped_line() {
    let dir = TempDir::new();
    let cfg = http_config(dir.path());
    let mut manager = ServerManager::new();

    assert!(manager.start(ServerKind::Http, &cfg));
    manager.stop(ServerKind::Http);
    manager.pump_logs();
    assert!(!manager.row(ServerKind::Http).running);
    assert!(
        manager
            .row(ServerKind::Http)
            .lines
            .iter()
            .any(|line| line.ends_with("HTTP server stopped")),
        "{:?}",
        manager.row(ServerKind::Http).lines
    );
}
