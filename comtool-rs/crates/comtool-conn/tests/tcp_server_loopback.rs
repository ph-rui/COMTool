//! M2-WP3 T5：TCP 服务端回环测试（多客户端广播、选择过滤、断开清理）。

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use comtool_conn::{Conn, open_tcp_server};

fn wait_clients(c: &dyn Conn, n: usize, ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < deadline {
        if c.clients().len() == n {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("clients 数量超时: {:?}", c.clients());
}

#[test]
fn broadcast_and_selection() {
    let mut srv = open_tcp_server(0).unwrap();
    let port = srv.bound_port();
    let mut a = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut b = TcpStream::connect(("127.0.0.1", port)).unwrap();
    a.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    b.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    wait_clients(&srv, 2, 2000);
    let eps = srv.clients();
    assert!(eps[0] < eps[1], "ordinal 升序");

    a.write_all(b"AAA").unwrap();
    b.write_all(b"BBB").unwrap();
    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline
        && !(got.windows(3).any(|w| w == b"AAA") && got.windows(3).any(|w| w == b"BBB"))
    {
        if let Ok(chunk) = srv.rx().try_recv() {
            got.extend_from_slice(&chunk);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(got.windows(3).any(|w| w == b"AAA") && got.windows(3).any(|w| w == b"BBB"));

    // 选中 a：b 的入站被丢弃，出站只到 a
    srv.select_client(Some(&eps[0])).unwrap();
    b.write_all(b"hidden").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let mut leaked = Vec::new();
    while let Ok(chunk) = srv.rx().try_recv() {
        leaked.extend_from_slice(&chunk);
    }
    assert!(
        !leaked.windows(6).any(|w| w == b"hidden"),
        "未选中客户端数据被丢弃"
    );

    srv.tx(b"XYZ");
    let mut buf = [0u8; 8];
    let n = a.read(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"XYZ");
    assert!(b.read(&mut buf).is_err() || buf[0] == 0, "b 未收到发送");

    assert_eq!(
        srv.select_client(Some("1.2.3.4:5")).unwrap_err(),
        "The selected TCP client is no longer connected."
    );
    srv.close();
    assert!(srv.clients().is_empty());
}

#[test]
fn client_disconnect_clears_selection() {
    let srv = open_tcp_server(0).unwrap();
    let port = srv.bound_port();
    let a = TcpStream::connect(("127.0.0.1", port)).unwrap();
    wait_clients(&srv, 1, 2000);
    let ep = srv.clients()[0].clone();
    srv.select_client(Some(&ep)).unwrap();
    drop(a);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !srv.clients().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(srv.clients().is_empty());
    assert_eq!(srv.selected_client(), None, "断开时清空选择");
}
