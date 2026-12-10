//! 本地终端（portable-pty）：Windows ConPTY / Unix PTY。
//!
//! 默认 Windows 启动 `cmd.exe`，其他平台用 `$SHELL`（空则 `bash`）。
//! 子进程退出但用户未关 tab 时状态为 `Closed("终端进程已退出")`。

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use comtool_core::AppError;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::conn::{Conn, ConnStatus, Waker};

const ST_OPEN: u8 = 1;
const ST_CLOSED: u8 = 2;
const READ_CHUNK: usize = 8192;

fn close_if_open(status: &AtomicU8, msg: &Mutex<String>, m: &str) {
    if status.load(Ordering::SeqCst) == ST_OPEN {
        *msg.lock().unwrap() = m.to_string();
        status.store(ST_CLOSED, Ordering::SeqCst);
    }
}

fn spawn_error(e: impl std::fmt::Display) -> AppError {
    AppError::Other(format!("终端启动失败: {e}"))
}

pub struct LocalConn {
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<Option<Box<dyn Child + Send + Sync>>>,
    status: Arc<AtomicU8>,
    close_msg: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Vec<u8>>,
    wake: Waker,
}

impl Conn for LocalConn {
    fn kind(&self) -> &'static str {
        "local"
    }

    fn rx(&self) -> &mpsc::Receiver<Vec<u8>> {
        &self.rx
    }

    fn waker(&self) -> Option<&Waker> {
        Some(&self.wake)
    }

    fn tx(&self, bytes: &[u8]) {
        if self.status.load(Ordering::SeqCst) != ST_OPEN {
            return;
        }
        if let Some(w) = self.writer.lock().unwrap().as_mut() {
            // PTY 缓冲足够；写失败静默（进程可能刚退出）。
            let _ = w.write_all(bytes);
        }
    }

    fn resize(&self, cols: u16, rows: u16) {
        if let Some(m) = self.master.lock().unwrap().as_ref() {
            let _ = m.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }

    fn status(&self) -> ConnStatus {
        if self.status.load(Ordering::SeqCst) == ST_OPEN {
            // Windows ConPTY 在子进程退出后不一定让 master 读端返回 EOF
            // （conhost 仍持有管道），只靠读线程收不到结束事件；这里顺带
            // 轮询子进程，UI 每帧调用 status() 即可及时翻成 Closed。
            if let Ok(mut slot) = self.child.lock()
                && let Some(child) = slot.as_mut()
                && matches!(child.try_wait(), Ok(Some(_)))
            {
                close_if_open(&self.status, &self.close_msg, "终端进程已退出");
            }
        }
        match self.status.load(Ordering::SeqCst) {
            ST_OPEN => ConnStatus::Open,
            ST_CLOSED => ConnStatus::Closed(self.close_msg.lock().unwrap().clone()),
            _ => ConnStatus::Connecting,
        }
    }

    fn status_line(&self) -> Option<String> {
        if self.status.load(Ordering::SeqCst) == ST_OPEN {
            Some("本地终端".into())
        } else {
            None
        }
    }

    fn close(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if self.status.load(Ordering::SeqCst) != ST_CLOSED {
            *self.close_msg.lock().unwrap() = String::new();
            self.status.store(ST_CLOSED, Ordering::SeqCst);
        }
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
        }
        self.writer.lock().unwrap().take();
        // drop master：关闭 PTY，唤醒读线程（Unix 需 slave 已 drop）。
        self.master.lock().unwrap().take();
    }
}

fn reader_loop(
    mut reader: Box<dyn Read + Send>,
    tx: mpsc::Sender<Vec<u8>>,
    wake: &Waker,
    stop: &AtomicBool,
    status: &AtomicU8,
    msg: &Mutex<String>,
) {
    let mut buf = [0u8; READ_CHUNK];
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => {
                close_if_open(status, msg, "终端进程已退出");
                break;
            }
            Ok(n) => {
                if tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
                wake.notify();
            }
        }
    }
    // 连接状态已变化（进程退出/关闭）：唤醒 UI 立即刷新状态栏。
    wake.notify();
}

/// 打开默认本地 shell。
pub fn open_local(columns: u16, rows: u16) -> Result<LocalConn, AppError> {
    #[cfg(windows)]
    {
        open_local_command("cmd.exe", &[], columns, rows)
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL").unwrap_or_default();
        let shell = if shell.trim().is_empty() {
            "bash"
        } else {
            &shell
        };
        open_local_command(shell, &[], columns, rows)
    }
}

/// 打开指定程序（测试与将来的自定义 shell 用）。
pub fn open_local_command(
    program: &str,
    args: &[&str],
    columns: u16,
    rows: u16,
) -> Result<LocalConn, AppError> {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows,
            cols: columns,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(spawn_error)?;

    let mut cmd = CommandBuilder::new(program);
    for arg in args {
        cmd.arg(arg);
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    if let Ok(cwd) = std::env::current_dir() {
        cmd.cwd(cwd);
    }

    let child = pair.slave.spawn_command(cmd).map_err(spawn_error)?;
    // Unix 必须立即 drop slave，否则 master 读端等不到 EOF。
    drop(pair.slave);
    let reader = pair.master.try_clone_reader().map_err(spawn_error)?;
    let writer = pair.master.take_writer().map_err(spawn_error)?;

    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(AtomicU8::new(ST_OPEN));
    let msg = Arc::new(Mutex::new(String::new()));
    let wake = Waker::new();

    thread::Builder::new()
        .name("local-rx".into())
        .spawn({
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            let msg = Arc::clone(&msg);
            let wake = wake.clone();
            move || reader_loop(reader, tx, &wake, &stop, &status, &msg)
        })
        .map_err(|e| AppError::Other(format!("spawn local-rx thread failed: {e}")))?;

    Ok(LocalConn {
        master: Mutex::new(Some(pair.master)),
        writer: Mutex::new(Some(writer)),
        child: Mutex::new(Some(child)),
        status,
        close_msg: msg,
        stop,
        rx,
        wake,
    })
}
