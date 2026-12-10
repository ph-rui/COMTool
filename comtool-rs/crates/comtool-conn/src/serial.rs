//! 串口连接（serialport 4.x）：独立读线程（20ms 读超时）→ mpsc；
//! 独立写线程（`serial-tx`）从队列取包后写端口，UI 线程只入队。
//!
//! - 参数映射与 C# `SerialConnection` 对齐（Parity/Stopbits/Flowcontrol 字符串表
//!   同值；serialport 4.x 不支持 Mark/Space 奇偶与 1.5 停止位 → 报错，
//!   DSR/DTR 流控按 C# 惯例映射为 None 中性档）；
//! - DTR/RTS 开串后按 config 设置（pty 无调制解调线，错误忽略）；
//! - 读写各持一个 `try_clone()` 句柄，稳态不共用端口锁。此前读线程在
//!   读超时窗口内一直持锁，写线程（按键）只能排队；输出越密，按键
//!   越容易被压后。克隆句柄在 Windows 走 `DuplicateHandle`，在 Unix 走
//!   `F_DUPFD_CLOEXEC`，两端都支持。
//! - 读超时取 20ms，而不是 C# 的 `ReadTimeout=500`。同一端口上挂起的阻塞读
//!   会让写排队等待读窗口结束：实测（CH344，115200，i.MX95 控制台）后台挂
//!   一个 500ms 阻塞读时，1 KiB 写要 505ms、12 B 写要 419ms；只写时 1 KiB
//!   写 3.5ms。ZMODEM 每收一个 1 KiB 子包要等一次 ZACK，读窗口若为 500ms，
//!   速率就掉到 0.9KB/s。20ms 下写等待不超过一个读窗口。
//! - 读、写句柄无法设不同超时：`serialport` 的 `set_timeout` 在 Windows 把
//!   `ReadTotalTimeoutConstant` 与 `WriteTotalTimeoutConstant` 设为同一值
//!   （`windows/com.rs:272-289`），而 `DuplicateHandle` 克隆出的句柄共享同一
//!   份 `COMMTIMEOUTS` —— 实测写句柄设 5000ms 后，读阻塞时长也变成 5001ms。
//!   因此读写都用 20ms。写超时到期时 `WriteFile` 返回已写字节数而不是失败，
//!   `write_all` 会续写剩余部分，低波特率下 1 KiB 数据块只是分成几次写入。
//! - 断连检测：读超时返回 Err(TimedOut)，EOF（pty 主端断开）立即返回 Ok(0)
//!   —— 连续 2 次 <20ms 的 Ok(0) 判为 EOF → Closed；读 Err → Closed；
//!   Windows 真实口拔出表现为读 Err。
//! - 写不出现在 UI 线程：USB 串口驱动在设备不取数据（流控、拔出、固件卡死）
//!   时 `WriteFile` 可超过 `COMMTIMEOUTS` 设置长时间不返回，同步写会让
//!   egui 帧循环停摆、Windows 判为「未响应」。写线程阻塞只影响自己，
//!   按键/paste 立即入队返回。写失败按 C# `SendToPtyAsync` 的 `catch` 语义
//!   处理：超时丢弃当前包剩余分片并记一次日志，其余错误置 Closed。
//! - Break 也交给写线程执行（拉高、250ms、拉低），UI 线程不再为此挂起。

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use comtool_core::{AppError, SerialParams};
use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::conn::{Conn, ConnStatus, Waker};

const ST_CONNECTING: u8 = 0;
const ST_OPEN: u8 = 1;
const ST_CLOSED: u8 = 2;

const READ_CHUNK: usize = 4096;
/// 端口读、写共用的超时。取 20ms 的原因见模块注释：同一端口上挂起的阻塞读
/// 会让写等待读窗口结束，500ms 会把 ZMODEM 拖到 0.9KB/s。
const PORT_TIMEOUT_MS: u64 = 20;
/// 写包时允许「完全没有进展」的总时长。与 C# `WriteTimeout=5000` 同量级；
/// 一次写与一个读窗口同为 20ms，可能正好一个字节都没写出去（`WriteZero`），
/// 这不是断线，等读窗口过去重试即可。
const WRITE_STALL_MS: u64 = 5000;
const EOF_FAST_MS: u64 = 20;
/// 硬件 Break 的保持时长（C# `SendBreakAsync` 同参数）。
const BREAK_HOLD_MS: u64 = 250;
/// 写超时日志的最小间隔（设备持续不取数据时避免刷屏）。
const WRITE_WARN_MS: u64 = 2000;

fn parity(s: &str) -> Result<Parity, AppError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "none" => Ok(Parity::None),
        "odd" => Ok(Parity::Odd),
        "even" => Ok(Parity::Even),
        // serialport 4.x 枚举无 Mark/Space（C# 侧支持）
        other => Err(AppError::Other(format!(
            "parity '{other}' unsupported (serialport crate)"
        ))),
    }
}

fn stop_bits(s: &str) -> Result<StopBits, AppError> {
    match s.trim() {
        "1" => Ok(StopBits::One),
        "2" => Ok(StopBits::Two),
        // serialport 4.x 枚举无 1.5 停止位
        other => Err(AppError::Other(format!(
            "stopbits '{other}' unsupported (serialport crate)"
        ))),
    }
}

fn flowcontrol(s: &str) -> FlowControl {
    // 与 C# ParseHandshake 同表：XON/XOFF→Software，RTS/CTS→Hardware，
    // DSR/DTR→None（中性档，避免隐式开启无关流控）
    match s.trim().to_ascii_uppercase().as_str() {
        "XON/XOFF" | "XONXOFF" | "SOFTWARE" => FlowControl::Software,
        "RTS/CTS" | "RTSCTS" | "HARDWARE" => FlowControl::Hardware,
        _ => FlowControl::None,
    }
}

fn close_if_open(status: &AtomicU8, msg: &Mutex<String>, m: &str) {
    if status.load(Ordering::SeqCst) == ST_OPEN {
        *msg.lock().unwrap() = m.to_string();
        status.store(ST_CLOSED, Ordering::SeqCst);
    }
}

/// 写线程命令：普通字节包或硬件 Break。
enum Outbound {
    Bytes(Vec<u8>),
    Break,
}

impl PartialEq for Outbound {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Outbound::Bytes(a), Outbound::Bytes(b)) => a == b,
            (Outbound::Break, Outbound::Break) => true,
            _ => false,
        }
    }
}

impl std::fmt::Debug for Outbound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Outbound::Bytes(b) => f.debug_tuple("Bytes").field(b).finish(),
            Outbound::Break => f.write_str("Break"),
        }
    }
}

pub struct SerialConn {
    status: Arc<AtomicU8>,
    close_msg: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    /// 写队列：`tx` 只入队，`serial-tx` 线程负责真正写端口。
    write_tx: Option<mpsc::Sender<Outbound>>,
    rx: mpsc::Receiver<Vec<u8>>,
    wake: Waker,
}

impl Conn for SerialConn {
    fn kind(&self) -> &'static str {
        "serial"
    }

    fn rx(&self) -> &mpsc::Receiver<Vec<u8>> {
        &self.rx
    }

    fn waker(&self) -> Option<&Waker> {
        Some(&self.wake)
    }

    /// 只入队，不做 I/O —— 保证在 egui 帧循环里恒定微秒级返回。
    fn tx(&self, bytes: &[u8]) {
        if bytes.is_empty() || self.status.load(Ordering::SeqCst) != ST_OPEN {
            return;
        }
        if let Some(tx) = &self.write_tx {
            let _ = tx.send(Outbound::Bytes(bytes.to_vec()));
        }
    }

    /// 硬件断流交给写线程：拉高 break、保持 250ms、拉低，UI 线程只入队。
    /// 与普通字节共用同一条队列，顺序与用户操作一致。
    fn send_break(&self) -> Result<(), String> {
        if self.status.load(Ordering::SeqCst) != ST_OPEN {
            return Err("serial: not connected".to_string());
        }
        match &self.write_tx {
            Some(tx) => tx
                .send(Outbound::Break)
                .map_err(|_| "serial: writer stopped".to_string()),
            None => Err("serial: port closed".to_string()),
        }
    }

    fn status(&self) -> ConnStatus {
        match self.status.load(Ordering::SeqCst) {
            ST_OPEN => ConnStatus::Open,
            ST_CLOSED => ConnStatus::Closed(self.close_msg.lock().unwrap().clone()),
            _ => ConnStatus::Connecting,
        }
    }

    fn close(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // 断开写队列：写线程做完当前命令后退出。读线程最多再等一次 100ms
        // 读超时就退出；两个句柄都 drop 后端口才真正关闭。UI 线程不等。
        self.write_tx.take();
        close_if_open(&self.status, &self.close_msg, "closed");
    }
}

/// 读超时/暂时不可读：`serialport` 在 Windows 超时返回 `TimedOut`，在部分
/// 平台可能返回 `WouldBlock` 或 `Interrupted`。这些都表示“稍后再读”，
/// 不是端口断开。
fn is_read_idle(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::Interrupted
    )
}

/// 写窗口内一个字节都没写出去：`write_all` 会报 `WriteZero`。与读超时同样
/// 属于「端口暂时忙」，不是断线。
fn is_write_idle(e: &std::io::Error) -> bool {
    is_read_idle(e) || e.kind() == std::io::ErrorKind::WriteZero
}

/// 反复调用 `write` 直到整包写完；某个窗口零进展时累计等待，超过
/// `stall_limit` 才判失败。
///
/// Windows 上读、写超时是同一个值（20ms），而读线程几乎一直在等窗口：
/// 写可能整段落在读窗口里，`WriteFile` 到期时一个字节都没写出去。
/// C# 的 `WriteTimeout=5000` 没有这个问题；这里用「无进展累计 5s 才判
/// 失败」达到同样的效果，期间每个窗口都重试剩余字节。
fn write_packet_with<F>(mut write: F, buf: &[u8], stall_limit: Duration) -> std::io::Result<()>
where
    F: FnMut(&[u8]) -> std::io::Result<usize>,
{
    let mut off = 0usize;
    let mut stalled = Duration::ZERO;
    while off < buf.len() {
        let t0 = Instant::now();
        let progress = match write(&buf[off..]) {
            Ok(n) => n,
            Err(e) if is_write_idle(&e) => 0,
            Err(e) => return Err(e),
        };
        off += progress.min(buf.len() - off);
        if progress > 0 {
            stalled = Duration::ZERO;
            continue;
        }
        let waited = t0.elapsed();
        stalled += waited;
        if stalled >= stall_limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "write made no progress",
            ));
        }
        if waited < Duration::from_millis(1) {
            thread::sleep(Duration::from_millis(1));
        }
    }
    Ok(())
}

/// 端口句柄：克隆成功时读、写线程各持一个独占句柄，稳态不共用锁；
/// 不支持克隆的平台退回共享句柄（互斥锁保护，读写串行），仅作兜底。
enum PortHandle {
    Owned(Box<dyn SerialPort>),
    Shared(Arc<Mutex<Option<Box<dyn SerialPort>>>>),
}

impl PortHandle {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            PortHandle::Owned(p) => p.read(buf),
            PortHandle::Shared(s) => match s.lock().unwrap().as_mut() {
                Some(p) => p.read(buf),
                None => Err(std::io::Error::from(std::io::ErrorKind::NotConnected)),
            },
        }
    }

    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            PortHandle::Owned(p) => p.write(buf),
            PortHandle::Shared(s) => match s.lock().unwrap().as_mut() {
                Some(p) => p.write(buf),
                None => Err(std::io::Error::from(std::io::ErrorKind::NotConnected)),
            },
        }
    }

    /// 写完整个包，容忍写窗口到期时的部分写入/零写入。
    fn write_packet(&mut self, buf: &[u8]) -> std::io::Result<()> {
        write_packet_with(
            |chunk| self.write(chunk),
            buf,
            Duration::from_millis(WRITE_STALL_MS),
        )
    }

    fn set_break(&mut self) -> Result<(), String> {
        match self {
            PortHandle::Owned(p) => p.set_break().map_err(|e| e.to_string()),
            PortHandle::Shared(s) => match s.lock().unwrap().as_mut() {
                Some(p) => p.set_break().map_err(|e| e.to_string()),
                None => Err("serial: port closed".to_string()),
            },
        }
    }

    fn clear_break(&mut self) -> Result<(), String> {
        match self {
            PortHandle::Owned(p) => p.clear_break().map_err(|e| e.to_string()),
            PortHandle::Shared(s) => match s.lock().unwrap().as_mut() {
                Some(p) => p.clear_break().map_err(|e| e.to_string()),
                None => Err("serial: port closed".to_string()),
            },
        }
    }
}

fn reader_loop(
    mut port: PortHandle,
    tx: mpsc::Sender<Vec<u8>>,
    wake: &Waker,
    stop: &AtomicBool,
    status: &AtomicU8,
    msg: &Mutex<String>,
) {
    let mut buf = [0u8; READ_CHUNK];
    let mut eof_streak = 0usize;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let t0 = Instant::now();
        let n = match port.read(&mut buf) {
            Ok(n) => n,
            // 读超时只表示这段时间没有数据，不是断线。Windows 上
            // `ReadFile` 返回 0 字节时 serialport 报 `TimedOut`
            // （serialport-4.10.1/src/windows/com.rs 的 `COMPort::read`）；
            // C# 用 `TimeoutRetryStream` 吞掉 `TimeoutException`
            // （TimeoutRetryStream.cs:4-16）。不吞掉会在开串约 100ms 后
            // 误判断线。
            Err(e) if is_read_idle(&e) => {
                eof_streak = 0;
                continue;
            }
            Err(e) => {
                close_if_open(status, msg, &format!("read error: {e}"));
                break;
            }
        };
        if n == 0 {
            // 读超时会阻塞满 ~PORT_TIMEOUT_MS；EOF（对端断开）立即返回
            if t0.elapsed().as_millis() < u128::from(EOF_FAST_MS) {
                eof_streak += 1;
                if eof_streak >= 2 {
                    close_if_open(status, msg, "peer disconnected (EOF)");
                    break;
                }
            } else {
                eof_streak = 0;
            }
            continue;
        }
        eof_streak = 0;
        if tx.send(buf[..n].to_vec()).is_err() {
            break; // 接收端已销毁（app 退出）
        }
        wake.notify();
    }
    // 连接状态已变化（断线/关闭）：唤醒 UI 立即刷新状态栏。
    wake.notify();
}

/// 写线程：串行消费队列 → 端口。任何一包写失败都不会回到 UI 线程。
///
/// 整个包一次写入，不做分片：分片会让每个 `WriteFile` 都等一个读窗口，
/// 115200 下反而把 1 KiB 的 ZMODEM 数据块拖慢。
///
/// 超时（`TimedOut`/`WouldBlock`）按 C# `SendToPtyAsync` 的 `catch` 语义丢弃
/// 当前包并继续，连接保持；其它错误（拔出、句柄失效）置 Closed 并让读线程
/// 退出。设备持续不取数据时最多每 `WRITE_WARN_MS` 记一条日志。
///
/// `Break` 与普通包共用队列：写线程负责拉高、保持 `BREAK_HOLD_MS`、拉低，
/// 期间 UI 线程与读线程都不受影响。
fn writer_loop(
    mut port: PortHandle,
    rx: mpsc::Receiver<Outbound>,
    stop: &AtomicBool,
    status: &AtomicU8,
    msg: &Mutex<String>,
) {
    let mut last_warn: Option<Instant> = None;
    while let Ok(cmd) = rx.recv() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let bytes = match cmd {
            Outbound::Break => {
                if let Err(e) = port.set_break() {
                    eprintln!("serial break failed: {e}");
                }
                thread::sleep(Duration::from_millis(BREAK_HOLD_MS));
                if let Err(e) = port.clear_break() {
                    eprintln!("serial clear break failed: {e}");
                }
                continue;
            }
            Outbound::Bytes(bytes) => bytes,
        };
        if let Err(e) = port.write_packet(&bytes) {
            if is_write_idle(&e) {
                let now = Instant::now();
                let due = last_warn
                    .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(WRITE_WARN_MS));
                if due {
                    last_warn = Some(now);
                    eprintln!(
                        "serial write timeout, dropping packet of {} byte(s): {e}",
                        bytes.len()
                    );
                }
                continue;
            }
            eprintln!("serial write failed, closing: {e}");
            stop.store(true, Ordering::Relaxed);
            close_if_open(status, msg, &format!("write error: {e}"));
            break;
        }
    }
}

/// 按 C# SerialParams 打开串口。
pub fn open_serial(p: &SerialParams) -> Result<Box<dyn Conn>, AppError> {
    if p.port.trim().is_empty() {
        return Err(AppError::Other("serial: empty port name".into()));
    }
    let mut port = serialport::new(&p.port, p.baudrate)
        .timeout(Duration::from_millis(PORT_TIMEOUT_MS))
        .data_bits(
            DataBits::try_from(p.bytesize)
                .map_err(|_| AppError::Other(format!("bytesize {} invalid", p.bytesize)))?,
        )
        .stop_bits(stop_bits(&p.stopbits)?)
        .parity(parity(&p.parity)?)
        .flow_control(flowcontrol(&p.flowcontrol))
        .dtr_on_open(p.dtr)
        .open()
        .map_err(|e| AppError::Other(format!("open serial {} failed: {}", p.port, e)))?;
    // RTS 无 on-open 选项，开串后按 config 设置（pty 无调制解调线，忽略错误）
    let _ = port.write_request_to_send(p.rts);

    // 读线程用克隆句柄：与写线程各持一个，稳态读写不共用互斥锁。克隆失败
    // （少数平台/驱动不支持）时退回共享句柄的旧路径，不因优化拒绝连接。
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let (write_tx, write_rx) = mpsc::channel::<Outbound>();
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(AtomicU8::new(ST_CONNECTING));
    let msg = Arc::new(Mutex::new(String::new()));
    let wake = Waker::new();
    let (reader_port, writer_port) = match port.try_clone() {
        Ok(clone) => (PortHandle::Owned(clone), PortHandle::Owned(port)),
        Err(e) => {
            eprintln!("serial: try_clone failed, falling back to shared handle: {e}");
            let shared = Arc::new(Mutex::new(Some(port)));
            (
                PortHandle::Shared(Arc::clone(&shared)),
                PortHandle::Shared(shared),
            )
        }
    };
    thread::Builder::new()
        .name("serial-rx".into())
        .spawn({
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            let msg = Arc::clone(&msg);
            let wake = wake.clone();
            move || reader_loop(reader_port, tx, &wake, &stop, &status, &msg)
        })
        .map_err(|e| AppError::Other(format!("spawn serial-rx thread failed: {e}")))?;
    thread::Builder::new()
        .name("serial-tx".into())
        .spawn({
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            let msg = Arc::clone(&msg);
            move || writer_loop(writer_port, write_rx, &stop, &status, &msg)
        })
        .map_err(|e| AppError::Other(format!("spawn serial-tx thread failed: {e}")))?;
    status.store(ST_OPEN, Ordering::SeqCst);
    Ok(Box::new(SerialConn {
        status,
        close_msg: msg,
        stop,
        write_tx: Some(write_tx),
        rx,
        wake,
    }))
}

fn port_type_str(t: &serialport::SerialPortType) -> &'static str {
    match t {
        serialport::SerialPortType::UsbPort(_) => "usb",
        serialport::SerialPortType::PciPort => "pci",
        serialport::SerialPortType::BluetoothPort => "bluetooth",
        serialport::SerialPortType::Unknown => "unknown",
    }
}

/// 端口描述：C# 取 SetupAPI `SPDRP_FRIENDLYNAME`（如
/// `USB-SERIAL CH340 (COM202)`，`SerialPortCatalog.cs:210-240`）。
/// `serialport` 的 `UsbPortInfo.product` 正是该值；缺失时退回厂商名，
/// 最后退回端口类型（`usb` 等）。
fn port_description(t: &serialport::SerialPortType) -> String {
    if let serialport::SerialPortType::UsbPort(info) = t {
        for value in [info.product.as_deref(), info.manufacturer.as_deref()] {
            let label = value.unwrap_or("").trim();
            if !label.is_empty()
                && !label.eq_ignore_ascii_case("n/a")
                && !label.eq_ignore_ascii_case("none")
                && !label.eq_ignore_ascii_case("unknown")
            {
                return label.to_string();
            }
        }
    }
    port_type_str(t).to_string()
}

/// 枚举串口 (name, 描述)；失败返回空表。
pub fn list_serial_ports() -> Vec<(String, String)> {
    try_list_serial_ports().unwrap_or_default()
}

/// 枚举串口；失败返回错误，供调用方区分「扫描失败」与「没有串口」。
/// C# `SerialPortCatalog.Scan()` 的 `Success` 对等：失败时保留旧端口表与会话。
pub fn try_list_serial_ports() -> Result<Vec<(String, String)>, String> {
    match serialport::available_ports() {
        Ok(infos) => Ok(infos
            .iter()
            .map(|i| (i.port_name.clone(), port_description(&i.port_type)))
            .collect()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn io_err(kind: std::io::ErrorKind) -> std::io::Error {
        std::io::Error::new(kind, "test")
    }

    /// Windows 串口空闲 100ms 后的 `TimedOut` 必须视为“暂时没数据”。
    #[test]
    fn read_timeout_is_idle_not_disconnect() {
        assert!(is_read_idle(&io_err(std::io::ErrorKind::TimedOut)));
        assert!(is_read_idle(&io_err(std::io::ErrorKind::WouldBlock)));
        assert!(is_read_idle(&io_err(std::io::ErrorKind::Interrupted)));
    }

    /// 设备被拔除等错误仍应判为断线。
    #[test]
    fn device_errors_still_close() {
        assert!(!is_read_idle(&io_err(std::io::ErrorKind::BrokenPipe)));
        assert!(!is_read_idle(&io_err(std::io::ErrorKind::PermissionDenied)));
        assert!(!is_read_idle(&io_err(std::io::ErrorKind::NotFound)));
    }

    /// 构造一个只有写队列、没有真实端口的连接（写线程不启动）。
    fn queue_only_conn(status: u8) -> (SerialConn, mpsc::Receiver<Outbound>) {
        let (write_tx, write_rx) = mpsc::channel();
        let (_rx_tx, rx) = mpsc::channel();
        (
            SerialConn {
                status: Arc::new(AtomicU8::new(status)),
                close_msg: Arc::new(Mutex::new(String::new())),
                stop: Arc::new(AtomicBool::new(false)),
                write_tx: Some(write_tx),
                rx,
                wake: Waker::new(),
            },
            write_rx,
        )
    }

    /// `tx` 只入队、不碰端口：UI 帧循环中必须立即返回。
    #[test]
    fn tx_enqueues_without_touching_the_port() {
        let (conn, write_rx) = queue_only_conn(ST_OPEN);
        let started = Instant::now();
        conn.tx(&[0x0d]);
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_millis(50), "tx 阻塞了 {elapsed:?}");
        assert_eq!(write_rx.try_recv().unwrap(), Outbound::Bytes(vec![0x0d]));
    }

    /// Break 也走写队列，且与普通字节保持先后顺序。
    #[test]
    fn send_break_enqueues_on_the_write_queue() {
        let (conn, write_rx) = queue_only_conn(ST_OPEN);
        conn.tx(b"a");
        conn.send_break().unwrap();
        assert_eq!(write_rx.try_recv().unwrap(), Outbound::Bytes(b"a".to_vec()));
        assert_eq!(write_rx.try_recv().unwrap(), Outbound::Break);
    }

    /// 部分写入要续写剩余字节，顺序与内容不变。
    #[test]
    fn write_packet_continues_partial_writes() {
        let mut out = Vec::new();
        write_packet_with(
            |chunk| {
                let n = chunk.len().min(3);
                out.extend_from_slice(&chunk[..n]);
                Ok(n)
            },
            b"0123456789",
            Duration::from_millis(200),
        )
        .unwrap();
        assert_eq!(out, b"0123456789");
    }

    /// 一个写窗口零进展（读窗口占住端口）不应失败，下一窗口继续。
    #[test]
    fn write_packet_retries_after_zero_progress() {
        let mut calls = 0;
        let mut out = Vec::new();
        write_packet_with(
            |chunk| {
                calls += 1;
                if calls == 1 {
                    return Ok(0);
                }
                out.extend_from_slice(chunk);
                Ok(chunk.len())
            },
            b"abc",
            Duration::from_millis(200),
        )
        .unwrap();
        assert_eq!(out, b"abc");
        assert_eq!(calls, 2);
    }

    /// 超时错误与 `WriteZero` 都按「暂时写不出去」重试，其它错误立即上报。
    #[test]
    fn write_packet_classifies_idle_and_fatal_errors() {
        let mut calls = 0;
        write_packet_with(
            |_| {
                calls += 1;
                if calls == 1 {
                    Err(std::io::Error::from(std::io::ErrorKind::TimedOut))
                } else if calls == 2 {
                    Err(std::io::Error::from(std::io::ErrorKind::WriteZero))
                } else {
                    Ok(3)
                }
            },
            b"abc",
            Duration::from_millis(200),
        )
        .unwrap();
        assert_eq!(calls, 3);

        let err = write_packet_with(
            |_| Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)),
            b"abc",
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
    }

    /// 持续零进展超过上限时报超时，而不是死循环。
    #[test]
    fn write_packet_gives_up_after_stall_limit() {
        let err = write_packet_with(|_| Ok(0), b"abc", Duration::from_millis(5)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
    }

    /// 非 Open 或空包不入队（与旧行为一致：静默丢弃）。
    #[test]
    fn tx_ignores_closed_connection_and_empty_payload() {
        let (conn, write_rx) = queue_only_conn(ST_CLOSED);
        conn.tx(b"x");
        assert!(write_rx.try_recv().is_err());

        let (conn, write_rx) = queue_only_conn(ST_OPEN);
        conn.tx(b"");
        assert!(write_rx.try_recv().is_err());
        conn.tx(b"a");
        conn.tx(b"b");
        assert_eq!(write_rx.try_recv().unwrap(), Outbound::Bytes(b"a".to_vec()));
        assert_eq!(write_rx.try_recv().unwrap(), Outbound::Bytes(b"b".to_vec()));
    }
}
