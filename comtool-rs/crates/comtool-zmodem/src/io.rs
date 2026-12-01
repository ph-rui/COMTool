//! 阻塞字节队列：传输线程与 UI 线程之间的数据面。
//!
//! 对应 C# `ZmodemIo`。入站字节由 `feed` 放入，引擎侧用带超时的 `read_some` /
//! `read_exactly` 取走；出站字节经 `write` 送往 `mpsc`，由 UI 每帧取走写到连接。
//! `cancel` 唤醒所有阻塞读，之后的 `feed` 静默丢弃、`write` 返回中止错误。

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::codec::ZError;

struct IoInner {
    queue: VecDeque<u8>,
    cancelled: bool,
}

struct IoShared {
    inner: Mutex<IoInner>,
    signal: Condvar,
    out: mpsc::Sender<Vec<u8>>,
}

#[derive(Clone)]
pub struct Io {
    shared: Arc<IoShared>,
}

impl Io {
    /// 返回（引擎侧 Io，UI 侧出站字节接收端）。
    pub fn new() -> (Io, mpsc::Receiver<Vec<u8>>) {
        let (out, out_rx) = mpsc::channel();
        let io = Io {
            shared: Arc::new(IoShared {
                inner: Mutex::new(IoInner {
                    queue: VecDeque::new(),
                    cancelled: false,
                }),
                signal: Condvar::new(),
                out,
            }),
        };
        (io, out_rx)
    }

    pub fn feed(&self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let mut inner = self.lock();
        if inner.cancelled {
            return;
        }
        inner.queue.extend(data.iter().copied());
        drop(inner);
        self.shared.signal.notify_all();
    }

    /// 最多返回 `max` 字节；`timeout` 为 `None` 时永久阻塞。
    pub fn read_some(&self, max: usize, timeout: Option<Duration>) -> Result<Vec<u8>, ZError> {
        if max == 0 {
            return Ok(Vec::new());
        }
        self.wait_for(1, timeout)?;
        let mut inner = self.lock();
        let count = max.min(inner.queue.len());
        Ok(inner.queue.drain(..count).collect())
    }

    pub fn read_exactly(&self, size: usize, timeout: Option<Duration>) -> Result<Vec<u8>, ZError> {
        if size == 0 {
            return Ok(Vec::new());
        }
        self.wait_for(size, timeout)?;
        let mut inner = self.lock();
        Ok(inner.queue.drain(..size).collect())
    }

    pub fn drain(&self) -> Vec<u8> {
        let mut inner = self.lock();
        inner.queue.drain(..).collect()
    }

    pub fn write(&self, data: &[u8]) -> Result<(), ZError> {
        if data.is_empty() {
            return Ok(());
        }
        if self.is_cancelled() {
            return Err(ZError::Abort("ZMODEM transfer cancelled".into()));
        }
        self.shared
            .out
            .send(data.to_vec())
            .map_err(|_| ZError::Io("ZMODEM output channel closed".into()))
    }

    pub fn cancel(&self) {
        let mut inner = self.lock();
        inner.cancelled = true;
        inner.queue.clear();
        drop(inner);
        self.shared.signal.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    fn wait_for(&self, minimum: usize, timeout: Option<Duration>) -> Result<(), ZError> {
        let deadline = timeout.map(|value| Instant::now() + value);
        let mut inner = self.lock();
        loop {
            if inner.cancelled {
                return Err(ZError::Abort("ZMODEM transfer cancelled".into()));
            }
            if inner.queue.len() >= minimum {
                return Ok(());
            }
            match deadline {
                None => {
                    inner = self
                        .shared
                        .signal
                        .wait(inner)
                        .unwrap_or_else(|e| e.into_inner());
                }
                Some(deadline) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(ZError::Timeout("timed out waiting for ZMODEM data".into()));
                    }
                    let wait = deadline - now;
                    let (guard, _) = self
                        .shared
                        .signal
                        .wait_timeout(inner, wait)
                        .unwrap_or_else(|e| e.into_inner());
                    inner = guard;
                }
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, IoInner> {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_some_and_exactly() {
        let (io, _out) = Io::new();
        io.feed(b"abcdef");
        assert_eq!(
            io.read_some(4, Some(Duration::from_secs(1))).unwrap(),
            b"abcd"
        );
        assert_eq!(
            io.read_exactly(2, Some(Duration::from_secs(1))).unwrap(),
            b"ef"
        );
    }

    #[test]
    fn read_some_returns_partial_data() {
        let (io, _out) = Io::new();
        io.feed(b"ab");
        assert_eq!(
            io.read_some(10, Some(Duration::from_secs(1))).unwrap(),
            b"ab"
        );
    }

    #[test]
    fn timeout_and_cancel() {
        let (io, _out) = Io::new();
        let err = io
            .read_some(1, Some(Duration::from_millis(20)))
            .unwrap_err();
        assert!(matches!(err, ZError::Timeout(_)));

        let io2 = io.clone();
        let thread = std::thread::spawn(move || io2.read_exactly(1, None));
        std::thread::sleep(Duration::from_millis(20));
        io.cancel();
        assert!(matches!(thread.join().unwrap(), Err(ZError::Abort(_))));
    }

    #[test]
    fn writes_go_to_out_channel() {
        let (io, out) = Io::new();
        io.write(b"xyz").unwrap();
        assert_eq!(out.recv_timeout(Duration::from_secs(1)).unwrap(), b"xyz");
        io.cancel();
        assert!(matches!(io.write(b"z"), Err(ZError::Abort(_))));
    }

    #[test]
    fn feed_after_cancel_is_dropped() {
        let (io, _out) = Io::new();
        io.cancel();
        io.feed(b"abc");
        assert!(io.drain().is_empty());
        assert!(io.is_cancelled());
    }

    #[test]
    fn zero_length_reads_do_not_block() {
        let (io, _out) = Io::new();
        assert!(io.read_some(0, None).unwrap().is_empty());
        assert!(io.read_exactly(0, None).unwrap().is_empty());
    }
}
