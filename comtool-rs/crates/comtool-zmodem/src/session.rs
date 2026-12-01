//! 传输会话：在后台线程跑接收器/发送器，通过通道把出站字节与事件交给 UI。
//!
//! 对应 C# `ZmodemStream` 的会话部分（传输线程、进度回调、取消、结果）。
//! 本模块不写取消序列——由 UI 层负责，避免引擎与前端重复写。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::codec::ZHeader;
use crate::io::Io;
use crate::receiver::{ReceivedFile, Receiver, Reporter};
use crate::sender::{Sender, SenderOptions};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferResult {
    pub is_send: bool,
    pub files: Vec<ReceivedFile>,
    pub temp_dir: Option<PathBuf>,
    pub trailing: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    Progress {
        name: String,
        sent: u64,
        total: Option<u64>,
        is_send: bool,
    },
    Completed(TransferResult),
    Failed(String),
    Cancelled,
}

const TRAILING_LIMIT: usize = 4096;

pub struct Session {
    io: Io,
    out_rx: mpsc::Receiver<Vec<u8>>,
    events: mpsc::Receiver<SessionEvent>,
    cancelled: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Session {
    pub fn start_receive(output_dir: PathBuf, initial: Vec<u8>) -> Self {
        Self::start_receive_with_timeouts(output_dir, initial, Duration::from_secs(30))
    }

    pub fn start_receive_with_timeouts(
        output_dir: PathBuf,
        initial: Vec<u8>,
        data_timeout: Duration,
    ) -> Self {
        let (io, out_rx) = Io::new();
        let (event_tx, events) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));

        let thread_io = io.clone();
        let thread_cancelled = cancelled.clone();
        let thread_finished = finished.clone();
        let handle = thread::Builder::new()
            .name("comtool-zmodem-rx".into())
            .spawn(move || {
                let mut reporter = ChannelReporter {
                    events: event_tx.clone(),
                };
                let mut receiver =
                    Receiver::with_timeout(thread_io.clone(), output_dir.clone(), data_timeout);
                thread_io.feed(&initial);
                let result = receiver.run(&mut reporter);
                let event = match result {
                    Ok(()) => SessionEvent::Completed(TransferResult {
                        is_send: false,
                        files: receiver.files.clone(),
                        temp_dir: Some(output_dir.clone()),
                        trailing: tail(&receiver.trailing),
                    }),
                    Err(_) if thread_cancelled.load(Ordering::SeqCst) => SessionEvent::Cancelled,
                    Err(error) => SessionEvent::Failed(error.to_string()),
                };
                let _ = event_tx.send(event);
                thread_finished.store(true, Ordering::SeqCst);
            })
            .expect("spawn ZMODEM receive thread");

        Self {
            io,
            out_rx,
            events,
            cancelled,
            finished,
            handle: Some(handle),
        }
    }

    pub fn start_send(files: Vec<PathBuf>, initial_header: ZHeader, initial: Vec<u8>) -> Self {
        Self::start_send_with_options(files, initial_header, initial, SenderOptions::default())
    }

    pub fn start_send_with_options(
        files: Vec<PathBuf>,
        initial_header: ZHeader,
        initial: Vec<u8>,
        options: SenderOptions,
    ) -> Self {
        let (io, out_rx) = Io::new();
        let (event_tx, events) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));

        let thread_io = io.clone();
        let thread_cancelled = cancelled.clone();
        let thread_finished = finished.clone();
        let handle = thread::Builder::new()
            .name("comtool-zmodem-tx".into())
            .spawn(move || {
                let mut reporter = ChannelReporter {
                    events: event_tx.clone(),
                };
                let mut sender =
                    Sender::with_options(thread_io.clone(), files, Some(initial_header), options);
                thread_io.feed(&initial);
                let result = sender.run(&mut reporter);
                let event = match result {
                    Ok(()) => SessionEvent::Completed(TransferResult {
                        is_send: true,
                        files: Vec::new(),
                        temp_dir: None,
                        trailing: tail(&sender.trailing),
                    }),
                    Err(_) if thread_cancelled.load(Ordering::SeqCst) => SessionEvent::Cancelled,
                    Err(error) => SessionEvent::Failed(error.to_string()),
                };
                let _ = event_tx.send(event);
                thread_finished.store(true, Ordering::SeqCst);
            })
            .expect("spawn ZMODEM send thread");

        Self {
            io,
            out_rx,
            events,
            cancelled,
            finished,
            handle: Some(handle),
        }
    }

    pub fn feed(&self, data: &[u8]) {
        self.io.feed(data);
    }

    /// 取走引擎本轮写入的全部出站数据块。
    pub fn take_out(&mut self) -> Vec<Vec<u8>> {
        let mut chunks = Vec::new();
        while let Ok(chunk) = self.out_rx.try_recv() {
            chunks.push(chunk);
        }
        chunks
    }

    pub fn take_events(&mut self) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }

    pub fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.io.cancel();
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }

    pub fn io(&self) -> &Io {
        &self.io
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct ChannelReporter {
    events: mpsc::Sender<SessionEvent>,
}

impl Reporter for ChannelReporter {
    fn file_start(&mut self, name: &str, size: Option<u64>, is_send: bool) {
        let _ = self.events.send(SessionEvent::Progress {
            name: name.to_string(),
            sent: 0,
            total: size,
            is_send,
        });
    }

    fn progress(&mut self, name: &str, sent: u64, total: Option<u64>, is_send: bool) {
        let _ = self.events.send(SessionEvent::Progress {
            name: name.to_string(),
            sent,
            total,
            is_send,
        });
    }

    fn file_complete(&mut self, name: &str, is_send: bool) {
        let _ = self.events.send(SessionEvent::Progress {
            name: name.to_string(),
            sent: 0,
            total: None,
            is_send,
        });
    }
}

fn tail(data: &[u8]) -> Vec<u8> {
    if data.len() <= TRAILING_LIMIT {
        data.to_vec()
    } else {
        data[data.len() - TRAILING_LIMIT..].to_vec()
    }
}

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 接收会话的临时目录：`<temp>/comtool-zmodem-<pid>-<nanos>-<seq>`。
pub fn temp_output_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "comtool-zmodem-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    if let Err(error) = std::fs::create_dir_all(&dir) {
        panic!("create ZMODEM temp directory {}: {error}", dir.display());
    }
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{
        FRAME_ZACK, FRAME_ZDATA, FRAME_ZEOF, FRAME_ZFILE, FRAME_ZFIN, FRAME_ZRINIT, FRAME_ZRPOS,
        SUBPACKET_ZCRCE, SUBPACKET_ZCRCW, ZError, encode_binary_header, encode_hex_header,
        encode_subpacket, pack_offset, unpack_offset,
    };
    use crate::reader::Reader;
    use crate::testutil::wait_until;
    use std::time::Instant;

    fn drive(session: &mut Session, peer: &Io, peer_out: &mut mpsc::Receiver<Vec<u8>>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !session.is_finished() && Instant::now() < deadline {
            for chunk in session.take_out() {
                peer.feed(&chunk);
            }
            while let Ok(chunk) = peer_out.try_recv() {
                session.feed(&chunk);
            }
            thread::sleep(Duration::from_millis(1));
        }
        for chunk in session.take_out() {
            peer.feed(&chunk);
        }
        thread::sleep(Duration::from_millis(20));
        while let Ok(chunk) = peer_out.try_recv() {
            session.feed(&chunk);
        }
    }

    fn peer_script_receive_one(peer: Io, body: Vec<u8>, trailing: &'static [u8]) {
        let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
        assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
        let mut meta = b"report.bin\0".to_vec();
        meta.extend_from_slice(format!("{} 0 0 0", body.len()).as_bytes());
        peer.write(&encode_binary_header(FRAME_ZFILE, [0; 4], 32))
            .unwrap();
        peer.write(&encode_subpacket(&meta, SUBPACKET_ZCRCW, 32))
            .unwrap();
        assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
        peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 32))
            .unwrap();
        peer.write(&encode_subpacket(&body, SUBPACKET_ZCRCE, 32))
            .unwrap();
        peer.write(&encode_hex_header(
            FRAME_ZEOF,
            pack_offset(body.len() as u32),
        ))
        .unwrap();
        assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
        peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
        assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
        let mut payload = b"OO".to_vec();
        payload.extend_from_slice(trailing);
        peer.write(&payload).unwrap();
    }

    #[test]
    fn receive_session_emits_progress_and_completed() {
        let body: Vec<u8> = (0..7000u32).map(|i| (i * 13 % 251) as u8).collect();
        let expect = body.clone();
        let out = temp_output_dir();
        let mut session = Session::start_receive(out.clone(), Vec::new());
        let (peer, mut peer_out) = Io::new();
        let peer_clone = peer.clone();
        let script = thread::spawn(move || {
            peer_script_receive_one(peer_clone, body, b"$ ");
        });

        drive(&mut session, &peer, &mut peer_out);
        script.join().unwrap();
        assert!(session.is_finished());

        let events = session.take_events();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::Progress { is_send: false, .. }))
        );
        let completed = events
            .into_iter()
            .find_map(|event| match event {
                SessionEvent::Completed(result) => Some(result),
                _ => None,
            })
            .expect("receive session must complete");
        assert!(!completed.is_send);
        assert_eq!(completed.files.len(), 1);
        assert_eq!(completed.temp_dir.as_deref(), Some(out.as_path()));
        assert_eq!(std::fs::read(&completed.files[0].path).unwrap(), expect);
        assert_eq!(completed.trailing, b"$ ");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn send_session_completes_and_reports_progress() {
        let dir = temp_output_dir();
        let source = dir.join("upload.bin");
        let body: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 241) as u8).collect();
        std::fs::write(&source, &body).unwrap();
        let expect = body.clone();

        let header = ZHeader {
            frame_type: FRAME_ZRINIT,
            data: [0, 0, 0, 0x23],
            crc_len: 16,
            raw: encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23]),
        };
        let mut session = Session::start_send(vec![source.clone()], header, Vec::new());
        let (peer, mut peer_out) = Io::new();
        let peer_clone = peer.clone();
        let script = thread::spawn(move || {
            let mut reader = Reader::new(peer_clone.clone(), Duration::from_secs(5));
            let zfile = reader.read_header(None).unwrap();
            assert_eq!(zfile.frame_type, FRAME_ZFILE);
            let meta = reader.read_subpacket(zfile.crc_len).unwrap();
            assert!(meta.payload.starts_with(b"upload.bin\0"));
            peer_clone
                .write(&encode_hex_header(FRAME_ZRPOS, pack_offset(0)))
                .unwrap();
            let mut received = Vec::new();
            loop {
                let header = reader.read_header(None).unwrap();
                if header.frame_type == FRAME_ZEOF {
                    break;
                }
                assert_eq!(header.frame_type, FRAME_ZDATA);
                assert_eq!(unpack_offset(&header.data) as usize, received.len());
                loop {
                    let subpacket = reader.read_subpacket(32).unwrap();
                    received.extend_from_slice(&subpacket.payload);
                    if subpacket.frame_end_frame() {
                        if subpacket.frame_end == SUBPACKET_ZCRCW {
                            peer_clone
                                .write(&encode_hex_header(
                                    FRAME_ZACK,
                                    pack_offset(received.len() as u32),
                                ))
                                .unwrap();
                        }
                        break;
                    }
                }
            }
            assert_eq!(received, expect);
            peer_clone
                .write(&encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23]))
                .unwrap();
            assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
            peer_clone
                .write(&encode_hex_header(FRAME_ZFIN, [0; 4]))
                .unwrap();
            assert_eq!(reader.read_raw(2).unwrap(), b"OO");
        });

        drive(&mut session, &peer, &mut peer_out);
        script.join().unwrap();
        assert!(session.is_finished());
        let events = session.take_events();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::Progress { is_send: true, .. }))
        );
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::Completed(result) if result.is_send))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancel_wakes_blocked_receiver() {
        let out = temp_output_dir();
        let mut session = Session::start_receive(out.clone(), Vec::new());
        let (peer, _peer_out) = Io::new();
        thread::sleep(Duration::from_millis(30));
        session.cancel();
        let finished = wait_until(|| session.is_finished(), Duration::from_secs(2));
        assert!(finished, "cancel 必须让阻塞读退出");
        let events = session.take_events();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::Cancelled))
        );
        let _ = peer;
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn timeout_reports_failed() {
        let out = temp_output_dir();
        let mut session = Session::start_receive_with_timeouts(
            out.clone(),
            Vec::new(),
            Duration::from_millis(30),
        );
        assert!(wait_until(|| session.is_finished(), Duration::from_secs(2)));
        let events = session.take_events();
        assert!(events.iter().any(
            |event| matches!(event, SessionEvent::Failed(message) if message.contains("timed out"))
        ));
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn trailing_is_capped_at_4096() {
        let out = temp_output_dir();
        let mut session = Session::start_receive(out.clone(), Vec::new());
        let (peer, mut peer_out) = Io::new();
        let peer_clone = peer.clone();
        let script = thread::spawn(move || {
            let mut reader = Reader::new(peer_clone.clone(), Duration::from_secs(5));
            assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
            peer_clone
                .write(&encode_hex_header(FRAME_ZFIN, [0; 4]))
                .unwrap();
            assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
            let mut payload = b"OO".to_vec();
            payload.extend(std::iter::repeat_n(b'x', 5000));
            peer_clone.write(&payload).unwrap();
        });

        drive(&mut session, &peer, &mut peer_out);
        script.join().unwrap();
        let completed = session
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                SessionEvent::Completed(result) => Some(result),
                _ => None,
            })
            .expect("必须完成");
        assert_eq!(completed.trailing.len(), 4096);
        assert!(completed.trailing.iter().all(|&b| b == b'x'));
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn temp_output_dir_is_unique_and_exists() {
        let a = temp_output_dir();
        let b = temp_output_dir();
        assert_ne!(a, b);
        assert!(a.is_dir());
        assert!(b.is_dir());
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn send_missing_file_reports_io_failure() {
        let dir = temp_output_dir();
        let header = ZHeader {
            frame_type: FRAME_ZRINIT,
            data: [0, 0, 0, 0x23],
            crc_len: 16,
            raw: Vec::new(),
        };
        let mut session = Session::start_send(vec![dir.join("missing.bin")], header, Vec::new());
        assert!(wait_until(|| session.is_finished(), Duration::from_secs(2)));
        let events = session.take_events();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::Failed(_)))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_keeps_last_bytes() {
        let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let capped = tail(&data);
        assert_eq!(capped.len(), TRAILING_LIMIT);
        assert_eq!(capped, data[data.len() - TRAILING_LIMIT..]);
        assert_eq!(tail(b"abc"), b"abc");
    }

    #[test]
    fn session_io_feed_reaches_engine() {
        let out = temp_output_dir();
        let mut session = Session::start_receive(out.clone(), Vec::new());
        session.feed(b"**\x18B00000000000000\r\n\x11");
        assert!(wait_until(
            || !session.take_out().is_empty(),
            Duration::from_secs(2)
        ));
        let _ = std::fs::remove_dir_all(&out);
    }
}
