//! TFTP 服务器（RFC 1350 子集），对齐 C# `TftpServer.cs`。
//!
//! 支持 RRQ（下载）与 WRQ（上传）；固定 512 字节块；ACK 超时 1000 ms、
//! 最多重发 3 次；上传单包接收超时 10 s；不做选项协商，mode 忽略。

use std::io::{ErrorKind, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::pathguard::{JoinMode, has_parent_segment, join_under_root};
use crate::{LogQueue, ServerError, ServerHost};

const BLOCK_SIZE: usize = 512;
const ACK_TIMEOUT: Duration = Duration::from_millis(1000);
const MAX_RETRANSMITS: usize = 3;
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(10);
const MAIN_READ_TIMEOUT: Duration = Duration::from_millis(200);

#[derive(Clone, Debug)]
pub struct TftpConfig {
    pub port: u16,
    /// 必须已存在（由 UI 层检查）。
    pub root: PathBuf,
    pub show_download: bool,
    pub show_upload: bool,
}

pub struct TftpServer {
    cfg: TftpConfig,
    logs: LogQueue,
    port: u16,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TftpServer {
    pub fn new(cfg: TftpConfig, logs: LogQueue) -> Self {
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

impl ServerHost for TftpServer {
    fn name(&self) -> &'static str {
        "TFTP server"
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

        self.logs.push("Starting TFTP server, please wait...");
        let socket = UdpSocket::bind(("0.0.0.0", self.cfg.port))?;
        socket.set_read_timeout(Some(MAIN_READ_TIMEOUT))?;
        self.port = socket.local_addr()?.port();

        let running = Arc::new(AtomicBool::new(true));
        let stop = running.clone();
        let logs = self.logs.clone();
        let cfg = self.cfg.clone();
        self.thread = Some(thread::spawn(move || receive_loop(socket, cfg, logs, stop)));
        self.running = running;
        self.logs.push("TFTP server started");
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
        self.logs.push("TFTP server stopped");
    }
}

impl Drop for TftpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn receive_loop(socket: UdpSocket, cfg: TftpConfig, logs: LogQueue, stop: Arc<AtomicBool>) {
    let mut buf = [0u8; 65536];
    while stop.load(Ordering::SeqCst) {
        match socket.recv_from(&mut buf) {
            Ok((len, remote)) => {
                let packet = buf[..len].to_vec();
                let cfg = cfg.clone();
                let logs = logs.clone();
                let stop = stop.clone();
                thread::spawn(move || {
                    handle_request(&packet, remote, &cfg, &logs, &stop);
                });
            }
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
}

fn handle_request(
    packet: &[u8],
    remote: SocketAddr,
    cfg: &TftpConfig,
    logs: &LogQueue,
    stop: &AtomicBool,
) {
    if packet.len() < 4 {
        return;
    }
    let opcode = read_u16(packet, 0);
    if opcode != 1 && opcode != 2 {
        if let Ok(sock) = transfer_socket(remote) {
            send_error(&sock, 4, "Illegal TFTP operation");
        }
        return;
    }

    let (file_name, _mode) = match parse_request(packet) {
        Some(parsed) => parsed,
        None => {
            if let Ok(sock) = transfer_socket(remote) {
                send_error(&sock, 4, "Illegal TFTP operation");
            }
            return;
        }
    };
    if file_name.is_empty() {
        if let Ok(sock) = transfer_socket(remote) {
            send_error(&sock, 4, "Illegal TFTP operation");
        }
        return;
    }

    // TFTP 语义：任何 `..` 段都拒绝（先于词法归约）。
    let path = if has_parent_segment(&file_name) {
        None
    } else {
        join_under_root(&cfg.root, &file_name, JoinMode::StripLeadingSlash)
            .filter(|p| p != &cfg.root)
    };
    let Some(path) = path else {
        if let Ok(sock) = transfer_socket(remote) {
            send_error(&sock, 2, "Access violation");
        }
        return;
    };

    let Ok(sock) = transfer_socket(remote) else {
        return;
    };
    if opcode == 1 {
        handle_read(&sock, &path, &file_name, cfg, logs, stop);
    } else {
        handle_write(&sock, &path, &file_name, cfg, logs, stop);
    }
}

fn transfer_socket(remote: SocketAddr) -> std::io::Result<UdpSocket> {
    let socket = UdpSocket::bind(("0.0.0.0", 0))?;
    socket.connect(remote)?;
    Ok(socket)
}

fn handle_read(
    socket: &UdpSocket,
    path: &std::path::Path,
    file_name: &str,
    cfg: &TftpConfig,
    logs: &LogQueue,
    stop: &AtomicBool,
) {
    if !path.is_file() {
        send_error(socket, 1, "File not found");
        return;
    }
    let content = match std::fs::read(path) {
        Ok(content) => content,
        Err(_) => {
            send_error(socket, 2, "Access violation");
            return;
        }
    };

    let mut block: u16 = 1;
    let mut offset = 0usize;
    loop {
        let count = BLOCK_SIZE.min(content.len() - offset);
        let chunk = &content[offset..offset + count];
        if !send_data_with_retry(socket, block, chunk, stop) {
            return;
        }
        offset += count;
        if count < BLOCK_SIZE {
            break;
        }
        block = block.wrapping_add(1);
    }

    if cfg.show_download {
        logs.push(format!("Download: {file_name} ({} bytes)", content.len()));
    }
}

fn send_data_with_retry(socket: &UdpSocket, block: u16, payload: &[u8], stop: &AtomicBool) -> bool {
    let mut packet = Vec::with_capacity(4 + payload.len());
    packet.extend_from_slice(&[0, 3]);
    packet.extend_from_slice(&block.to_be_bytes());
    packet.extend_from_slice(payload);

    for _ in 0..=MAX_RETRANSMITS {
        if !stop.load(Ordering::SeqCst) {
            return false;
        }
        if socket.send(&packet).is_err() {
            return false;
        }
        if wait_for_ack(socket, block) {
            return true;
        }
    }
    false
}

fn wait_for_ack(socket: &UdpSocket, block: u16) -> bool {
    if socket.set_read_timeout(Some(ACK_TIMEOUT)).is_err() {
        return false;
    }
    let mut buf = [0u8; 516];
    match socket.recv(&mut buf) {
        Ok(len) if len >= 4 => {
            let opcode = read_u16(&buf, 0);
            let ack = read_u16(&buf, 2);
            opcode == 4 && ack == block
        }
        _ => false,
    }
}

fn handle_write(
    socket: &UdpSocket,
    path: &std::path::Path,
    file_name: &str,
    cfg: &TftpConfig,
    logs: &LogQueue,
    stop: &AtomicBool,
) {
    if let Some(parent) = path.parent()
        && !parent.is_dir()
    {
        send_error(socket, 2, "Access violation");
        return;
    }

    send_ack(socket, 0);
    let mut file = match std::fs::File::create(path) {
        Ok(file) => file,
        Err(_) => {
            send_error(socket, 2, "Access violation");
            return;
        }
    };

    let mut expected: u16 = 1;
    let mut total: usize = 0;
    let mut buf = [0u8; 65536];
    if socket.set_read_timeout(Some(UPLOAD_TIMEOUT)).is_err() {
        return;
    }

    loop {
        if !stop.load(Ordering::SeqCst) {
            return;
        }
        let len = match socket.recv(&mut buf) {
            Ok(len) => len,
            Err(_) => return,
        };
        if len < 4 {
            continue;
        }
        let opcode = read_u16(&buf, 0);
        if opcode == 5 {
            return;
        }
        if opcode != 3 {
            continue;
        }
        let block = read_u16(&buf, 2);
        if block == expected.wrapping_sub(1) {
            // 上一块的重复包：重发 ACK，继续等。
            send_ack(socket, block);
            continue;
        }
        if block != expected {
            return;
        }

        let data = &buf[4..len];
        if file.write_all(data).is_err() {
            return;
        }
        total += data.len();
        send_ack(socket, expected);
        if data.len() < BLOCK_SIZE {
            break;
        }
        expected = expected.wrapping_add(1);
    }

    let _ = file.flush();
    if cfg.show_upload {
        logs.push(format!("Upload: {file_name} ({total} bytes)"));
    }
}

fn parse_request(packet: &[u8]) -> Option<(String, String)> {
    let mut parts = packet[2..].split(|b| *b == 0);
    let file_name = parts.next()?;
    let mode = parts.next()?;
    Some((
        String::from_utf8_lossy(file_name).into_owned(),
        String::from_utf8_lossy(mode).into_owned(),
    ))
}

fn send_ack(socket: &UdpSocket, block: u16) {
    let mut packet = [0u8; 4];
    packet[0] = 0;
    packet[1] = 4;
    packet[2..4].copy_from_slice(&block.to_be_bytes());
    let _ = socket.send(&packet);
}

fn send_error(socket: &UdpSocket, code: u16, message: &str) {
    let mut packet = Vec::with_capacity(5 + message.len());
    packet.extend_from_slice(&[0, 5]);
    packet.extend_from_slice(&code.to_be_bytes());
    packet.extend_from_slice(message.as_bytes());
    packet.push(0);
    let _ = socket.send(&packet);
}

fn read_u16(buf: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([buf[offset], buf[offset + 1]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicUsize;

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
            let path =
                std::env::temp_dir().join(format!("comtool-tftp-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn server(root: &Path, show_download: bool, show_upload: bool) -> (TftpServer, LogQueue) {
        let logs = LogQueue::new();
        let cfg = TftpConfig {
            port: 0,
            root: root.to_path_buf(),
            show_download,
            show_upload,
        };
        (TftpServer::new(cfg, logs.clone()), logs)
    }

    /// TFTP 客户端：请求发往主端口，后续包必须收/发往服务器新开的传输端口
    /// （真实 TFTP 客户端的语义；不能 connect 过滤源端口）。
    struct TestClient {
        socket: UdpSocket,
        server: SocketAddr,
        peer: Option<SocketAddr>,
    }

    impl TestClient {
        fn new(port: u16) -> Self {
            let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            Self {
                socket,
                server: format!("127.0.0.1:{port}").parse().unwrap(),
                peer: None,
            }
        }

        fn send_server(&self, packet: &[u8]) {
            self.socket.send_to(packet, self.server).unwrap();
        }

        fn send_peer(&self, packet: &[u8]) {
            self.socket.send_to(packet, self.peer.unwrap()).unwrap();
        }

        fn recv(&mut self) -> Vec<u8> {
            let mut buf = [0u8; 4096];
            let (len, from) = self.socket.recv_from(&mut buf).unwrap();
            self.peer = Some(from);
            buf[..len].to_vec()
        }

        fn ack(&self, block: u16) {
            let mut packet = vec![0, 4];
            packet.extend_from_slice(&block.to_be_bytes());
            self.send_peer(&packet);
        }

        fn data(&self, block: u16, payload: &[u8]) {
            let mut packet = vec![0, 3];
            packet.extend_from_slice(&block.to_be_bytes());
            packet.extend_from_slice(payload);
            self.send_peer(&packet);
        }
    }

    fn send_rrq(client: &TestClient, name: &str) {
        let mut packet = vec![0, 1];
        packet.extend_from_slice(name.as_bytes());
        packet.push(0);
        packet.extend_from_slice(b"octet\0");
        client.send_server(&packet);
    }

    fn send_wrq(client: &TestClient, name: &str) {
        let mut packet = vec![0, 2];
        packet.extend_from_slice(name.as_bytes());
        packet.push(0);
        packet.extend_from_slice(b"octet\0");
        client.send_server(&packet);
    }

    #[test]
    fn read_request_sends_700_bytes_in_two_blocks() {
        let dir = TempDir::new();
        let content: Vec<u8> = (0..700).map(|i| (i % 251) as u8).collect();
        std::fs::write(dir.path().join("data.bin"), &content).unwrap();
        let (mut server, _logs) = server(dir.path(), true, true);
        server.start().unwrap();
        let mut socket = TestClient::new(server.port());
        send_rrq(&socket, "data.bin");

        let first = socket.recv();
        assert_eq!(&first[..2], &[0, 3]);
        assert_eq!(read_u16(&first, 2), 1);
        assert_eq!(&first[4..], &content[..512]);
        socket.ack(1);

        let second = socket.recv();
        assert_eq!(read_u16(&second, 2), 2);
        assert_eq!(&second[4..], &content[512..]);
        socket.ack(2);
        server.stop();
    }

    #[test]
    fn read_exact_multiple_gets_zero_length_final_block() {
        let dir = TempDir::new();
        std::fs::write(dir.path().join("exact.bin"), vec![7u8; 1024]).unwrap();
        let (mut server, _logs) = server(dir.path(), true, true);
        server.start().unwrap();
        let mut socket = TestClient::new(server.port());
        send_rrq(&socket, "exact.bin");

        for expected in 1..=2u16 {
            let packet = socket.recv();
            assert_eq!(read_u16(&packet, 2), expected);
            assert_eq!(packet.len(), 4 + 512);
            socket.ack(expected);
        }
        let last = socket.recv();
        assert_eq!(read_u16(&last, 2), 3);
        assert_eq!(last.len(), 4);
        socket.ack(3);
        server.stop();
    }

    #[test]
    fn missing_file_returns_error_1() {
        let dir = TempDir::new();
        let (mut server, _logs) = server(dir.path(), true, true);
        server.start().unwrap();
        let mut socket = TestClient::new(server.port());
        send_rrq(&socket, "nope.bin");
        let packet = socket.recv();
        assert_eq!(&packet[..2], &[0, 5]);
        assert_eq!(read_u16(&packet, 2), 1);
        let text = String::from_utf8_lossy(&packet[4..packet.len() - 1]).into_owned();
        assert_eq!(text, "File not found");
        server.stop();
    }

    #[test]
    fn write_request_stores_uploaded_bytes() {
        let dir = TempDir::new();
        let (mut server, logs) = server(dir.path(), true, true);
        server.start().unwrap();
        let mut socket = TestClient::new(server.port());
        send_wrq(&socket, "up.bin");

        let ack0 = socket.recv();
        assert_eq!(&ack0[..2], &[0, 4]);
        assert_eq!(read_u16(&ack0, 2), 0);

        let first: Vec<u8> = (0..600).map(|i| (i % 97) as u8).collect();
        socket.data(1, &first);
        let ack1 = socket.recv();
        assert_eq!(read_u16(&ack1, 2), 1);

        let second: Vec<u8> = (0..88).map(|i| (i % 31) as u8).collect();
        socket.data(2, &second);
        let ack2 = socket.recv();
        assert_eq!(read_u16(&ack2, 2), 2);

        let mut expected = first.clone();
        expected.extend_from_slice(&second);
        assert_eq!(std::fs::read(dir.path().join("up.bin")).unwrap(), expected);

        let mut lines = logs.drain();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !lines.iter().any(|l| l == "Upload: up.bin (688 bytes)")
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
            lines.extend(logs.drain());
        }
        assert!(
            lines.iter().any(|l| l == "Upload: up.bin (688 bytes)"),
            "{lines:?}"
        );
        server.stop();
    }

    #[test]
    fn traversal_is_rejected_with_error_2() {
        let dir = TempDir::new();
        let (mut server, _logs) = server(dir.path(), true, true);
        server.start().unwrap();
        let mut socket = TestClient::new(server.port());
        send_rrq(&socket, "../evil.txt");
        let packet = socket.recv();
        assert_eq!(&packet[..2], &[0, 5]);
        assert_eq!(read_u16(&packet, 2), 2);
        let text = String::from_utf8_lossy(&packet[4..packet.len() - 1]).into_owned();
        assert_eq!(text, "Access violation");
        server.stop();
    }

    #[test]
    fn log_flags_suppress_messages() {
        let dir = TempDir::new();
        std::fs::write(dir.path().join("quiet.txt"), b"hi").unwrap();
        let (mut server, logs) = server(dir.path(), false, false);
        server.start().unwrap();
        let mut socket = TestClient::new(server.port());
        send_rrq(&socket, "quiet.txt");
        let packet = socket.recv();
        assert_eq!(packet[4..].to_vec(), b"hi");
        // 收尾 ACK，避免传输线程等超时。
        socket.ack(1);
        thread::sleep(Duration::from_millis(100));
        let lines = logs.drain();
        assert!(
            !lines.iter().any(|l| l.starts_with("Download:")),
            "{lines:?}"
        );
        server.stop();
    }

    #[test]
    fn stop_releases_port() {
        let dir = TempDir::new();
        let (mut server, _logs) = server(dir.path(), true, true);
        server.start().unwrap();
        let port = server.port();
        assert!(port > 0);
        server.stop();
        assert!(!server.is_running());

        // Windows 关闭 UDP 端点后端口释放略有延迟，重试最多 1 s。
        let mut rebound = UdpSocket::bind(("0.0.0.0", port));
        for _ in 0..20 {
            if rebound.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
            rebound = UdpSocket::bind(("0.0.0.0", port));
        }
        assert!(rebound.is_ok(), "port {port} still bound: {rebound:?}");
    }

    #[test]
    fn bind_failure_returns_error() {
        let dir = TempDir::new();
        let occupied = UdpSocket::bind(("0.0.0.0", 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        let logs = LogQueue::new();
        let mut server = TftpServer::new(
            TftpConfig {
                port,
                root: dir.path().to_path_buf(),
                show_download: true,
                show_upload: true,
            },
            logs.clone(),
        );
        let err = server.start().unwrap_err();
        assert!(matches!(err, ServerError::Bind(_)));
        assert!(!server.is_running());
        let lines = logs.drain();
        assert!(lines.iter().any(|l| l.starts_with("Starting TFTP server")));
        assert!(!lines.iter().any(|l| l == "TFTP server started"));
    }
}
