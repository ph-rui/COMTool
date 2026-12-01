//! M2-WP3 T7：Telnet 握手、提示符自动登录、数据回显集成测试。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use comtool_conn::{Conn, ConnStatus, TelnetOpenOptions, open_telnet};

#[test]
fn handshake_then_autologin_then_output() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port() as i32;
    let srv = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut handshake = [0u8; 12];
        s.read_exact(&mut handshake).unwrap();
        assert_eq!(
            handshake,
            [
                0xFF, 0xFB, 0x18, 0xFF, 0xFB, 0x1F, 0xFF, 0xFB, 0x03, 0xFF, 0xFD, 0x03
            ]
        );
        s.write_all(b"login: ").unwrap();
        let mut user = [0u8; 6];
        s.read_exact(&mut user).unwrap();
        assert_eq!(&user, b"root\r\n", "自动登录的 CR 经 encode 变 CRLF");
        s.write_all(b"Password: ").unwrap();
        let mut pass = [0u8; 8];
        s.read_exact(&mut pass).unwrap();
        assert_eq!(&pass, b"secret\r\n");
        s.write_all(b"Welcome\r\n").unwrap();
    });
    let mut c = open_telnet(&TelnetOpenOptions {
        host: "127.0.0.1".into(),
        port,
        user: "root".into(),
        password: "secret".into(),
        columns: 100,
        rows: 30,
        timeout: Duration::from_secs(2),
    })
    .unwrap();
    assert_eq!(c.status(), ConnStatus::Open);
    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !got.windows(7).any(|w| w == b"Welcome") {
        if let Ok(chunk) = c.rx().try_recv() {
            got.extend_from_slice(&chunk);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(got.windows(7).any(|w| w == b"Welcome"));
    srv.join().unwrap();
    c.close();
}

#[test]
fn validates_host_and_port() {
    let err = open_telnet(&TelnetOpenOptions {
        host: "  ".into(),
        port: 23,
        user: String::new(),
        password: String::new(),
        columns: 100,
        rows: 30,
        timeout: Duration::from_millis(100),
    })
    .err()
    .unwrap()
    .to_string();
    assert_eq!(err, "Telnet host must not be empty.");
    let err = open_telnet(&TelnetOpenOptions {
        host: "127.0.0.1".into(),
        port: 0,
        user: String::new(),
        password: String::new(),
        columns: 100,
        rows: 30,
        timeout: Duration::from_millis(100),
    })
    .err()
    .unwrap()
    .to_string();
    assert_eq!(err, "Telnet port must be between 1 and 65535.");
}
