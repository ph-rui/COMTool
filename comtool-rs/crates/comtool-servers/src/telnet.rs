//! Telnet 回显服务端，对齐 C# `TelnetServer.cs`。
//!
//! 接受 TCP 连接后原样回显收到的字节；同时按行写日志。
//! Telnet IAC 协商字节会回显，但不进入日志，避免乱码。

use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::{LogQueue, ServerError, ServerHost};

const IAC: u8 = 0xFF;
/// 单行日志上限（C# `line.Length > 200` 时清空）。
const MAX_LINE: usize = 200;
/// accept 轮询间隔，用于在 200 ms 内响应停止。
const ACCEPT_POLL: Duration = Duration::from_millis(50);
/// 客户端读超时，用于周期性检查停止标志。
const CLIENT_TIMEOUT: Duration = Duration::from_millis(200);

#[derive(Clone, Debug)]
pub struct TelnetConfig {
    pub port: u16,
}

/// Telnet 行缓冲：IAC 与其选项字节跳过，CR/LF 分行，可打印 ASCII 入行。
#[derive(Default)]
pub struct TelnetLineBuffer {
    line: String,
}

impl TelnetLineBuffer {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < chunk.len() {
            let b = chunk[i];
            i += 1;
            if b == IAC {
                // 跳过命令后的一个选项字节（C# 同）。
                i += 1;
                continue;
            }
            if b == b'\n' || b == b'\r' {
                let text = self.line.trim_end_matches(' ').to_string();
                if !text.is_empty() {
                    out.push(text);
                }
                self.line.clear();
            } else if (0x20..0x7F).contains(&b) {
                self.line.push(b as char);
                if self.line.len() > MAX_LINE {
                    self.line.clear();
                }
            } else {
                self.line.clear();
            }
        }
        out
    }
}

pub struct TelnetServer {
    cfg: TelnetConfig,
    logs: LogQueue,
    port: u16,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TelnetServer {
    pub fn new(cfg: TelnetConfig, logs: LogQueue) -> Self {
        let port = cfg.port;
        Self {
            cfg,
            logs,
            port,
            running: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }
}

impl ServerHost for TelnetServer {
    fn name(&self) -> &'static str {
        "Telnet server"
    }

    fn port(&self) -> u16 {
        self.port
    }

    fn is_running(&self) -> bool {
        self.thread.is_some() && self.running.load(Ordering::SeqCst)
    }

    fn start(&mut self) -> Result<(), ServerError> {
        if self.is_running() {
            return Ok(());
        }

        let listener = TcpListener::bind(("0.0.0.0", self.cfg.port))?;
        listener.set_nonblocking(true)?;
        self.port = listener.local_addr()?.port();

        let running = Arc::new(AtomicBool::new(true));
        let stop = running.clone();
        let logs = self.logs.clone();
        self.thread = Some(thread::spawn(move || accept_loop(listener, logs, stop)));
        self.running = running;
        self.logs
            .push(format!("Telnet server started on port {}", self.port));
        Ok(())
    }

    fn stop(&mut self) {
        if self.thread.is_none() {
            return;
        }
        self.running.store(false, Ordering::SeqCst);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.logs.push("Telnet server stopped");
    }
}

impl Drop for TelnetServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: TcpListener, logs: LogQueue, stop: Arc<AtomicBool>) {
    while stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, remote)) => {
                let remote = remote.ip().to_string();
                logs.push(format!("Client {remote} connected"));
                let logs = logs.clone();
                let stop = stop.clone();
                thread::spawn(move || handle_client(stream, remote, logs, stop));
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
            Err(_) => break,
        }
    }
}

fn handle_client(
    mut stream: std::net::TcpStream,
    remote: String,
    logs: LogQueue,
    stop: Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));
    let mut buf = [0u8; 4096];
    let mut lines = TelnetLineBuffer::default();

    while stop.load(Ordering::SeqCst) {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                // 与 C# 一样先回显全部字节，再解析日志行。
                if stream.write_all(&buf[..n]).is_err() {
                    break;
                }
                for line in lines.push(&buf[..n]) {
                    logs.push(line);
                }
            }
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => break,
        }
    }

    logs.push(format!("Client {remote} disconnected"));
}

#[cfg(test)]
mod tests {
    use super::TelnetLineBuffer;

    #[test]
    fn crlf_logs_once() {
        let mut b = TelnetLineBuffer::default();
        assert_eq!(b.push(b"hello\r\n"), vec!["hello".to_string()]);
        assert_eq!(b.push(b"world\n"), vec!["world".to_string()]);
        assert!(b.push(b"\r").is_empty());
    }

    #[test]
    fn skips_iac_and_option_byte() {
        let mut b = TelnetLineBuffer::default();
        assert_eq!(b.push(b"ab\xff\xfbcd\n"), vec!["abcd".to_string()]);
        // 典型 WILL ECHO（FF FB 01）：C# 只跳过两个字节，01 作为控制字节清行。
        assert_eq!(b.push(b"ab\xff\xfb\x01cd\n"), vec!["cd".to_string()]);
    }

    #[test]
    fn control_bytes_clear_line_and_spaces_trim() {
        let mut b = TelnetLineBuffer::default();
        assert_eq!(b.push(b"abc\x07def\n"), vec!["def".to_string()]);
        assert_eq!(b.push(b"tail   \r\n"), vec!["tail".to_string()]);
    }

    #[test]
    fn long_line_is_dropped() {
        let mut b = TelnetLineBuffer::default();
        let long = vec![b'a'; 201];
        assert!(b.push(&long).is_empty()); // 超过 200 清空
        assert!(b.push(b"\r\n").is_empty());
    }
}
