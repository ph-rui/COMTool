//! Telnet 连接（C# `TelnetConnection` + `TelnetStream` + `TelnetAutoLogin`）。
//!
//! 读线程解码 IAC、回写协商字节、按提示符自动登录，再把终端数据送 mpsc。
//! 编解码器与写句柄同锁，避免 `skip_leading_lf` 在并发写路径上竞态。

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use comtool_core::AppError;

use crate::conn::{Conn, ConnStatus, Waker};
use crate::tcp::connect_host;
use crate::telnet_auto_login::TelnetAutoLogin;
use crate::telnet_codec::TelnetCodec;

const ST_OPEN: u8 = 1;
const ST_CLOSED: u8 = 2;
const READ_CHUNK: usize = 8192;
const TERMINAL_TYPE: &str = "XTERM-256COLOR";

#[derive(Debug, Clone)]
pub struct TelnetOpenOptions {
    pub host: String,
    pub port: i32,
    pub user: String,
    pub password: String,
    pub columns: u16,
    pub rows: u16,
    pub timeout: Duration,
}

struct TelnetIo {
    stream: TcpStream,
    codec: TelnetCodec,
    auto_login: TelnetAutoLogin,
}

fn close_if_open(status: &AtomicU8, msg: &Mutex<String>, m: &str) {
    if status.load(Ordering::SeqCst) == ST_OPEN {
        *msg.lock().unwrap() = m.to_string();
        status.store(ST_CLOSED, Ordering::SeqCst);
    }
}

pub struct TelnetConn {
    host: String,
    port: i32,
    user: String,
    io: Arc<Mutex<TelnetIo>>,
    status: Arc<AtomicU8>,
    close_msg: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Vec<u8>>,
    wake: Waker,
}

impl Conn for TelnetConn {
    fn kind(&self) -> &'static str {
        "telnet"
    }

    fn rx(&self) -> &mpsc::Receiver<Vec<u8>> {
        &self.rx
    }

    fn waker(&self) -> Option<&Waker> {
        Some(&self.wake)
    }

    fn tx(&self, bytes: &[u8]) {
        if bytes.is_empty() || self.status.load(Ordering::SeqCst) != ST_OPEN {
            return;
        }
        let ok = {
            let mut io = self.io.lock().unwrap();
            let encoded = io.codec.encode(bytes);
            io.stream.write_all(&encoded).is_ok()
        };
        if !ok {
            close_if_open(&self.status, &self.close_msg, "Telnet 连接已断开");
            if let Ok(io) = self.io.lock() {
                let _ = io.stream.shutdown(Shutdown::Both);
            }
        }
    }

    fn resize(&self, cols: u16, rows: u16) {
        if let Ok(mut io) = self.io.lock() {
            let bytes = io.codec.resize(cols, rows);
            if !bytes.is_empty() {
                let _ = io.stream.write_all(&bytes);
            }
        }
    }

    fn status(&self) -> ConnStatus {
        match self.status.load(Ordering::SeqCst) {
            ST_OPEN => ConnStatus::Open,
            ST_CLOSED => ConnStatus::Closed(self.close_msg.lock().unwrap().clone()),
            _ => ConnStatus::Connecting,
        }
    }

    fn status_line(&self) -> Option<String> {
        if self.status.load(Ordering::SeqCst) != ST_OPEN {
            return None;
        }
        if self.user.is_empty() {
            Some(format!("已连接 {}:{}", self.host, self.port))
        } else {
            Some(format!("已连接 {}@{}:{}", self.user, self.host, self.port))
        }
    }

    fn close(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if self.status.load(Ordering::SeqCst) != ST_CLOSED {
            *self.close_msg.lock().unwrap() = String::new();
            self.status.store(ST_CLOSED, Ordering::SeqCst);
        }
        if let Ok(io) = self.io.lock() {
            let _ = io.stream.shutdown(Shutdown::Both);
        }
    }
}

fn reader_loop(
    mut stream: TcpStream,
    io: Arc<Mutex<TelnetIo>>,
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
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => {
                close_if_open(status, msg, "Telnet 连接已断开");
                break;
            }
            Ok(n) => {
                let (decoded, write_ok) = {
                    let mut io = io.lock().unwrap();
                    let decoded = io.codec.feed(&buf[..n]);
                    let mut ok =
                        decoded.replies.is_empty() || io.stream.write_all(&decoded.replies).is_ok();
                    if ok {
                        for line in io.auto_login.observe(&decoded.data) {
                            let encoded = io.codec.encode(line.as_bytes());
                            if io.stream.write_all(&encoded).is_err() {
                                ok = false;
                                break;
                            }
                        }
                    }
                    (decoded, ok)
                };
                if !write_ok {
                    close_if_open(status, msg, "Telnet 连接已断开");
                    break;
                }
                if !decoded.data.is_empty() {
                    if tx.send(decoded.data).is_err() {
                        break;
                    }
                    wake.notify();
                }
            }
        }
    }
    // 连接状态已变化（断线/关闭）：唤醒 UI 立即刷新状态栏。
    wake.notify();
}

/// 打开 Telnet 连接：同步建连、发启动握手，再启动读线程。
pub fn open_telnet(opts: &TelnetOpenOptions) -> Result<TelnetConn, AppError> {
    let host = opts.host.trim();
    if host.is_empty() {
        return Err(AppError::Other("Telnet host must not be empty.".into()));
    }
    if !(1..=65535).contains(&opts.port) {
        return Err(AppError::Other(
            "Telnet port must be between 1 and 65535.".into(),
        ));
    }
    let timeout = if opts.timeout.is_zero() {
        Duration::from_secs(10)
    } else {
        opts.timeout
    };

    let mut read_stream = connect_host(host, opts.port as u16, timeout)
        .map_err(|e| AppError::Other(format!("Telnet 连接失败: {e}")))?;
    let mut codec = TelnetCodec::new(TERMINAL_TYPE, opts.columns, opts.rows);
    read_stream
        .write_all(&codec.start())
        .map_err(|e| AppError::Other(format!("Telnet 连接失败: {e}")))?;
    let write_stream = read_stream
        .try_clone()
        .map_err(|e| AppError::Other(format!("Telnet 连接失败: {e}")))?;

    let user = opts.user.trim().to_string();
    let io = Arc::new(Mutex::new(TelnetIo {
        stream: write_stream,
        codec,
        auto_login: TelnetAutoLogin::new(&user, &opts.password),
    }));
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(AtomicU8::new(ST_OPEN));
    let msg = Arc::new(Mutex::new(String::new()));
    let wake = Waker::new();

    thread::Builder::new()
        .name("telnet-rx".into())
        .spawn({
            let io = Arc::clone(&io);
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            let msg = Arc::clone(&msg);
            let wake = wake.clone();
            move || reader_loop(read_stream, io, tx, &wake, &stop, &status, &msg)
        })
        .map_err(|e| AppError::Other(format!("spawn telnet-rx thread failed: {e}")))?;

    Ok(TelnetConn {
        host: host.to_string(),
        port: opts.port,
        user,
        io,
        status,
        close_msg: msg,
        stop,
        rx,
        wake,
    })
}
