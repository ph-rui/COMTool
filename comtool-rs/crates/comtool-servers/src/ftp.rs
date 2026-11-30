//! FTP 服务器（被动模式子集），对齐 C# `FtpServer.cs`。
//!
//! 支持 USER/PASS/SYST/FEAT/TYPE/NOOP/PWD/CWD/CDUP/PASV/LIST/NLST/RETR/STOR/
//! SIZE/MKD/RMD/DELE/QUIT；无 TLS、主动模式、续传、重命名。

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::pathguard::{join_under_root, JoinMode};
use crate::{LogQueue, ServerError, ServerHost};

const ACCEPT_POLL: Duration = Duration::from_millis(25);
const CONTROL_READ_TIMEOUT: Duration = Duration::from_millis(500);
const DATA_ACCEPT_TIMEOUT: Duration = Duration::from_secs(15);
const DATA_READ_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub struct FtpConfig {
    pub port: u16,
    pub root: PathBuf,
    pub username: String,
    pub password: String,
    pub allow_anonymous: bool,
}

pub struct FtpServer {
    cfg: FtpConfig,
    logs: LogQueue,
    port: u16,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FtpServer {
    pub fn new(cfg: FtpConfig, logs: LogQueue) -> Self {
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

impl ServerHost for FtpServer {
    fn name(&self) -> &'static str {
        "FTP server"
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
        let listener = TcpListener::bind(("0.0.0.0", self.cfg.port))?;
        listener.set_nonblocking(true)?;
        self.port = listener.local_addr()?.port();

        let running = Arc::new(AtomicBool::new(true));
        let stop = running.clone();
        let logs = self.logs.clone();
        let cfg = self.cfg.clone();
        self.thread = Some(thread::spawn(move || accept_loop(listener, cfg, logs, stop)));
        self.running = running;
        self.logs
            .push(format!("FTP server started on port {}", self.port));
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
        self.logs.push("FTP server stopped");
    }
}

impl Drop for FtpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: TcpListener, cfg: FtpConfig, logs: LogQueue, stop: Arc<AtomicBool>) {
    while stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _remote)) => {
                let cfg = cfg.clone();
                let logs = logs.clone();
                let stop = stop.clone();
                thread::spawn(move || handle_client(stream, &cfg, &logs, &stop));
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL);
            }
            Err(_) => break,
        }
    }
}

struct Session {
    current_dir: String,
    provided_user: Option<String>,
    passive: Option<TcpListener>,
}

fn handle_client(mut stream: TcpStream, cfg: &FtpConfig, logs: &LogQueue, stop: &AtomicBool) {
    let remote = stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "?".into());
    logs.push(format!("Client {remote} connected"));
    let _ = stream.set_read_timeout(Some(CONTROL_READ_TIMEOUT));
    let _ = stream.set_nodelay(true);

    let mut session = Session {
        current_dir: String::new(),
        provided_user: None,
        passive: None,
    };
    let mut buffer: Vec<u8> = Vec::new();

    reply(&mut stream, "220 COMTool FTP server ready");
    loop {
        let Some(line) = read_control_line(&mut stream, &mut buffer, stop) else {
            break;
        };
        let (cmd, arg) = split_command(&line);
        let keep_going = match cmd.as_str() {
            "USER" => {
                session.provided_user = Some(arg.to_string());
                reply(&mut stream, "331 Password required");
                true
            }
            "PASS" => {
                let ok = if cfg.allow_anonymous {
                    true
                } else {
                    let expected = expected_username(cfg);
                    session
                        .provided_user
                        .as_deref()
                        .map(|user| user.eq_ignore_ascii_case(&expected))
                        .unwrap_or(false)
                        && arg == cfg.password
                };
                if ok {
                    reply(&mut stream, "230 Login successful.");
                } else {
                    session.provided_user = None;
                    reply(&mut stream, "530 Login incorrect.");
                }
                true
            }
            "SYST" => {
                reply(&mut stream, "215 UNIX Type: L8");
                true
            }
            "FEAT" => {
                reply_raw(&mut stream, "211-Features:\r\n PASV\r\n UTF8\r\n211 End\r\n");
                true
            }
            "TYPE" => {
                reply(&mut stream, "200 Type set to I");
                true
            }
            "NOOP" => {
                reply(&mut stream, "200 OK");
                true
            }
            "PWD" => {
                reply(
                    &mut stream,
                    &format!(
                        "257 \"{}\" is the current directory.",
                        escape_ftp(&session.current_dir)
                    ),
                );
                true
            }
            "CWD" => {
                match resolve(&cfg.root, &session.current_dir, arg)
                    .filter(|path| path.is_dir())
                {
                    Some(path) => {
                        session.current_dir = make_relative(&cfg.root, &path);
                        reply(&mut stream, "250 Directory changed.");
                    }
                    None => reply(&mut stream, "550 Directory not available."),
                }
                true
            }
            "CDUP" => {
                if let Some((parent, _)) = session.current_dir.rsplit_once('/') {
                    session.current_dir = parent.to_string();
                } else {
                    session.current_dir.clear();
                }
                reply(&mut stream, "250 Directory changed.");
                true
            }
            "PASV" => {
                match TcpListener::bind(("0.0.0.0", 0)) {
                    Ok(listener) => {
                        let _ = listener.set_nonblocking(true);
                        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
                        session.passive = Some(listener);
                        let ip = stream
                            .local_addr()
                            .map(|a| a.ip())
                            .unwrap_or(IpAddr::from([127, 0, 0, 1]));
                        reply(&mut stream, &format!("227 {}", passive_reply(ip, port)));
                        true
                    }
                    Err(_) => {
                        reply(&mut stream, "425 Use PASV first.");
                        true
                    }
                }
            }
            "LIST" | "NLST" => {
                let target = if cmd == "LIST" && !arg.trim().is_empty() {
                    arg
                } else {
                    "."
                };
                match resolve(&cfg.root, &session.current_dir, target)
                    .filter(|path| path.is_dir())
                {
                    Some(dir) => {
                        if let Some(mut data) = open_data(
                            &mut stream,
                            &session.passive,
                            "150 Opening data connection for directory list.",
                            stop,
                        ) {
                            let listing = build_listing(&dir, cmd == "NLST");
                            let _ = data.write_all(&listing);
                            let _ = data.flush();
                            drop(data);
                            reply(&mut stream, "226 Directory send OK.");
                        }
                    }
                    None => reply(&mut stream, "550 Directory not available."),
                }
                true
            }
            "RETR" => {
                match resolve(&cfg.root, &session.current_dir, arg)
                    .filter(|path| path.is_file())
                {
                    Some(path) => {
                        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                        if let Some(mut data) = open_data(
                            &mut stream,
                            &session.passive,
                            &format!("150 Opening data connection for {}.", file_name(&path)),
                            stop,
                        ) {
                            match File::open(&path) {
                                Ok(mut file) => {
                                    let _ = io::copy(&mut file, &mut data);
                                    let _ = data.flush();
                                    drop(data);
                                    reply(
                                        &mut stream,
                                        &format!("226 Transfer complete ({size} bytes)."),
                                    );
                                    logs.push(format!("RETR {arg}"));
                                }
                                Err(_) => {
                                    drop(data);
                                    reply(&mut stream, "550 File not found.");
                                }
                            }
                        }
                    }
                    None => reply(&mut stream, "550 File not found."),
                }
                true
            }
            "STOR" => {
                match resolve(&cfg.root, &session.current_dir, arg) {
                    Some(path) => {
                        if let Some(mut data) = open_data(
                            &mut stream,
                            &session.passive,
                            &format!("150 Opening data connection for {}.", file_name(&path)),
                            stop,
                        ) {
                            if path.parent().map(|p| !p.is_dir()).unwrap_or(false) {
                                drop(data);
                                reply(&mut stream, "550 Directory not available.");
                            } else {
                                match File::create(&path) {
                                    Ok(mut file) => {
                                        let total =
                                            copy_data(&mut data, &mut file, stop).unwrap_or(0);
                                        let _ = file.flush();
                                        drop(data);
                                        reply(
                                            &mut stream,
                                            &format!("226 Transfer complete ({total} bytes)."),
                                        );
                                        logs.push(format!("STOR {arg} ({total} bytes)"));
                                    }
                                    Err(_) => {
                                        drop(data);
                                        reply(&mut stream, "550 Path not allowed.");
                                    }
                                }
                            }
                        }
                    }
                    None => reply(&mut stream, "550 Path not allowed."),
                }
                true
            }
            "SIZE" => {
                match resolve(&cfg.root, &session.current_dir, arg)
                    .and_then(|path| fs::metadata(path).ok())
                    .filter(|meta| meta.is_file())
                {
                    Some(meta) => reply(&mut stream, &format!("213 {}", meta.len())),
                    None => reply(&mut stream, "550 File not found."),
                }
                true
            }
            "MKD" => {
                match resolve(&cfg.root, &session.current_dir, arg) {
                    Some(path) => match fs::create_dir_all(&path) {
                        Ok(()) => reply(
                            &mut stream,
                            &format!("257 \"{}\" created.", escape_ftp(arg)),
                        ),
                        Err(_) => reply(&mut stream, "550 Path not allowed."),
                    },
                    None => reply(&mut stream, "550 Path not allowed."),
                }
                true
            }
            "RMD" => {
                match resolve(&cfg.root, &session.current_dir, arg)
                    .filter(|path| path.is_dir())
                {
                    Some(path) => match fs::remove_dir(&path) {
                        Ok(()) => reply(&mut stream, "250 Directory deleted."),
                        Err(_) => reply(&mut stream, "550 Directory not available."),
                    },
                    None => reply(&mut stream, "550 Directory not available."),
                }
                true
            }
            "DELE" => {
                match resolve(&cfg.root, &session.current_dir, arg)
                    .filter(|path| path.is_file())
                {
                    Some(path) => match fs::remove_file(&path) {
                        Ok(()) => {
                            reply(&mut stream, "250 Delete operation successful.");
                            logs.push(format!("DELE {arg}"));
                        }
                        Err(_) => reply(&mut stream, "550 File not found."),
                    },
                    None => reply(&mut stream, "550 File not found."),
                }
                true
            }
            "QUIT" => {
                reply(&mut stream, "221 Goodbye.");
                false
            }
            _ => {
                reply(&mut stream, "502 Command not implemented.");
                true
            }
        };
        if !keep_going {
            break;
        }
    }

    logs.push(format!("Client {remote} disconnected"));
}

fn expected_username(cfg: &FtpConfig) -> String {
    if cfg.username.is_empty() {
        std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_default()
    } else {
        cfg.username.clone()
    }
}

fn split_command(line: &str) -> (String, &str) {
    let mut parts = line.splitn(2, ' ');
    let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
    let arg = parts.next().unwrap_or("");
    (cmd, arg)
}

fn read_control_line(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
    stop: &AtomicBool,
) -> Option<String> {
    loop {
        if let Some(pos) = buffer.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = buffer.drain(..=pos).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Some(String::from_utf8_lossy(&line).into_owned());
        }
        if !stop.load(Ordering::SeqCst) {
            return None;
        }
        let mut chunk = [0u8; 1024];
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return None,
        }
    }
}

fn reply(stream: &mut TcpStream, text: &str) {
    reply_raw(stream, &format!("{text}\r\n"));
}

fn reply_raw(stream: &mut TcpStream, text: &str) {
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.flush();
}

fn passive_reply(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            format!(
                "Entering Passive Mode ({},{},{},{},{},{}).",
                o[0],
                o[1],
                o[2],
                o[3],
                port >> 8,
                port & 0xFF
            )
        }
        IpAddr::V6(_) => format!(
            "Entering Passive Mode (127,0,0,1,{},{}).",
            port >> 8,
            port & 0xFF
        ),
    }
}

fn open_data(
    stream: &mut TcpStream,
    passive: &Option<TcpListener>,
    ready_reply: &str,
    stop: &AtomicBool,
) -> Option<TcpStream> {
    reply(stream, ready_reply);
    let Some(listener) = passive else {
        reply(stream, "425 Use PASV first.");
        return None;
    };
    let deadline = Instant::now() + DATA_ACCEPT_TIMEOUT;
    loop {
        if !stop.load(Ordering::SeqCst) {
            return None;
        }
        match listener.accept() {
            Ok((data, _)) => return Some(data),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    reply(stream, "426 Data connection timeout.");
                    return None;
                }
                thread::sleep(ACCEPT_POLL);
            }
            Err(_) => return None,
        }
    }
}

fn resolve(root: &Path, current_dir: &str, arg: &str) -> Option<PathBuf> {
    if arg.starts_with('/') || arg.starts_with('\\') {
        return None;
    }
    let combined = if arg.is_empty() {
        current_dir.to_string()
    } else if current_dir.is_empty() {
        arg.to_string()
    } else {
        format!("{current_dir}/{arg}")
    };
    join_under_root(root, &combined, JoinMode::RejectAbsolute)
}

fn make_relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

fn escape_ftp(path: &str) -> String {
    format!("/{}", path.replace('\\', "/"))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn build_listing(dir: &Path, nlst: bool) -> Vec<u8> {
    let mut listing = String::new();
    let mut dirs: Vec<(String, bool, u64)> = Vec::new();
    let mut files: Vec<(String, bool, u64)> = Vec::new();
    if let Ok(read) = fs::read_dir(dir) {
        for entry in read.flatten() {
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_dir {
                dirs.push((name, true, 4096));
            } else {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                files.push((name, false, size));
            }
        }
    }
    dirs.extend(files);
    for (name, is_dir, size) in dirs {
        if nlst {
            listing.push_str(&name);
            listing.push('\n');
        } else {
            listing.push_str(if is_dir {
                "drwxr-xr-x"
            } else {
                "-rw-r--r--"
            });
            listing.push_str("    1 ftp      ftp      ");
            listing.push_str(&format!("{size:>12}"));
            listing.push_str(" Oct 26 12:00 ");
            listing.push_str(&name);
            listing.push('\n');
        }
    }
    // C# 用 ASCII 编码写出列表；非 ASCII 字符变成 '?'。
    listing
        .chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .collect()
}

/// 接收数据连接内容写入文件；超时轮询停止标志。
fn copy_data(data: &mut TcpStream, file: &mut File, stop: &AtomicBool) -> io::Result<u64> {
    let _ = data.set_read_timeout(Some(DATA_READ_TIMEOUT));
    let mut total = 0u64;
    let mut buf = [0u8; 81920];
    loop {
        if !stop.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        match data.read(&mut buf) {
            Ok(0) => return Ok(total),
            Ok(n) => {
                file.write_all(&buf[..n])?;
                total += n as u64;
            }
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::AtomicUsize;

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "comtool-ftp-{}-{n}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn start_server(cfg: FtpConfig) -> (FtpServer, LogQueue) {
        let logs = LogQueue::new();
        let mut server = FtpServer::new(cfg, logs.clone());
        server.start().unwrap();
        (server, logs)
    }

    struct TestClient {
        reader: BufReader<TcpStream>,
        writer: TcpStream,
    }

    impl TestClient {
        fn connect(port: u16) -> Self {
            let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            Self {
                reader: BufReader::new(stream.try_clone().unwrap()),
                writer: stream,
            }
        }

        fn line(&mut self) -> String {
            let mut line = String::new();
            self.reader.read_line(&mut line).unwrap();
            line.trim_end_matches(['\r', '\n']).to_string()
        }

        fn cmd(&mut self, text: &str) -> String {
            self.writer.write_all(format!("{text}\r\n").as_bytes()).unwrap();
            self.writer.flush().unwrap();
            self.line()
        }

        fn pasv(&mut self) -> TcpStream {
            let reply = self.cmd("PASV");
            assert!(reply.starts_with("227 "), "{reply}");
            let start = reply.find('(').unwrap() + 1;
            let end = reply.find(')').unwrap();
            let nums: Vec<u16> = reply[start..end]
                .split(',')
                .map(|n| n.parse().unwrap())
                .collect();
            let port = (nums[4] << 8) | nums[5];
            TcpStream::connect(("127.0.0.1", port)).unwrap()
        }
    }

    fn base_cfg(root: &Path, allow_anonymous: bool) -> FtpConfig {
        FtpConfig {
            port: 0,
            root: root.to_path_buf(),
            username: "alice".into(),
            password: "s3cret".into(),
            allow_anonymous,
        }
    }

    #[test]
    fn anonymous_login_and_pwd() {
        let dir = TempDir::new();
        let (mut server, _logs) = start_server(base_cfg(dir.path(), true));
        let mut client = TestClient::connect(server.port());
        assert_eq!(client.line(), "220 COMTool FTP server ready");
        assert_eq!(client.cmd("USER anyone"), "331 Password required");
        assert_eq!(client.cmd("PASS whatever"), "230 Login successful.");
        assert_eq!(client.cmd("PWD"), "257 \"/\" is the current directory.");
        assert_eq!(client.cmd("QUIT"), "221 Goodbye.");
        server.stop();
    }

    #[test]
    fn list_and_retr() {
        let dir = TempDir::new();
        fs::write(dir.path().join("hello.txt"), b"hello ftp").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        let (mut server, _logs) = start_server(base_cfg(dir.path(), true));
        let mut client = TestClient::connect(server.port());
        client.line();

        let mut data = client.pasv();
        assert_eq!(
            client.cmd("LIST"),
            "150 Opening data connection for directory list."
        );
        let mut listing = String::new();
        data.read_to_string(&mut listing).unwrap();
        assert!(listing.contains("hello.txt"), "{listing:?}");
        assert!(listing.contains("sub"), "{listing:?}");
        assert!(listing.lines().any(|l| l.starts_with("drwxr-xr-x")));
        assert!(listing.lines().any(|l| l.starts_with("-rw-r--r--")));
        assert_eq!(client.line(), "226 Directory send OK.");

        let mut data = client.pasv();
        assert_eq!(
            client.cmd("RETR hello.txt"),
            "150 Opening data connection for hello.txt."
        );
        let mut body = Vec::new();
        data.read_to_end(&mut body).unwrap();
        assert_eq!(body, b"hello ftp");
        assert_eq!(client.line(), "226 Transfer complete (9 bytes).");
        server.stop();
    }

    #[test]
    fn stor_writes_file() {
        let dir = TempDir::new();
        let (mut server, logs) = start_server(base_cfg(dir.path(), true));
        let mut client = TestClient::connect(server.port());
        client.line();

        let mut data = client.pasv();
        assert_eq!(
            client.cmd("STOR uploaded.txt"),
            "150 Opening data connection for uploaded.txt."
        );
        data.write_all(b"hello ftp").unwrap();
        drop(data);
        assert_eq!(client.line(), "226 Transfer complete (9 bytes).");
        assert_eq!(fs::read(dir.path().join("uploaded.txt")).unwrap(), b"hello ftp");
        // 226 先于日志写入，轮询等待日志落地。
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if logs
                .drain()
                .iter()
                .any(|l| l == "STOR uploaded.txt (9 bytes)")
            {
                break;
            }
            assert!(Instant::now() < deadline, "STOR log line missing");
            thread::sleep(Duration::from_millis(10));
        }
        server.stop();
    }

    #[test]
    fn non_anonymous_requires_credentials() {
        let dir = TempDir::new();
        let (mut server, _logs) = start_server(base_cfg(dir.path(), false));
        let mut client = TestClient::connect(server.port());
        client.line();
        assert_eq!(client.cmd("USER bob"), "331 Password required");
        assert_eq!(client.cmd("PASS s3cret"), "530 Login incorrect.");
        assert_eq!(client.cmd("USER ALICE"), "331 Password required");
        assert_eq!(client.cmd("PASS s3cret"), "230 Login successful.");
        // 密码区分大小写
        let mut client2 = TestClient::connect(server.port());
        client2.line();
        client2.cmd("USER alice");
        assert_eq!(client2.cmd("PASS S3CRET"), "530 Login incorrect.");
        server.stop();
    }

    #[test]
    fn traversal_rejected() {
        let dir = TempDir::new();
        let (mut server, _logs) = start_server(base_cfg(dir.path(), true));
        let mut client = TestClient::connect(server.port());
        client.line();
        assert_eq!(client.cmd("RETR ../../etc/passwd"), "550 File not found.");
        assert_eq!(client.cmd("CWD .."), "550 Directory not available.");
        server.stop();
    }

    #[test]
    fn unknown_command_and_quit() {
        let dir = TempDir::new();
        let (mut server, _logs) = start_server(base_cfg(dir.path(), true));
        let mut client = TestClient::connect(server.port());
        client.line();
        assert_eq!(client.cmd("BOGUS"), "502 Command not implemented.");
        assert_eq!(client.cmd("QUIT"), "221 Goodbye.");
        server.stop();
    }

    #[test]
    fn nlst_one_name_per_line() {
        let dir = TempDir::new();
        fs::write(dir.path().join("a.txt"), b"a").unwrap();
        fs::write(dir.path().join("b.txt"), b"b").unwrap();
        let (mut server, _logs) = start_server(base_cfg(dir.path(), true));
        let mut client = TestClient::connect(server.port());
        client.line();
        let mut data = client.pasv();
        assert_eq!(
            client.cmd("NLST"),
            "150 Opening data connection for directory list."
        );
        let mut listing = String::new();
        data.read_to_string(&mut listing).unwrap();
        let mut names: Vec<&str> = listing.lines().collect();
        names.sort();
        assert_eq!(names, vec!["a.txt", "b.txt"]);
        server.stop();
    }

    #[test]
    fn cwd_and_pwd_roundtrip() {
        let dir = TempDir::new();
        fs::create_dir(dir.path().join("sub")).unwrap();
        let (mut server, _logs) = start_server(base_cfg(dir.path(), true));
        let mut client = TestClient::connect(server.port());
        client.line();
        assert_eq!(client.cmd("CWD sub"), "250 Directory changed.");
        assert_eq!(client.cmd("PWD"), "257 \"/sub\" is the current directory.");
        assert_eq!(client.cmd("CDUP"), "250 Directory changed.");
        assert_eq!(client.cmd("PWD"), "257 \"/\" is the current directory.");
        assert_eq!(client.cmd("CDUP"), "250 Directory changed.");
        server.stop();
    }

    #[test]
    fn bind_failure_returns_error() {
        let dir = TempDir::new();
        let occupied = TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        let logs = LogQueue::new();
        let mut server = FtpServer::new(
            FtpConfig {
                port,
                root: dir.path().to_path_buf(),
                username: String::new(),
                password: String::new(),
                allow_anonymous: true,
            },
            logs,
        );
        assert!(matches!(server.start(), Err(ServerError::Bind(_))));
        assert!(!server.is_running());
    }
}
