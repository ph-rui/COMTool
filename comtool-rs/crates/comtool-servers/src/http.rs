//! HTTP 静态文件服务器，对齐 C# `HttpFileServer.cs`。
//!
//! 原始 `TcpListener` 实现（不用第三方 HTTP 库），支持 GET/HEAD、
//! 目录列表、301/403/404/405/500；每个连接只处理一个请求，`Connection: close`。

use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::pathguard::{JoinMode, join_under_root};
use crate::{LogQueue, ServerError, ServerHost};

const ACCEPT_POLL: Duration = Duration::from_millis(25);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REQUEST_LINE: usize = 8192;

#[derive(Clone, Debug)]
pub struct HttpConfig {
    pub port: u16,
    pub root: PathBuf,
    pub allow_directory_listing: bool,
}

pub struct HttpFileServer {
    cfg: HttpConfig,
    logs: LogQueue,
    port: u16,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HttpFileServer {
    pub fn new(cfg: HttpConfig, logs: LogQueue) -> Self {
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

impl ServerHost for HttpFileServer {
    fn name(&self) -> &'static str {
        "HTTP server"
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
        self.logs.push("Starting HTTP server, please wait...");
        let listener = TcpListener::bind(("0.0.0.0", self.cfg.port))?;
        listener.set_nonblocking(true)?;
        self.port = listener.local_addr()?.port();

        let running = Arc::new(AtomicBool::new(true));
        let stop = running.clone();
        let logs = self.logs.clone();
        let cfg = self.cfg.clone();
        self.thread = Some(thread::spawn(move || {
            accept_loop(listener, cfg, logs, stop)
        }));
        self.running = running;
        self.logs.push("HTTP server started");
        Ok(())
    }

    fn stop(&mut self) {
        if self.thread.is_none() {
            return;
        }
        self.logs.push("Stopping HTTP server, please wait...");
        self.running.store(false, Ordering::SeqCst);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.logs.push("HTTP server stopped");
    }
}

impl Drop for HttpFileServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: TcpListener, cfg: HttpConfig, logs: LogQueue, stop: Arc<AtomicBool>) {
    while stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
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

fn handle_client(mut stream: TcpStream, cfg: &HttpConfig, logs: &LogQueue, stop: &AtomicBool) {
    let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
    let _ = stream.set_nodelay(true);

    let Some(request_line) = read_request_line(&mut stream) else {
        return;
    };
    let mut parts = request_line.split_whitespace();
    let (Some(method_raw), Some(target)) = (parts.next(), parts.next()) else {
        write_response(
            &mut stream,
            400,
            "Bad Request",
            "text/plain; charset=utf-8",
            b"Bad request",
            false,
            "",
        );
        return;
    };
    let method = method_raw.to_ascii_uppercase();
    if method != "GET" && method != "HEAD" {
        logs.push(format!("{method} {target} 405"));
        write_response(
            &mut stream,
            405,
            "Method Not Allowed",
            "text/plain; charset=utf-8",
            b"Method not allowed",
            method == "HEAD",
            "",
        );
        return;
    }

    if !stop.load(Ordering::SeqCst) {
        return;
    }
    serve(&mut stream, &method, target, cfg, logs);
}

fn serve(stream: &mut TcpStream, method: &str, target: &str, cfg: &HttpConfig, logs: &LogQueue) {
    let head_only = method == "HEAD";
    let path_part = target.split('?').next().unwrap_or(target);
    let Some(decoded) = percent_decode(path_part) else {
        write_status(stream, 400, "Bad Request", head_only);
        return;
    };
    if decoded.contains('\0') {
        write_status(stream, 400, "Bad Request", head_only);
        return;
    }

    let Some(full_path) = join_under_root(&cfg.root, &decoded, JoinMode::StripLeadingSlash) else {
        logs.push(format!("{method} {target} 403"));
        write_status(stream, 403, "Forbidden", head_only);
        return;
    };

    if full_path.is_dir() {
        if !decoded.ends_with('/') {
            logs.push(format!("{method} {target} 301"));
            let location = format!("{target}/");
            write_response(
                stream,
                301,
                "Moved Permanently",
                "text/plain; charset=utf-8",
                b"",
                head_only,
                &format!("Location: {location}\r\n"),
            );
            return;
        }
        if !cfg.allow_directory_listing {
            logs.push(format!("{method} {target} 403"));
            write_status(stream, 403, "Forbidden", head_only);
            return;
        }
        let html = build_directory_listing(&decoded, &full_path);
        logs.push(format!("{method} {target} 200"));
        write_response(
            stream,
            200,
            "OK",
            "text/html; charset=utf-8",
            html.as_bytes(),
            head_only,
            "",
        );
        return;
    }

    if !full_path.is_file() {
        logs.push(format!("{method} {target} 404"));
        write_status(stream, 404, "Not Found", head_only);
        return;
    }

    let content = match fs::read(&full_path) {
        Ok(content) => content,
        Err(_) => {
            logs.push(format!("{method} {target} 500"));
            write_status(stream, 500, "Internal Server Error", head_only);
            return;
        }
    };
    let content_type = mime_type(&full_path);
    logs.push(format!("{method} {target} 200"));
    write_response(stream, 200, "OK", content_type, &content, head_only, "");
}

fn read_request_line(stream: &mut TcpStream) -> Option<String> {
    let mut buffer = Vec::with_capacity(256);
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(pos) = buffer.windows(2).position(|w| w == b"\r\n") {
            return Some(String::from_utf8_lossy(&buffer[..pos]).into_owned());
        }
        if buffer.len() >= MAX_REQUEST_LINE {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(_) => break,
        }
    }
    if buffer.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(&buffer).trim().to_string())
    }
}

fn write_status(stream: &mut TcpStream, code: u16, reason: &str, head_only: bool) {
    let body = format!("{code} {reason}");
    write_response(
        stream,
        code,
        reason,
        "text/plain; charset=utf-8",
        body.as_bytes(),
        head_only,
        "",
    );
}

fn write_response(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
    head_only: bool,
    extra_headers: &str,
) {
    let headers = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n",
        body.len()
    );
    let _ = stream.write_all(headers.as_bytes());
    if !head_only && !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn mime_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "txt" | "log" | "md" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        _ => "application/octet-stream",
    }
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_value(bytes[i + 1])?;
            let lo = hex_value(bytes[i + 2])?;
            out.push(hi << 4 | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'.' | b'_' | b'~');
        if keep {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn build_directory_listing(url_path: &str, directory: &Path) -> String {
    let mut dirs: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    if let Ok(read) = fs::read_dir(directory) {
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                dirs.push(name);
            } else {
                files.push(name);
            }
        }
    }
    dirs.sort_by_key(|name| name.to_lowercase());
    files.sort_by_key(|name| name.to_lowercase());

    let escaped_path = html_escape(url_path);
    let mut html = String::new();
    html.push_str("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Index of ");
    html.push_str(&escaped_path);
    html.push_str("</title></head><body><h1>Index of ");
    html.push_str(&escaped_path);
    html.push_str("</h1><hr><ul>");
    if url_path != "/" {
        html.push_str("<li><a href=\"../\">../</a></li>");
    }
    for name in dirs {
        html.push_str("<li><a href=\"");
        html.push_str(&url_encode(&name));
        html.push_str("/\">");
        html.push_str(&html_escape(&name));
        html.push_str("/</a></li>");
    }
    for name in files {
        html.push_str("<li><a href=\"");
        html.push_str(&url_encode(&name));
        html.push_str("\">");
        html.push_str(&html_escape(&name));
        html.push_str("</a></li>");
    }
    html.push_str("</ul><hr></body></html>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::net::TcpStream;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicUsize;

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
            let path =
                std::env::temp_dir().join(format!("comtool-http-{}-{n}", std::process::id()));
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

    fn start(root: &Path, allow_listing: bool) -> (HttpFileServer, LogQueue) {
        let logs = LogQueue::new();
        let mut server = HttpFileServer::new(
            HttpConfig {
                port: 0,
                root: root.to_path_buf(),
                allow_directory_listing: allow_listing,
            },
            logs.clone(),
        );
        server.start().unwrap();
        (server, logs)
    }

    fn raw_request(port: u16, request: &str) -> (String, HashMap<String, String>, Vec<u8>) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        let split = response
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("no header terminator");
        let head = String::from_utf8_lossy(&response[..split]).into_owned();
        let body = response[split + 4..].to_vec();
        let mut lines = head.lines();
        let status = lines.next().unwrap_or("").to_string();
        let mut headers = HashMap::new();
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }
        (status, headers, body)
    }

    fn get(port: u16, path: &str) -> (String, HashMap<String, String>, Vec<u8>) {
        raw_request(
            port,
            &format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        )
    }

    #[test]
    fn serves_file_with_content_type() {
        let dir = TempDir::new();
        fs::write(dir.path().join("hello.txt"), b"hello").unwrap();
        let (mut server, _logs) = start(dir.path(), true);
        let (status, headers, body) = get(server.port(), "/hello.txt");
        assert!(status.starts_with("HTTP/1.1 200 OK"), "{status}");
        assert_eq!(
            headers.get("content-type").unwrap(),
            "text/plain; charset=utf-8"
        );
        assert_eq!(headers.get("content-length").unwrap(), "5");
        assert_eq!(body, b"hello");
        server.stop();
    }

    #[test]
    fn directory_listing_enabled_and_disabled() {
        let dir = TempDir::new();
        fs::write(dir.path().join("hello.txt"), b"hello").unwrap();
        let (mut server, _logs) = start(dir.path(), true);
        let (status, _headers, body) = get(server.port(), "/");
        assert!(status.starts_with("HTTP/1.1 200 OK"));
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("hello.txt"), "{body}");
        server.stop();

        let (mut server, _logs) = start(dir.path(), false);
        let (status, _h, _b) = get(server.port(), "/");
        assert!(status.starts_with("HTTP/1.1 403 Forbidden"), "{status}");
        server.stop();
    }

    #[test]
    fn directory_without_slash_redirects() {
        let dir = TempDir::new();
        fs::create_dir(dir.path().join("sub")).unwrap();
        let (mut server, _logs) = start(dir.path(), true);
        let (status, headers, _body) = get(server.port(), "/sub");
        assert!(
            status.starts_with("HTTP/1.1 301 Moved Permanently"),
            "{status}"
        );
        assert_eq!(headers.get("location").unwrap(), "/sub/");
        server.stop();
    }

    #[test]
    fn traversal_rejected() {
        let dir = TempDir::new();
        fs::write(dir.path().join("secret.txt"), b"secret").unwrap();
        let (mut server, _logs) = start(dir.path(), true);
        for path in ["/../secret.txt", "/%2e%2e/secret.txt"] {
            let (status, _headers, body) = get(server.port(), path);
            assert!(
                status.starts_with("HTTP/1.1 403 Forbidden"),
                "{path}: {status}"
            );
            assert!(!String::from_utf8_lossy(&body).contains("secret"));
        }
        server.stop();
    }

    #[test]
    fn missing_file_and_unknown_mime() {
        let dir = TempDir::new();
        fs::write(dir.path().join("data.xyz"), b"abc").unwrap();
        let (mut server, _logs) = start(dir.path(), true);
        let (status, _h, _b) = get(server.port(), "/nope.txt");
        assert!(status.starts_with("HTTP/1.1 404 Not Found"));
        let (status, headers, body) = get(server.port(), "/data.xyz");
        assert!(status.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(
            headers.get("content-type").unwrap(),
            "application/octet-stream"
        );
        assert_eq!(body, b"abc");
        server.stop();
    }

    #[test]
    fn post_returns_405() {
        let dir = TempDir::new();
        let (mut server, _logs) = start(dir.path(), true);
        let (status, _h, body) = raw_request(
            server.port(),
            "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(status.starts_with("HTTP/1.1 405 Method Not Allowed"));
        assert_eq!(body, b"Method not allowed");
        server.stop();
    }

    #[test]
    fn head_has_headers_no_body() {
        let dir = TempDir::new();
        fs::write(dir.path().join("hello.txt"), b"hello").unwrap();
        let (mut server, _logs) = start(dir.path(), true);
        let (status, headers, body) =
            raw_request(server.port(), "HEAD /hello.txt HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(status.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(headers.get("content-length").unwrap(), "5");
        assert!(body.is_empty(), "{body:?}");
        server.stop();
    }

    #[test]
    fn listing_dirs_before_files_and_parent_link() {
        let dir = TempDir::new();
        fs::create_dir(dir.path().join("adir")).unwrap();
        fs::write(dir.path().join("b.txt"), b"b").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub/a.txt"), b"a").unwrap();
        let (mut server, _logs) = start(dir.path(), true);

        let (status, _h, body) = get(server.port(), "/sub/");
        let body = String::from_utf8_lossy(&body);
        assert!(status.starts_with("HTTP/1.1 200 OK"));
        assert!(body.contains("<li><a href=\"../\">../</a></li>"));
        assert!(body.contains("Index of /sub/"));

        let (_status, _h, body) = get(server.port(), "/");
        let body = String::from_utf8_lossy(&body);
        let dir_pos = body.find("adir/").unwrap();
        let file_pos = body.find("b.txt").unwrap();
        assert!(dir_pos < file_pos, "{body}");
        assert!(
            !body.contains("href=\"../\""),
            "root should not link parent"
        );
        server.stop();
    }

    #[test]
    fn stop_releases_port_and_bind_failure() {
        let dir = TempDir::new();
        let (mut server, _logs) = start(dir.path(), true);
        let port = server.port();
        server.stop();
        assert!(!server.is_running());
        let rebound = TcpListener::bind(("0.0.0.0", port));
        assert!(rebound.is_ok(), "port {port} still bound: {rebound:?}");
        drop(rebound);

        let occupied = TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let busy_port = occupied.local_addr().unwrap().port();
        let logs = LogQueue::new();
        let mut second = HttpFileServer::new(
            HttpConfig {
                port: busy_port,
                root: dir.path().to_path_buf(),
                allow_directory_listing: true,
            },
            logs.clone(),
        );
        assert!(matches!(second.start(), Err(ServerError::Bind(_))));
        assert!(!second.is_running());
        let lines = logs.drain();
        assert!(lines.iter().any(|l| l.starts_with("Starting HTTP server")));
        assert!(!lines.iter().any(|l| l == "HTTP server started"));
    }
}
