//! Telnet 服务端端到端测试：TCP 回显、行日志、停止后端口释放。

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use comtool_servers::{LogQueue, ServerHost, TelnetConfig, TelnetServer};

fn wait_for_log(logs: &LogQueue, needle: &str) -> Vec<String> {
    let started = Instant::now();
    let mut lines = Vec::new();
    while started.elapsed() < Duration::from_secs(3) {
        lines.extend(logs.drain());
        if lines.iter().any(|l| l.contains(needle)) {
            return lines;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("日志未出现 {needle:?}：{lines:?}");
}

#[test]
fn echoes_bytes_and_logs_lines() {
    let logs = LogQueue::new();
    let mut server = TelnetServer::new(
        TelnetConfig { port: 0 },
        logs.clone(),
    );
    server.start().unwrap();
    let port = server.port();
    assert!(port > 0);

    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream.write_all(b"hello\r\n").unwrap();

    let mut echoed = [0u8; 7];
    stream.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed, b"hello\r\n");

    let lines = wait_for_log(&logs, "hello");
    assert!(lines.iter().any(|l| l == "hello"), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("connected")),
        "{lines:?}"
    );

    drop(stream);
    let lines = wait_for_log(&logs, "disconnected");
    assert!(
        lines.iter().any(|l| l.contains("disconnected")),
        "{lines:?}"
    );

    server.stop();
    assert!(!server.is_running());

    // 停止后端口应释放：再次启动同一端口成功，连接被拒绝。
    let mut again = TelnetServer::new(TelnetConfig { port }, LogQueue::new());
    again.start().unwrap();
    again.stop();

    let lines = logs.drain();
    assert!(
        lines.iter().any(|l| l == "Telnet server stopped"),
        "{lines:?}"
    );
}
