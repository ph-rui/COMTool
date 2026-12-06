//! Iperf 服务器：查找随包 / PATH 中的 iperf，运行 `-s -p PORT` 子进程并
//! 转发输出（对齐 C# `IperfServer`）。

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::{LogQueue, ServerError, ServerHost};

/// 缺失二进制时的提示（C# 原文）。
const MISSING_BINARY: &str = "未找到 iperf3 / iperf：请确认程序目录里随包捆绑的 iperf3 可用，或安装 iperf3 并加入 PATH，再启动本服务器";

#[derive(Debug, Clone, Default)]
pub struct IperfConfig {
    pub port: u16,
    /// 显式指定的二进制（随包释放路径或测试替身）；`None` 时搜索 exe 目录与 PATH。
    pub binary: Option<PathBuf>,
}

/// 查找 iperf 二进制：显式路径只校验存在；`None` 时按 exe 目录、PATH 搜索。
pub fn find_binary(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return path.is_file().then(|| path.to_path_buf());
    }

    let names: &[&str] = if cfg!(windows) {
        &["iperf3.exe", "iperf.exe"]
    } else {
        &["iperf3", "iperf"]
    };

    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.to_path_buf());
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if !dir.as_os_str().is_empty() {
                dirs.push(dir);
            }
        }
    }

    for dir in dirs {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub struct IperfServer {
    cfg: IperfConfig,
    logs: LogQueue,
    port: u16,
    running: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
    pid: Arc<Mutex<Option<u32>>>,
    threads: Vec<JoinHandle<()>>,
}

impl IperfServer {
    pub fn new(cfg: IperfConfig, logs: LogQueue) -> Self {
        Self {
            cfg,
            logs,
            port: 0,
            running: Arc::new(AtomicBool::new(false)),
            stopping: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(Mutex::new(None)),
            threads: Vec::new(),
        }
    }

    fn stream(stream: impl Read + Send + 'static, logs: LogQueue) -> JoinHandle<()> {
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                logs.push(line.trim_end_matches('\r'));
            }
        })
    }
}

impl ServerHost for IperfServer {
    fn name(&self) -> &'static str {
        "Iperf server"
    }

    fn port(&self) -> u16 {
        self.port
    }

    fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    fn start(&mut self) -> Result<(), ServerError> {
        if self.is_running() {
            return Ok(());
        }

        let Some(binary) = find_binary(self.cfg.binary.as_deref()) else {
            self.logs.push(MISSING_BINARY);
            return Ok(());
        };

        let mut cmd = Command::new(&binary);
        cmd.args(["-s", "-p", &self.cfg.port.to_string()])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::process::configure_child(&mut cmd);

        match cmd.spawn() {
            Ok(mut child) => {
                let pid = child.id();
                if let Ok(mut slot) = self.pid.lock() {
                    *slot = Some(pid);
                }
                self.stopping.store(false, Ordering::SeqCst);
                self.running.store(true, Ordering::SeqCst);
                self.port = self.cfg.port;

                let file_name = binary
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.logs.push(format!(
                    "iperf 已启动: {file_name} -s -p {}",
                    self.cfg.port
                ));

                if let Some(stdout) = child.stdout.take() {
                    self.threads.push(Self::stream(stdout, self.logs.clone()));
                }
                if let Some(stderr) = child.stderr.take() {
                    self.threads.push(Self::stream(stderr, self.logs.clone()));
                }

                let logs = self.logs.clone();
                let running = self.running.clone();
                let stopping = self.stopping.clone();
                let pid_slot = self.pid.clone();
                self.threads.push(std::thread::spawn(move || {
                    let status = child.wait();
                    running.store(false, Ordering::SeqCst);
                    if let Ok(mut slot) = pid_slot.lock() {
                        *slot = None;
                    }
                    if !stopping.load(Ordering::SeqCst) {
                        let code = status.ok().and_then(|status| status.code()).unwrap_or(-1);
                        logs.push(format!("iperf 意外退出 (exit {code})"));
                    }
                }));
            }
            Err(err) => self.logs.push(format!("iperf 启动失败: {err}")),
        }

        Ok(())
    }

    fn stop(&mut self) {
        let pid = self.pid.lock().ok().and_then(|mut slot| slot.take());
        let Some(pid) = pid else {
            self.running.store(false, Ordering::SeqCst);
            return;
        };

        self.stopping.store(true, Ordering::SeqCst);
        crate::process::kill_tree(pid);
        self.running.store(false, Ordering::SeqCst);
        self.logs.push("iperf 已停止");

        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Drop for IperfServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::{IperfConfig, IperfServer, find_binary};
    use crate::{LogQueue, ServerHost};
    use std::time::{Duration, Instant};

    fn poll_log(logs: &LogQueue, needle: &str) -> Vec<String> {
        let started = Instant::now();
        let mut lines = Vec::new();
        while started.elapsed() < Duration::from_secs(5) {
            lines.extend(logs.drain());
            if lines.iter().any(|line| line.contains(needle)) {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("日志未出现 {needle:?}: {lines:?}");
    }

    /// 并行测试的其他线程 fork 时，可能短暂继承测试替身脚本的写入句柄，
    /// 使 exec 偶发 `ETXTBSY`；失败后重试几次即可，不改动服务器实现。
    fn start_retrying(server: &mut IperfServer) {
        for _ in 0..10 {
            server.start().unwrap();
            if server.is_running() {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("测试替身 iperf 启动失败（已重试 10 次）");
    }

    #[test]
    fn explicit_binary_must_exist() {
        let dir = std::env::temp_dir().join(format!("comtool-iperf-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join(if cfg!(windows) { "iperf3.exe" } else { "iperf3" });
        std::fs::write(&fake, b"x").unwrap();
        assert_eq!(find_binary(Some(&fake)), Some(fake.clone()));
        assert_eq!(find_binary(Some(&dir.join("missing"))), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_binary_reports_and_stays_stopped() {
        let logs = LogQueue::new();
        let missing = std::env::temp_dir().join("comtool-iperf-definitely-missing");
        let mut server = IperfServer::new(
            IperfConfig {
                port: 5201,
                binary: Some(missing),
            },
            logs.clone(),
        );
        server.start().unwrap();
        assert!(!server.is_running());
        let lines = logs.drain();
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("未找到 iperf3 / iperf：")),
            "{lines:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn streams_output_and_reports_exit() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("comtool-iperf-fake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("iperf3");
        std::fs::write(&fake, "#!/bin/sh\necho \"args: $@\"\nsleep 1\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let logs = LogQueue::new();
        let mut server = IperfServer::new(
            IperfConfig {
                port: 5201,
                binary: Some(fake.clone()),
            },
            logs.clone(),
        );
        start_retrying(&mut server);

        let lines = poll_log(&logs, "args: ");
        assert!(
            lines.iter().any(|line| line == "args: -s -p 5201"),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("iperf 已启动:")),
            "{lines:?}"
        );
        assert_eq!(server.port(), 5201, "{lines:?}");

        let lines = poll_log(&logs, "iperf 意外退出 (exit 0)");
        assert!(
            lines
                .iter()
                .any(|line| line == "iperf 意外退出 (exit 0)"),
            "{lines:?}"
        );
        assert!(!server.is_running());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn stop_kills_running_process() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("comtool-iperf-kill-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("iperf3");
        std::fs::write(&fake, "#!/bin/sh\necho started\nsleep 30\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let logs = LogQueue::new();
        let mut server = IperfServer::new(
            IperfConfig {
                port: 5201,
                binary: Some(fake),
            },
            logs.clone(),
        );
        start_retrying(&mut server);
        poll_log(&logs, "started");
        assert!(server.is_running());

        let started = Instant::now();
        server.stop();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!server.is_running());
        assert!(logs.drain().iter().any(|line| line == "iperf 已停止"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
