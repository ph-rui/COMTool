//! 集成测试辅助：把 lrzsz 的 `lsz` / `lrz` 子进程接到 `Io` 上。

#![allow(dead_code)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use comtool_zmodem::Io;

pub struct Peer {
    name: String,
    child: Child,
    io: Io,
    stderr: Arc<Mutex<Vec<u8>>>,
}

impl Peer {
    /// 启动 `lsz`（`send=true`）或 `lrz`，工作目录为 `cwd`。
    /// 找不到程序时返回 `None`，调用方跳过测试。
    pub fn start(send: bool, args: &[&str], cwd: &Path) -> Option<Peer> {
        let names: &[&str] = if send { &["sz", "lsz"] } else { &["rz", "lrz"] };
        let tool = find_tool(names)?;

        let mut child = Command::new(&tool)
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {}: {error}", tool.display()));

        let mut stdin = child.stdin.take().expect("child stdin");
        let mut stdout = child.stdout.take().expect("child stdout");
        let mut stderr_pipe = child.stderr.take().expect("child stderr");
        let (io, out_rx) = Io::new();

        thread::spawn(move || {
            for chunk in out_rx {
                if stdin.write_all(&chunk).is_err() {
                    break;
                }
                if stdin.flush().is_err() {
                    break;
                }
            }
        });

        let reader_io = io.clone();
        thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => reader_io.feed(&buffer[..read]),
                }
            }
        });

        let stderr = Arc::new(Mutex::new(Vec::new()));
        let stderr_sink = stderr.clone();
        thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            loop {
                match stderr_pipe.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => stderr_sink
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .extend_from_slice(&buffer[..read]),
                }
            }
        });

        Some(Peer {
            name: tool.display().to_string(),
            child,
            io,
            stderr,
        })
    }

    pub fn io(&self) -> Io {
        self.io.clone()
    }

    pub fn stderr(&self) -> String {
        String::from_utf8_lossy(
            &self
                .stderr
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
        .into_owned()
    }

    /// 等待子进程退出；超时则杀掉并 panic，避免测试挂死。
    pub fn wait(&mut self, timeout: Duration) -> i32 {
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait().expect("try_wait") {
                Some(status) => {
                    let code = status.code().unwrap_or(-1);
                    if code != 0 {
                        panic!("{} exited with {code}: {}", self.name, self.stderr());
                    }
                    return code;
                }
                None if Instant::now() >= deadline => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    panic!(
                        "{} did not exit within {:?}: {}",
                        self.name,
                        timeout,
                        self.stderr()
                    );
                }
                None => thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn find_tool(names: &[&str]) -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("COMTOOL_LRZSZ_DIR") {
        for name in names {
            let candidate = Path::new(&dir).join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    let path = std::env::var_os("PATH")?;
    for entry in std::env::split_paths(&path) {
        for name in names {
            let candidate = entry.join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// 找不到 lrzsz 时打印跳过原因；返回 `true` 表示应跳过。
pub fn skip_if_missing() -> bool {
    if find_tool(&["sz", "lsz"]).is_some() && find_tool(&["rz", "lrz"]).is_some() {
        return false;
    }
    eprintln!("skip: lrzsz not available (set COMTOOL_LRZSZ_DIR)");
    true
}

pub fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "comtool-zmodem-lrzsz-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 伪随机但可复现的数据。
pub fn payload(len: usize, seed: u32) -> Vec<u8> {
    let mut value = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        out.push((value >> 16) as u8);
    }
    out
}
