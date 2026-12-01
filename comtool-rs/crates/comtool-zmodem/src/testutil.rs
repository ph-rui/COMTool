//! 测试辅助：把两个 `Io` 对接，模拟一条全双工链路。

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::io::Io;

/// 返回的两端各自写入的字节会出现在对方队列里。
pub fn wire() -> (Io, Io) {
    let (a, a_out) = Io::new();
    let (b, b_out) = Io::new();
    forward(a_out, b.clone());
    forward(b_out, a.clone());
    (a, b)
}

fn forward(rx: mpsc::Receiver<Vec<u8>>, destination: Io) {
    thread::spawn(move || {
        for chunk in rx {
            destination.feed(&chunk);
        }
    });
}

pub fn wait_until(mut predicate: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if predicate() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    predicate()
}
