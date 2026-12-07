//! 串口连接（serialport 4.x）：独立读线程（100ms 读超时）→ mpsc；
//! 独立写线程（`serial-tx`）从队列取包后写端口，UI 线程只入队。
//!
//! - 参数映射与 C# `SerialConnection` 对齐（Parity/Stopbits/Flowcontrol 字符串表
//!   同值；serialport 4.x 不支持 Mark/Space 奇偶与 1.5 停止位 → 报错，
//!   DSR/DTR 流控按 C# 惯例映射为 None 中性档）；
//! - DTR/RTS 开串后按 config 设置（pty 无调制解调线，错误忽略）；
//! - 断连检测：读超时返回 Ok(0) 会阻塞满 100ms，而 EOF（pty 主端断开）立即
//!   返回 —— 连续 2 次 <20ms 的 Ok(0) 判为 EOF → Closed；读 Err → Closed；
//!   Windows 真实口拔出表现为读 Err。
//! - 写不出现在 UI 线程：USB 串口驱动在设备不取数据（流控、拔出、固件卡死）
//!   时 `WriteFile` 可超过 `COMMTIMEOUTS` 设置长时间不返回，同步写会让
//!   egui 帧循环停摆、Windows 判为「未响应」。写线程阻塞只影响自己，
//!   按键/paste 立即入队返回。写失败按 C# `SendToPtyAsync` 的 `catch` 语义
//!   处理：超时丢弃本包并记一次日志，其余错误置 Closed。

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use comtool_core::{AppError, SerialParams};
use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::conn::{Conn, ConnStatus};

const ST_CONNECTING: u8 = 0;
const ST_OPEN: u8 = 1;
const ST_CLOSED: u8 = 2;

const READ_CHUNK: usize = 4096;
const READ_TIMEOUT_MS: u64 = 100;
const EOF_FAST_MS: u64 = 20;
/// `close()` 等端口的锁上限：读线程一次持锁不超过 `READ_TIMEOUT_MS`
/// （驱动卡死时不保证），UI 线程不能无限等。
const CLOSE_LOCK_WAIT_MS: u64 = 150;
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

/// 端口锁的有限等待：超时返回 `None`，调用方自行降级（close 用于 UI 线程）。
fn lock_within<T>(mutex: &Mutex<T>, wait: Duration) -> Option<std::sync::MutexGuard<'_, T>> {
    let deadline = Instant::now() + wait;
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Some(guard),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return None;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

pub struct SerialConn {
    port: Arc<Mutex<Option<Box<dyn SerialPort>>>>,
    status: Arc<AtomicU8>,
    close_msg: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    /// 写队列：`tx` 只入队，`serial-tx` 线程负责真正写端口。
    write_tx: Option<mpsc::Sender<Vec<u8>>>,
    rx: mpsc::Receiver<Vec<u8>>,
}

impl Conn for SerialConn {
    fn kind(&self) -> &'static str {
        "serial"
    }

    fn rx(&self) -> &mpsc::Receiver<Vec<u8>> {
        &self.rx
    }

    /// 只入队，不碰端口锁、不做 I/O —— 保证在 egui 帧循环里恒定微秒级返回。
    fn tx(&self, bytes: &[u8]) {
        if bytes.is_empty() || self.status.load(Ordering::SeqCst) != ST_OPEN {
            return;
        }
        if let Some(tx) = &self.write_tx {
            let _ = tx.send(bytes.to_vec());
        }
    }

    /// 硬件断流 250 ms（C# `SendBreakAsync` 同参数）：拉高 break、等待、拉低。
    /// 等待期间不持锁，读线程可继续收数据。
    fn send_break(&self) -> Result<(), String> {
        if self.status.load(Ordering::SeqCst) != ST_OPEN {
            return Err("serial: not connected".to_string());
        }
        {
            let g = self.port.lock().unwrap();
            let port = g.as_ref().ok_or("serial: port closed")?;
            port.set_break()
                .map_err(|e| format!("serial: set break failed: {e}"))?;
        }
        thread::sleep(Duration::from_millis(250));
        let g = self.port.lock().unwrap();
        if let Some(port) = g.as_ref() {
            let _ = port.clear_break();
        }
        Ok(())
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
        // 断开写队列：写线程做完当前包后退出（若它正卡在 WriteFile，只有它
        // 自己等，UI 不等）。
        self.write_tx.take();
        // 取走句柄 → drop 关闭 fd；读线程随后经 stop/EOF 退出。端口锁最多等
        // `CLOSE_LOCK_WAIT_MS`：驱动卡死持锁时放弃取句柄（连接已不可用，
        // 句柄留到进程退出），绝不让 UI 线程无限阻塞。
        if let Some(mut g) = lock_within(&self.port, Duration::from_millis(CLOSE_LOCK_WAIT_MS))
            && let Some(p) = g.take()
        {
            drop(p);
        }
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

fn reader_loop(
    port: Arc<Mutex<Option<Box<dyn SerialPort>>>>,
    tx: mpsc::Sender<Vec<u8>>,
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
        let n = {
            let mut g = port.lock().unwrap();
            match g.as_mut() {
                Some(p) => match p.read(&mut buf) {
                    Ok(n) => n,
                    // 读超时只表示这段时间没有数据，不是断线。Windows 上
                    // `ReadFile` 返回 0 字节时 serialport 报 `TimedOut`
                    // （serialport-4.10.1/src/windows/com.rs 的 `COMPort::read`）；
                    // C# 用 `TimeoutRetryStream` 吞掉 `TimeoutException`
                    // （TimeoutRetryStream.cs:4-16）。不吞掉会在开串约 100ms 后
                    // 误判断线，状态栏显示 `read error: Operation timed out`。
                    Err(e) if is_read_idle(&e) => {
                        drop(g);
                        eof_streak = 0;
                        // 读线程在 100ms 读超时窗口内一直持有端口锁；若超时后
                        // 立即重新加锁，写线程虽被 futex 唤醒，却总在它重新
                        // 持锁之后才轮到，写包可被无限期饿死（按住 Enter 时
                        // 一个字节都发不出去）。每次空闲超时让出 1ms，保证
                        // 已入队的写包拿到锁。空闲时仅 10 次/秒，代价可忽略。
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(e) => {
                        drop(g);
                        close_if_open(status, msg, &format!("read error: {e}"));
                        break;
                    }
                },
                None => {
                    drop(g);
                    break; // close() 已取走句柄
                }
            }
        };
        if n == 0 {
            // 读超时会阻塞满 ~READ_TIMEOUT_MS；EOF（对端断开）立即返回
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
    }
}

/// 写线程：串行消费队列 → 端口。任何一包写失败都不会回到 UI 线程。
///
/// 超时（`TimedOut`/`WouldBlock`）按 C# `SendToPtyAsync` 的 `catch` 语义
/// 丢弃该包并继续，连接保持；其它错误（拔出、句柄失效）置 Closed 并让读
/// 线程退出。设备持续不取数据时最多每 `WRITE_WARN_MS` 记一条日志。
fn writer_loop(
    port: Arc<Mutex<Option<Box<dyn SerialPort>>>>,
    rx: mpsc::Receiver<Vec<u8>>,
    stop: &AtomicBool,
    status: &AtomicU8,
    msg: &Mutex<String>,
) {
    let mut last_warn: Option<Instant> = None;
    while let Ok(bytes) = rx.recv() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let result = {
            let mut g = match port.lock() {
                Ok(g) => g,
                Err(_) => break,
            };
            match g.as_mut() {
                Some(p) => p.write_all(&bytes),
                None => break, // close() 已取走句柄
            }
        };
        let Err(e) = result else { continue };
        if is_read_idle(&e) {
            let now = Instant::now();
            let due = last_warn
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(WRITE_WARN_MS));
            if due {
                last_warn = Some(now);
                eprintln!("serial write timeout, {} byte(s) dropped: {e}", bytes.len());
            }
            continue;
        }
        eprintln!("serial write failed, closing: {e}");
        stop.store(true, Ordering::Relaxed);
        close_if_open(status, msg, &format!("write error: {e}"));
        break;
    }
}

/// 按 C# SerialParams 打开串口。
pub fn open_serial(p: &SerialParams) -> Result<Box<dyn Conn>, AppError> {
    if p.port.trim().is_empty() {
        return Err(AppError::Other("serial: empty port name".into()));
    }
    let mut port = serialport::new(&p.port, p.baudrate)
        .timeout(Duration::from_millis(READ_TIMEOUT_MS))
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

    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let (write_tx, write_rx) = mpsc::channel::<Vec<u8>>();
    let shared = Arc::new(Mutex::new(Some(port)));
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(AtomicU8::new(ST_CONNECTING));
    let msg = Arc::new(Mutex::new(String::new()));
    thread::Builder::new()
        .name("serial-rx".into())
        .spawn({
            let port = Arc::clone(&shared);
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            let msg = Arc::clone(&msg);
            move || reader_loop(port, tx, &stop, &status, &msg)
        })
        .map_err(|e| AppError::Other(format!("spawn serial-rx thread failed: {e}")))?;
    thread::Builder::new()
        .name("serial-tx".into())
        .spawn({
            let port = Arc::clone(&shared);
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            let msg = Arc::clone(&msg);
            move || writer_loop(port, write_rx, &stop, &status, &msg)
        })
        .map_err(|e| AppError::Other(format!("spawn serial-tx thread failed: {e}")))?;
    status.store(ST_OPEN, Ordering::SeqCst);
    Ok(Box::new(SerialConn {
        port: shared,
        status,
        close_msg: msg,
        stop,
        write_tx: Some(write_tx),
        rx,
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

    type SharedPort = Arc<Mutex<Option<Box<dyn SerialPort>>>>;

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
    fn queue_only_conn(status: u8) -> (SerialConn, mpsc::Receiver<Vec<u8>>, SharedPort) {
        let port: SharedPort = Arc::new(Mutex::new(None));
        let (write_tx, write_rx) = mpsc::channel();
        let (_rx_tx, rx) = mpsc::channel();
        (
            SerialConn {
                port: Arc::clone(&port),
                status: Arc::new(AtomicU8::new(status)),
                close_msg: Arc::new(Mutex::new(String::new())),
                stop: Arc::new(AtomicBool::new(false)),
                write_tx: Some(write_tx),
                rx,
            },
            write_rx,
            port,
        )
    }

    /// 读线程持锁期间（最坏情况：驱动卡在 `ReadFile`），`tx` 必须立即返回
    /// 并入队 —— 这是「按键后整窗未响应」的回归测试。
    #[test]
    fn tx_enqueues_without_waiting_for_the_port_lock() {
        let (conn, write_rx, port) = queue_only_conn(ST_OPEN);
        let held = port.lock().unwrap();
        let started = Instant::now();
        conn.tx(&[0x0d]);
        let elapsed = started.elapsed();
        drop(held);
        assert!(
            elapsed < Duration::from_millis(50),
            "tx 在端口锁被占用时阻塞了 {elapsed:?}"
        );
        assert_eq!(write_rx.try_recv().unwrap(), vec![0x0d]);
    }

    /// 非 Open 或空包不入队（与旧行为一致：静默丢弃）。
    #[test]
    fn tx_ignores_closed_connection_and_empty_payload() {
        let (conn, write_rx, _port) = queue_only_conn(ST_CLOSED);
        conn.tx(b"x");
        assert!(write_rx.try_recv().is_err());

        let (conn, write_rx, _port) = queue_only_conn(ST_OPEN);
        conn.tx(b"");
        assert!(write_rx.try_recv().is_err());
        conn.tx(b"a");
        conn.tx(b"b");
        assert_eq!(write_rx.try_recv().unwrap(), b"a".to_vec());
        assert_eq!(write_rx.try_recv().unwrap(), b"b".to_vec());
    }

    /// `close()` 的取锁有上限：锁被长期占用时返回 `None` 而不是挂住调用方。
    #[test]
    fn lock_within_gives_up_when_held() {
        let mutex = Mutex::new(1u8);
        let held = mutex.lock().unwrap();
        let started = Instant::now();
        assert!(lock_within(&mutex, Duration::from_millis(20)).is_none());
        assert!(started.elapsed() >= Duration::from_millis(20));
        drop(held);
        assert_eq!(*lock_within(&mutex, Duration::from_millis(20)).unwrap(), 1);
    }
}
