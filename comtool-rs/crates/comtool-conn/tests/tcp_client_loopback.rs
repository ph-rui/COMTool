//! M2-WP3 T4：TCP 客户端回环测试（连接、回显、断线自动重连、错误文案）。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use comtool_conn::{open_tcp_client, Conn, ConnStatus, TcpClientOptions};

fn wait_rx(conn: &dyn Conn, needle: &[u8], ms: u64) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut got = Vec::new();
    while Instant::now() < deadline {
        if let Ok(chunk) = conn.rx().try_recv() {
            got.extend_from_slice(&chunk);
            if got.windows(needle.len()).any(|w| w == needle) {
                return got;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    got
}

fn spawn_echo_once() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            let mut buf = [0u8; 16];
            if let Ok(n) = s.read(&mut buf) {
                let _ = s.write_all(&buf[..n]);
            }
        }
    });
    port
}

#[test]
fn echo_roundtrip_and_status() {
    let port = spawn_echo_once();
    let mut c = open_tcp_client(&TcpClientOptions {
        host: "127.0.0.1".into(),
        port: port as i32,
        auto_reconnect: false,
        reconnect_interval: Duration::from_millis(100),
        timeout: Duration::from_secs(2),
    })
    .unwrap();
    assert_eq!(c.status(), ConnStatus::Open);
    assert_eq!(
        c.status_line().as_deref(),
        Some(format!("已连接 127.0.0.1:{port}").as_str())
    );
    c.tx(b"PING");
    assert_eq!(wait_rx(&c, b"PING", 2000), b"PING");
    c.close();
    assert!(matches!(c.status(), ConnStatus::Closed(_)));
}

#[test]
fn reconnects_after_server_close() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut a, _)) = l.accept() {
            let _ = a.write_all(b"one");
        }
        if let Ok((mut b, _)) = l.accept() {
            let _ = b.write_all(b"two");
        }
    });
    let mut c = open_tcp_client(&TcpClientOptions {
        host: "127.0.0.1".into(),
        port: port as i32,
        auto_reconnect: true,
        reconnect_interval: Duration::from_millis(100),
        timeout: Duration::from_secs(2),
    })
    .unwrap();
    let got = wait_rx(&c, b"two", 5000);
    assert!(got.windows(3).any(|w| w == b"one"));
    assert!(got.windows(3).any(|w| w == b"two"));
    c.close();
}

#[test]
fn connect_failure_message() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let err = open_tcp_client(&TcpClientOptions {
        host: "127.0.0.1".into(),
        port: port as i32,
        auto_reconnect: false,
        reconnect_interval: Duration::from_millis(100),
        timeout: Duration::from_millis(500),
    })
    .err()
    .unwrap()
    .to_string();
    assert!(err.contains("TCP 连接失败"), "{err}");
    let err = open_tcp_client(&TcpClientOptions {
        host: "  ".into(),
        port: 1,
        auto_reconnect: false,
        reconnect_interval: Duration::from_millis(100),
        timeout: Duration::from_millis(100),
    })
    .err()
    .unwrap()
    .to_string();
    assert_eq!(err, "TCP target host must not be empty.");
}
