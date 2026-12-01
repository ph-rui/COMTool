//! M2-WP3 T8：Local 终端（PTY）启动、输入转发、退出状态。

use std::time::{Duration, Instant};

use comtool_conn::{Conn, ConnStatus, open_local_command};

/// 读到 needle 或超时。测试同时扮演终端：Windows ConPTY 启动 shell 前会发
/// `ESC[6n` 并阻塞等待光标位置回报（应用侧由 `Term::take_pty_writes` 负责）。
fn collect_until(c: &dyn Conn, needle: &[u8], ms: u64) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut got = Vec::new();
    while Instant::now() < deadline {
        while let Ok(chunk) = c.rx().try_recv() {
            // 每个 DSR（ESC[6n）回一次光标位置
            let n = chunk.windows(4).filter(|w| *w == b"\x1b[6n").count();
            for _ in 0..n {
                c.tx(b"\x1b[1;1R");
            }
            got.extend_from_slice(&chunk);
            if got.windows(needle.len()).any(|w| w == needle) {
                return got;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    got
}

#[cfg(unix)]
#[test]
fn runs_command_and_forwards_input() {
    let mut c = open_local_command("sh", &["-c", "printf READY; cat"], 80, 24).unwrap();
    assert!(
        collect_until(&c, b"READY", 3000)
            .windows(5)
            .any(|w| w == b"READY")
    );
    c.tx(b"ping\n");
    assert!(
        collect_until(&c, b"ping", 3000)
            .windows(4)
            .any(|w| w == b"ping")
    );
    c.resize(100, 40);
    c.close();
    assert!(matches!(c.status(), ConnStatus::Closed(_)));
}

#[cfg(windows)]
#[test]
fn runs_cmd_and_reports_exit() {
    let mut c = open_local_command("cmd.exe", &["/c", "echo READY"], 80, 24).unwrap();
    assert!(
        collect_until(&c, b"READY", 5000)
            .windows(5)
            .any(|w| w == b"READY")
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && matches!(c.status(), ConnStatus::Open) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        matches!(c.status(), ConnStatus::Closed(_)),
        "进程退出后状态变 Closed"
    );
    c.close();
}

#[cfg(unix)]
#[test]
fn status_line_local_terminal() {
    let c = open_local_command("sh", &["-c", "sleep 5"], 80, 24).unwrap();
    assert_eq!(c.status_line().as_deref(), Some("本地终端"));
}
