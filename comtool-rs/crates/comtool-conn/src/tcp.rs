//! TCP 客户端连接（标准库 `TcpStream`）：同步建连 → 独立读线程 → mpsc。
//!
//! - 建连逐个解析地址并 `connect_timeout`；成功后 `set_nodelay(true)`；
//! - 断线：不重连 → `Closed("连接已断开")`；自动重连 → 置 `Connecting`，
//!   按固定间隔重试（有意修正：C# 建连超时后重连循环会永久退出，这里超时/
//!   拒绝都继续重试，登记偏离）；
//! - 写句柄与读线程共享 socket 的两个 clone；`close()` 先置 `Closed` 再
//!   `shutdown(Both)` 唤醒阻塞读，读线程不会覆盖关闭消息。

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use comtool_core::AppError;

use crate::conn::{Conn, ConnStatus, Waker};

const ST_CONNECTING: u8 = 0;
const ST_OPEN: u8 = 1;
const ST_CLOSED: u8 = 2;

const READ_CHUNK: usize = 8192;
const SLEEP_SLICE: Duration = Duration::from_millis(50);

#[derive(Debug, Clone)]
pub struct TcpClientOptions {
    pub host: String,
    pub port: i32,
    pub auto_reconnect: bool,
    /// 重连间隔；`Duration::ZERO` 由本模块回落为 1 s（C# 同语义）。
    pub reconnect_interval: Duration,
    /// 单次建连超时；`Duration::ZERO` 回落为 10 s（C# 同语义）。
    pub timeout: Duration,
}

fn close_if_open(status: &AtomicU8, msg: &Mutex<String>, m: &str) {
    if status.load(Ordering::SeqCst) == ST_OPEN {
        *msg.lock().unwrap() = m.to_string();
        status.store(ST_CLOSED, Ordering::SeqCst);
    }
}

fn set_connecting(status: &AtomicU8) {
    let _ = status.compare_exchange(ST_OPEN, ST_CONNECTING, Ordering::SeqCst, Ordering::SeqCst);
}

/// 解析并逐个地址尝试建连（TCP 客户端与 Telnet 复用）；成功后 `set_nodelay(true)`。
pub(crate) fn connect_host(host: &str, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let addrs = (host, port).to_socket_addrs()?;
    let mut last: Option<io::Error> = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last
        .unwrap_or_else(|| io::Error::new(io::ErrorKind::AddrNotAvailable, "no resolved address")))
}

fn connect_once(host: &str, port: i32, timeout: Duration) -> io::Result<TcpStream> {
    connect_host(host, port as u16, timeout)
}

/// 分片睡眠，`stop` 置位后尽快返回 false。
fn sleep_interruptible(total: Duration, stop: &AtomicBool) -> bool {
    let mut left = total;
    while !left.is_zero() {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let step = left.min(SLEEP_SLICE);
        thread::sleep(step);
        left = left.saturating_sub(step);
    }
    !stop.load(Ordering::Relaxed)
}

pub struct TcpClientConn {
    host: String,
    port: i32,
    write: Arc<Mutex<Option<TcpStream>>>,
    status: Arc<AtomicU8>,
    close_msg: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    reconnecting: Arc<AtomicBool>,
    rx: mpsc::Receiver<Vec<u8>>,
    wake: Waker,
}

impl TcpClientConn {
    /// 是否处于「连接已断开、等待重连」状态。
    pub fn is_reconnecting(&self) -> bool {
        self.reconnecting.load(Ordering::SeqCst)
    }
}

impl Conn for TcpClientConn {
    fn kind(&self) -> &'static str {
        "tcp"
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
        let mut g = self.write.lock().unwrap();
        let failed = match g.as_mut() {
            Some(s) => s.write_all(bytes).is_err(),
            None => false,
        };
        if failed {
            drop(g);
            close_if_open(&self.status, &self.close_msg, "TCP 连接已断开");
            if let Some(s) = self.write.lock().unwrap().as_ref() {
                let _ = s.shutdown(Shutdown::Both);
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
        match self.status.load(Ordering::SeqCst) {
            ST_OPEN => Some(format!("已连接 {}:{}", self.host, self.port)),
            ST_CONNECTING => Some("连接断开，重连中…".into()),
            _ => None,
        }
    }

    fn close(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // 先置 Closed，读线程的 close_if_open 只认 Open，不会覆盖。
        if self.status.load(Ordering::SeqCst) != ST_CLOSED {
            *self.close_msg.lock().unwrap() = String::new();
            self.status.store(ST_CLOSED, Ordering::SeqCst);
        }
        if let Some(s) = self.write.lock().unwrap().as_ref() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn reader_loop(
    host: String,
    port: i32,
    timeout: Duration,
    auto_reconnect: bool,
    interval: Duration,
    mut stream: TcpStream,
    write: Arc<Mutex<Option<TcpStream>>>,
    tx: mpsc::Sender<Vec<u8>>,
    wake: &Waker,
    stop: &AtomicBool,
    status: &AtomicU8,
    msg: &Mutex<String>,
    reconnecting: &AtomicBool,
) {
    let mut buf = [0u8; READ_CHUNK];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => {
                *write.lock().unwrap() = None;
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if !auto_reconnect {
                    close_if_open(status, msg, "连接已断开");
                    break;
                }
                set_connecting(status);
                reconnecting.store(true, Ordering::SeqCst);
                wake.notify(); // 状态转为「重连中」，立即刷新状态栏

                let mut reconnected = false;
                while !stop.load(Ordering::SeqCst) {
                    if !sleep_interruptible(interval, stop) {
                        break;
                    }
                    if let Ok(s) = connect_once(&host, port, timeout) {
                        if stop.load(Ordering::SeqCst) {
                            let _ = s.shutdown(Shutdown::Both);
                            break;
                        }
                        if let Ok(w) = s.try_clone() {
                            *write.lock().unwrap() = Some(w);
                        }
                        stream = s;
                        reconnecting.store(false, Ordering::SeqCst);
                        status.store(ST_OPEN, Ordering::SeqCst);
                        wake.notify();
                        reconnected = true;
                        break;
                    }
                }
                if !reconnected {
                    reconnecting.store(false, Ordering::SeqCst);
                    break;
                }
            }
            Ok(n) => {
                if tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
                wake.notify();
            }
        }
    }
    *write.lock().unwrap() = None;
    // 连接状态已变化（断线/关闭）：唤醒 UI 立即刷新状态栏。
    wake.notify();
}

/// 打开 TCP 客户端：同步建连成功才返回（C# `TcpClientSession.ConnectAsync`）。
pub fn open_tcp_client(opts: &TcpClientOptions) -> Result<TcpClientConn, AppError> {
    let host = opts.host.trim();
    if host.is_empty() {
        return Err(AppError::Other("TCP target host must not be empty.".into()));
    }
    if !(1..=65535).contains(&opts.port) {
        return Err(AppError::Other(
            "TCP target port must be between 1 and 65535.".into(),
        ));
    }
    let timeout = if opts.timeout.is_zero() {
        Duration::from_secs(10)
    } else {
        opts.timeout
    };
    let interval = if opts.reconnect_interval.is_zero() {
        Duration::from_secs(1)
    } else {
        opts.reconnect_interval
    };

    let read_stream = connect_once(host, opts.port, timeout)
        .map_err(|e| AppError::Other(format!("TCP 连接失败: {e}")))?;
    let write_stream = read_stream
        .try_clone()
        .map_err(|e| AppError::Other(format!("TCP 连接失败: {e}")))?;

    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let write = Arc::new(Mutex::new(Some(write_stream)));
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(AtomicU8::new(ST_OPEN));
    let msg = Arc::new(Mutex::new(String::new()));
    let reconnecting = Arc::new(AtomicBool::new(false));
    let wake = Waker::new();
    let port = opts.port;
    let auto_reconnect = opts.auto_reconnect;

    thread::Builder::new()
        .name("tcp-rx".into())
        .spawn({
            let host = host.to_string();
            let write = Arc::clone(&write);
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            let msg = Arc::clone(&msg);
            let reconnecting = Arc::clone(&reconnecting);
            let wake = wake.clone();
            move || {
                reader_loop(
                    host,
                    port,
                    timeout,
                    auto_reconnect,
                    interval,
                    read_stream,
                    write,
                    tx,
                    &wake,
                    &stop,
                    &status,
                    &msg,
                    &reconnecting,
                )
            }
        })
        .map_err(|e| AppError::Other(format!("spawn tcp-rx thread failed: {e}")))?;

    Ok(TcpClientConn {
        host: host.to_string(),
        port: opts.port,
        write,
        status,
        close_msg: msg,
        stop,
        reconnecting,
        rx,
        wake,
    })
}

// ── TCP 服务端（C# `TcpServerSession`）──

const SERVER_POLL: Duration = Duration::from_millis(20);

struct Reg {
    listener: Option<TcpListener>,
    /// 端点（`ip:port`）→ 写句柄；`BTreeMap` 即序数升序（C# `StringComparer.Ordinal`）。
    clients: BTreeMap<String, TcpStream>,
    selected: Option<String>,
}

pub struct TcpServerConn {
    port: u16,
    reg: Arc<Mutex<Reg>>,
    status: Arc<AtomicU8>,
    close_msg: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Vec<u8>>,
    wake: Waker,
}

impl TcpServerConn {
    /// 实际监听端口（入参为 0 时为系统分配的临时端口）。
    pub fn bound_port(&self) -> u16 {
        self.port
    }
}

impl Conn for TcpServerConn {
    fn kind(&self) -> &'static str {
        "tcp"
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
        let targets: Vec<(String, TcpStream)> = {
            let mut reg = self.reg.lock().unwrap();
            match reg.selected.clone() {
                Some(sel) => match reg.clients.get(&sel).and_then(|s| s.try_clone().ok()) {
                    Some(c) => vec![(sel, c)],
                    None => {
                        // 选中客户端已消失：丢弃本次发送并清理选择（C# 抛错，登记偏离）。
                        reg.selected = None;
                        Vec::new()
                    }
                },
                None => reg
                    .clients
                    .iter()
                    .filter_map(|(k, s)| s.try_clone().ok().map(|c| (k.clone(), c)))
                    .collect(),
            }
        };
        let mut failed: Vec<String> = Vec::new();
        for (key, mut s) in targets {
            if s.write_all(bytes).is_err() {
                failed.push(key);
            }
        }
        if !failed.is_empty() {
            let mut reg = self.reg.lock().unwrap();
            for key in &failed {
                if let Some(s) = reg.clients.remove(key) {
                    let _ = s.shutdown(Shutdown::Both);
                }
                if reg.selected.as_deref() == Some(key.as_str()) {
                    reg.selected = None;
                }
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
        let n = self.reg.lock().unwrap().clients.len();
        if n == 0 {
            Some(format!("监听 0.0.0.0:{}", self.port))
        } else {
            Some(format!("监听 0.0.0.0:{} · {n} 个客户端", self.port))
        }
    }

    fn is_server(&self) -> bool {
        true
    }

    fn clients(&self) -> Vec<String> {
        self.reg.lock().unwrap().clients.keys().cloned().collect()
    }

    fn selected_client(&self) -> Option<String> {
        self.reg.lock().unwrap().selected.clone()
    }

    fn select_client(&self, endpoint: Option<&str>) -> Result<(), String> {
        let mut reg = self.reg.lock().unwrap();
        match endpoint {
            None => {
                reg.selected = None;
                Ok(())
            }
            Some(ep) => {
                if reg.clients.contains_key(ep) {
                    reg.selected = Some(ep.to_string());
                    Ok(())
                } else {
                    Err("The selected TCP client is no longer connected.".into())
                }
            }
        }
    }

    fn disconnect_client(&self, endpoint: Option<&str>) {
        match endpoint {
            Some(ep) => {
                let mut reg = self.reg.lock().unwrap();
                if let Some(s) = reg.clients.remove(ep) {
                    let _ = s.shutdown(Shutdown::Both);
                }
                if reg.selected.as_deref() == Some(ep) {
                    reg.selected = None;
                }
            }
            None => {
                let clients = {
                    let mut reg = self.reg.lock().unwrap();
                    reg.selected = None;
                    std::mem::take(&mut reg.clients)
                };
                for (_, s) in clients {
                    let _ = s.shutdown(Shutdown::Both);
                }
            }
        }
    }

    fn close(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let clients = {
            let mut reg = self.reg.lock().unwrap();
            reg.listener = None; // drop 关闭监听 socket
            reg.selected = None;
            std::mem::take(&mut reg.clients)
        };
        for (_, s) in clients {
            let _ = s.shutdown(Shutdown::Both);
        }
        *self.close_msg.lock().unwrap() = String::new();
        self.status.store(ST_CLOSED, Ordering::SeqCst);
    }
}

fn accept_loop(
    reg: Arc<Mutex<Reg>>,
    tx: mpsc::Sender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    wake: Waker,
) {
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let accepted = {
            let reg = reg.lock().unwrap();
            match reg.listener.as_ref() {
                Some(l) => match l.accept() {
                    Ok(v) => Some(v),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => None,
                    Err(_) => None, // 瞬时失败不停止监听（C# 同）
                },
                None => break,
            }
        };
        if let Some((stream, addr)) = accepted {
            // Windows：accept 出来的 socket 会继承监听端的非阻塞状态。监听端是
            // 非阻塞的，若客户端 socket 也非阻塞，client_loop 第一次 read 会立刻
            // 拿到 WouldBlock；把它当作断开就会导致连上即被服务端关闭
            // （表现为 netstat 里服务端 FIN_WAIT_2、终端收不到数据）。
            if stream.set_nonblocking(false).is_err() {
                let _ = stream.shutdown(Shutdown::Both);
                continue;
            }
            let _ = stream.set_nodelay(true);
            let key = addr.to_string();
            let Ok(read_stream) = stream.try_clone() else {
                continue;
            };
            {
                let mut reg = reg.lock().unwrap();
                if stop.load(Ordering::SeqCst) || reg.listener.is_none() {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                reg.clients.insert(key.clone(), stream);
            }
            let reg2 = Arc::clone(&reg);
            let tx2 = tx.clone();
            let wake2 = wake.clone();
            let stop2 = Arc::clone(&stop);
            let _ = thread::Builder::new()
                .name("tcp-server-rx".into())
                .spawn(move || client_loop(key, read_stream, reg2, tx2, &wake2, &stop2));
        }
        thread::sleep(SERVER_POLL);
    }
}

fn client_loop(
    key: String,
    mut stream: TcpStream,
    reg: Arc<Mutex<Reg>>,
    tx: mpsc::Sender<Vec<u8>>,
    wake: &Waker,
    stop: &AtomicBool,
) {
    let mut buf = [0u8; READ_CHUNK];
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(SERVER_POLL);
                continue;
            }
            Err(_) => break,
            Ok(n) => {
                let deliver = {
                    let reg = reg.lock().unwrap();
                    match reg.selected.as_deref() {
                        None => true,
                        Some(sel) => sel == key,
                    }
                };
                if deliver {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                    wake.notify();
                }
            }
        }
    }
    let mut reg = reg.lock().unwrap();
    if let Some(s) = reg.clients.remove(&key) {
        let _ = s.shutdown(Shutdown::Both);
    }
    if reg.selected.as_deref() == Some(key.as_str()) {
        reg.selected = None;
    }
    drop(reg);
    // 连接状态已变化（客户端断开）：唤醒 UI 立即刷新状态栏。
    wake.notify();
}

/// 打开 TCP 服务端：监听 `0.0.0.0:{port}`（`0` 表示临时端口）。
/// 端口 `<0`/`>65535` → C# 原文错误；绑定失败 → `TCP 服务端启动失败: {e}`。
pub fn open_tcp_server(port: i32) -> Result<TcpServerConn, AppError> {
    if !(0..=65535).contains(&port) {
        return Err(AppError::Other(
            "TCP server port must be between 1 and 65535.".into(),
        ));
    }
    let listener = TcpListener::bind(("0.0.0.0", port as u16))
        .map_err(|e| AppError::Other(format!("TCP 服务端启动失败: {e}")))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| AppError::Other(format!("TCP 服务端启动失败: {e}")))?;
    let bound = listener
        .local_addr()
        .map(|a| a.port())
        .unwrap_or(port as u16);

    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let reg = Arc::new(Mutex::new(Reg {
        listener: Some(listener),
        clients: BTreeMap::new(),
        selected: None,
    }));
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(AtomicU8::new(ST_OPEN));
    let msg = Arc::new(Mutex::new(String::new()));
    let wake = Waker::new();

    thread::Builder::new()
        .name("tcp-server-accept".into())
        .spawn({
            let reg = Arc::clone(&reg);
            let stop = Arc::clone(&stop);
            let wake = wake.clone();
            move || accept_loop(reg, tx, stop, wake)
        })
        .map_err(|e| AppError::Other(format!("spawn tcp-server thread failed: {e}")))?;

    Ok(TcpServerConn {
        port: bound,
        reg,
        status,
        close_msg: msg,
        stop,
        rx,
        wake,
    })
}
