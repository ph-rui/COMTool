//! 每个终端 tab 的 Zmodem 接入层。
//!
//! `pump_rx` 把入站字节先喂给检测器：普通文本照旧进终端，命中
//! `ZRQINIT`/`ZRINIT` 后转入后台会话。会话的出站字节由 UI 每帧取走写回连接，
//! 完成后的残留字节（shell 提示符）写回终端。

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use comtool_zmodem::{
    Detector, Direction, FLUSH_MS, KeywordHighlighter, Session, SessionEvent, TransferResult, ZDLE,
    ZHeader, temp_output_dir,
};

/// 检测到 `ZRINIT` 后等待用户选文件。
#[derive(Debug, Clone)]
pub struct PendingSend {
    pub header: ZHeader,
    pub remainder: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub label: String,
    /// `None` = 不定进度（文件大小未知或尚未开始）。
    pub fraction: Option<f32>,
    pub detail: String,
    pub is_send: bool,
}

pub struct TabZmodem {
    detector: Detector,
    session: Option<Session>,
    pending: Option<PendingSend>,
    /// 发送请求只上报一次，避免每帧重复弹文件对话框。
    request_pending: bool,
    progress: Option<Progress>,
    status: Option<String>,
    results: Vec<TransferResult>,
    timing: Option<Timing>,
    cancelling: bool,
    /// 会话线程启动时刻；用于截图钩子按传输时长自动取消。
    started: Option<Instant>,
    /// 接收会话的临时目录；完成时交给保存流程，失败/取消时删除。
    receive_dir: Option<PathBuf>,
    /// PTY 明文关键字着色器（与 Zmodem 会话互斥）。
    keyword: KeywordHighlighter,
    /// 最后一次普通入站字节的时刻；用于 15 ms 补发暂存前缀。
    last_inbound: Option<Instant>,
}

struct Timing {
    name: String,
    started: Instant,
    start_bytes: u64,
}

impl Default for TabZmodem {
    fn default() -> Self {
        Self::new()
    }
}

impl TabZmodem {
    pub fn new() -> Self {
        Self {
            detector: Detector::new(),
            session: None,
            pending: None,
            request_pending: false,
            progress: None,
            status: None,
            results: Vec::new(),
            timing: None,
            cancelling: false,
            started: None,
            receive_dir: None,
            keyword: KeywordHighlighter::new(),
            last_inbound: None,
        }
    }

    /// 普通字节原样返回给终端；命中检测时启动接收会话或挂起发送请求。
    pub fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        if let Some(session) = &self.session {
            session.feed(data);
            return Vec::new();
        }
        if self.pending.is_some() {
            // 文件选择期间对端会重复 ZRINIT，直接丢弃。
            return Vec::new();
        }

        let result = self.detector.feed(data);
        if let Some(detection) = result.detection {
            self.detector.reset();
            match detection.direction {
                Direction::Receive => self.start_receive(detection.remainder),
                Direction::Send => {
                    self.pending = Some(PendingSend {
                        header: detection.header,
                        remainder: detection.remainder,
                    });
                    self.request_pending = true;
                    self.progress = Some(Progress {
                        label: "Select files to send...".into(),
                        fraction: None,
                        detail: String::new(),
                        is_send: true,
                    });
                }
            }
        }
        let terminal = result.terminal;
        if terminal.is_empty() {
            return terminal;
        }
        self.last_inbound = Some(Instant::now());
        self.keyword.transform(&terminal)
    }

    fn start_receive(&mut self, remainder: Vec<u8>) {
        let directory = temp_output_dir();
        self.receive_dir = Some(directory.clone());
        self.session = Some(Session::start_receive(directory, remainder));
        self.progress = None;
        self.status = None;
        self.timing = None;
        self.cancelling = false;
        self.started = Some(Instant::now());
    }

    /// UI 每次挂起只取一次发送请求（返回后仍保留待发送头，直到 `start_send`）。
    pub fn take_send_request(&mut self) -> Option<PendingSend> {
        if !self.request_pending {
            return None;
        }
        self.request_pending = false;
        self.pending.clone()
    }

    pub fn start_send(&mut self, files: Vec<PathBuf>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        self.request_pending = false;
        self.status = Some("Sending...".into());
        self.progress = Some(Progress {
            label: "Sending...".into(),
            fraction: None,
            detail: String::new(),
            is_send: true,
        });
        self.timing = None;
        self.cancelling = false;
        self.started = Some(Instant::now());
        self.session = Some(Session::start_send(
            files,
            pending.header,
            pending.remainder,
        ));
    }

    pub fn cancel_send(&mut self) {
        self.pending = None;
        self.request_pending = false;
        self.progress = None;
        self.status = Some("File transfer cancelled".into());
        self.timing = None;
    }

    pub fn take_out(&mut self) -> Vec<Vec<u8>> {
        match &mut self.session {
            Some(session) => session.take_out(),
            None => Vec::new(),
        }
    }

    /// 处理会话事件并补发关键字暂存；返回需要写回终端的残留字节。
    pub fn poll(&mut self) -> Vec<u8> {
        let mut trailing = Vec::new();
        if let Some(session) = &mut self.session {
            let events = session.take_events();
            let mut finished = false;
            for event in events {
                match event {
                    SessionEvent::Progress {
                        name,
                        sent,
                        total,
                        is_send,
                    } => self.update_progress(&name, sent, total, is_send),
                    SessionEvent::Completed(result) => {
                        trailing = result.trailing.clone();
                        self.results.push(result);
                        // 临时目录由保存流程处理（成功移动后删除）。
                        self.receive_dir = None;
                        finished = true;
                    }
                    SessionEvent::Failed(message) => {
                        self.status = Some(format!("ZMODEM error: {message}"));
                        self.discard_receive_dir();
                        finished = true;
                    }
                    SessionEvent::Cancelled => {
                        self.status = Some("File transfer cancelled".into());
                        self.discard_receive_dir();
                        finished = true;
                    }
                }
            }
            if finished {
                self.session = None;
                self.progress = None;
                self.timing = None;
                self.cancelling = false;
                self.started = None;
            }
        }
        // 交互回显按字符到达；无后续输入时补发可能是关键字前缀的尾部。
        if let Some(last) = self.last_inbound
            && last.elapsed() >= Duration::from_millis(FLUSH_MS)
        {
            trailing.extend(self.keyword.flush_pending());
            self.last_inbound = None;
        }
        trailing
    }

    /// 是否有暂存的关键字前缀（UI 用于安排 15 ms 后重绘）。
    pub fn has_pending_keyword(&self) -> bool {
        self.keyword.has_pending()
    }

    fn update_progress(&mut self, name: &str, sent: u64, total: Option<u64>, is_send: bool) {
        let total = total.filter(|value| *value > 0);
        let percent = total
            .map(|total| ((sent.saturating_mul(100)) / total).min(100) as u32)
            .unwrap_or(0);

        let restart = self
            .timing
            .as_ref()
            .is_none_or(|timing| timing.name != name);
        if restart {
            self.timing = Some(Timing {
                name: name.to_string(),
                started: Instant::now(),
                start_bytes: sent,
            });
        }

        let mut detail = String::new();
        if let Some(timing) = &self.timing {
            let elapsed = timing.started.elapsed().as_secs_f64().max(0.001);
            let rate = sent.saturating_sub(timing.start_bytes) as f64 / elapsed;
            if rate > 0.0 {
                detail = format!(" {}", format_rate(rate));
                if let Some(total) = total
                    && total > sent
                {
                    detail.push_str(&format!(
                        " ETA {}",
                        format_eta((total - sent) as f64 / rate)
                    ));
                }
            }
        }

        let verb = if is_send { "Sending" } else { "Receiving" };
        self.status = Some(format!("{verb} {name} {percent}%{detail}"));
        self.progress = Some(Progress {
            label: name.to_string(),
            fraction: total.map(|_| percent as f32 / 100.0),
            detail,
            is_send,
        });
    }

    pub fn take_results(&mut self) -> Vec<TransferResult> {
        std::mem::take(&mut self.results)
    }

    pub fn progress(&self) -> Option<&Progress> {
        self.progress.as_ref()
    }

    pub fn status_text(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub fn set_status(&mut self, text: String) {
        self.status = Some(text);
    }

    /// 接收会话的临时目录（完成前存在；失败/取消后删除并置空）。
    pub fn receive_dir(&self) -> Option<&std::path::Path> {
        self.receive_dir.as_deref()
    }

    fn discard_receive_dir(&mut self) {
        if let Some(dir) = self.receive_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// 接收中或等待用户选文件。
    pub fn is_active(&self) -> bool {
        self.session.is_some() || self.pending.is_some()
    }

    /// 已请求取消、等待引擎退出。
    pub fn is_cancelling(&self) -> bool {
        self.cancelling
    }

    /// 会话已运行多久；等待选文件或空闲时为 `None`。
    pub fn active_elapsed(&self) -> Option<Duration> {
        self.started.map(|started| started.elapsed())
    }

    /// 取消当前传输；返回需要写回连接的取消序列（由 UI 写一次）。
    pub fn cancel(&mut self) -> Option<Vec<u8>> {
        if let Some(session) = &mut self.session {
            session.cancel();
            self.cancelling = true;
            self.status = Some("Cancelling...".into());
            return Some(cancel_sequence());
        }
        if self.pending.take().is_some() {
            self.request_pending = false;
            self.progress = None;
            self.status = Some("File transfer cancelled".into());
            self.timing = None;
            return Some(cancel_sequence());
        }
        None
    }
}

/// C# `ZmodemStream.CancelSequence`：8×ZDLE + 8×0x08。
pub fn cancel_sequence() -> Vec<u8> {
    let mut bytes = vec![ZDLE; 8];
    bytes.extend(std::iter::repeat_n(0x08, 8));
    bytes
}

pub fn format_rate(bytes_per_second: f64) -> String {
    if bytes_per_second >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bytes_per_second / (1024.0 * 1024.0))
    } else if bytes_per_second >= 1024.0 {
        format!("{:.1} KB/s", bytes_per_second / 1024.0)
    } else {
        format!("{bytes_per_second:.0} B/s")
    }
}

pub fn format_eta(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (hours, minutes, secs) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours >= 1 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

/// `COMTOOL_RS_ZMODEM_SEND` 钩子与文本弹窗共用的路径解析：
/// 分号或换行分隔，只保留真实存在的文件。
pub fn parse_send_paths(raw: &str) -> Vec<PathBuf> {
    raw.split([';', '\n', '\r'])
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .collect()
}

pub fn is_expired(path: &std::path::Path, age: Duration) -> bool {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|elapsed| elapsed > age)
}

#[cfg(test)]
mod tests {
    use super::*;
    use comtool_zmodem::{FRAME_ZFIN, FRAME_ZRINIT, FRAME_ZRQINIT, encode_hex_header};

    #[test]
    fn formats_rate_and_eta_like_csharp() {
        assert_eq!(format_rate(512.0), "512 B/s");
        assert_eq!(format_rate(1536.0), "1.5 KB/s");
        assert_eq!(format_rate(2.5 * 1024.0 * 1024.0), "2.5 MB/s");
        assert_eq!(format_eta(65.0), "1:05");
        assert_eq!(format_eta(3661.0), "1:01:01");
        assert_eq!(format_eta(-3.0), "0:00");
    }

    #[test]
    fn cancel_sequence_matches_csharp() {
        let sequence = cancel_sequence();
        assert_eq!(sequence.len(), 16);
        assert!(sequence[..8].iter().all(|&b| b == 0x18));
        assert!(sequence[8..].iter().all(|&b| b == 0x08));
    }

    #[test]
    fn plain_text_passes_through() {
        let mut zmodem = TabZmodem::new();
        // 词尾不是任何关键字前缀（"hello" 的 "lo" 是 loading 前缀，会被暂存）。
        assert_eq!(zmodem.feed(b"hello!"), b"hello!");
        assert!(!zmodem.is_active());
        assert!(zmodem.progress().is_none());
    }

    #[test]
    fn zrqinit_starts_receive() {
        let mut zmodem = TabZmodem::new();
        let terminal = zmodem.feed(&encode_hex_header(FRAME_ZRQINIT, [0; 4]));
        assert!(terminal.is_empty());
        assert!(zmodem.is_active());
    }

    #[test]
    fn zrinit_creates_single_send_request() {
        let mut zmodem = TabZmodem::new();
        let terminal = zmodem.feed(&encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23]));
        assert!(terminal.is_empty());
        assert!(zmodem.is_active());
        assert!(zmodem.take_send_request().is_some());
        assert!(zmodem.take_send_request().is_none(), "只上报一次");
        assert_eq!(
            zmodem.progress().map(|p| p.label.as_str()),
            Some("Select files to send...")
        );
    }

    #[test]
    fn bytes_after_request_are_dropped_until_send_starts() {
        let mut zmodem = TabZmodem::new();
        zmodem.feed(&encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23]));
        assert!(zmodem.feed(b"repeat").is_empty());
        assert!(zmodem.take_send_request().is_some());
    }

    #[test]
    fn cancel_pending_returns_sequence_and_clears() {
        let mut zmodem = TabZmodem::new();
        zmodem.feed(&encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23]));
        assert_eq!(zmodem.cancel().unwrap(), cancel_sequence());
        assert!(!zmodem.is_active());
        assert_eq!(zmodem.status_text(), Some("File transfer cancelled"));
    }

    #[test]
    fn other_headers_stay_visible() {
        let mut zmodem = TabZmodem::new();
        let header = encode_hex_header(FRAME_ZFIN, [0; 4]);
        assert_eq!(zmodem.feed(&header), header);
        assert!(!zmodem.is_active());
    }

    #[test]
    fn cancel_removes_receive_temp_dir() {
        let mut zmodem = TabZmodem::new();
        zmodem.feed(&encode_hex_header(FRAME_ZRQINIT, [0; 4]));
        let dir = zmodem
            .receive_dir()
            .expect("接收会话必须创建临时目录")
            .to_path_buf();
        assert!(dir.is_dir());
        assert!(zmodem.cancel().is_some());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while zmodem.is_active() && std::time::Instant::now() < deadline {
            zmodem.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        zmodem.poll();
        assert!(!zmodem.is_active(), "取消后会话必须结束");
        assert!(!dir.exists(), "取消后必须删除临时目录");
        assert_eq!(zmodem.status_text(), Some("File transfer cancelled"));
    }

    #[test]
    fn parse_send_paths_filters_missing() {
        let dir = std::env::temp_dir().join(format!(
            "comtool-zm-hook-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let raw = format!(
            "{};{};{}",
            a.display(),
            dir.join("missing").display(),
            b.display()
        );
        assert_eq!(parse_send_paths(&raw), vec![a, b]);
        assert!(parse_send_paths("").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
