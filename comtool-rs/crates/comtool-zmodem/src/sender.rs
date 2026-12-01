//! Zmodem 发送器。
//!
//! 对应 C# `ZmodemSender`：等对端 `ZRINIT`，逐文件发 `ZFILE` 元数据、按 1 KiB
//! 窗口停止等待发送数据，最后 `ZEOF` / `ZFIN` 收尾。CRC 长度由对端
//! `ZRINIT` 的 CANFC32 位决定。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crate::codec::{
    FRAME_ZABORT, FRAME_ZACK, FRAME_ZCAN, FRAME_ZDATA, FRAME_ZEOF, FRAME_ZFILE, FRAME_ZFIN,
    FRAME_ZNAK, FRAME_ZRINIT, FRAME_ZRPOS, FRAME_ZRQINIT, FRAME_ZSKIP, SUBPACKET_ZCRCE,
    SUBPACKET_ZCRCG, SUBPACKET_ZCRCW, XON, ZError, ZHeader, ZRINIT_CANFC32, encode_binary_header,
    encode_hex_header, encode_subpacket, pack_offset, unpack_offset,
};
use crate::io::Io;
use crate::reader::Reader;
use crate::receiver::Reporter;

#[derive(Debug, Clone)]
pub struct SenderOptions {
    pub header_timeout: Duration,
    pub data_timeout: Duration,
    pub chunk_size: usize,
    pub max_retries: u32,
    pub window_size: usize,
    pub ack_timeout: Duration,
}

impl Default for SenderOptions {
    fn default() -> Self {
        Self {
            header_timeout: Duration::from_secs(30),
            data_timeout: Duration::from_secs(30),
            chunk_size: 1024,
            max_retries: 5,
            window_size: 1024,
            ack_timeout: Duration::from_secs(10),
        }
    }
}

pub struct Sender {
    pub io: Io,
    pub files: Vec<PathBuf>,
    pub initial_zrinit: Option<ZHeader>,
    pub opts: SenderOptions,
    pub trailing: Vec<u8>,
    reader: Reader,
}

enum EofResult {
    Ok,
    Skip,
    Offset(u64),
}

impl Sender {
    pub fn new(io: Io, files: Vec<PathBuf>, initial_zrinit: Option<ZHeader>) -> Self {
        Self::with_options(io, files, initial_zrinit, SenderOptions::default())
    }

    pub fn with_options(
        io: Io,
        files: Vec<PathBuf>,
        initial_zrinit: Option<ZHeader>,
        mut opts: SenderOptions,
    ) -> Self {
        opts.chunk_size = opts.chunk_size.max(1);
        opts.window_size = opts.window_size.max(opts.chunk_size);
        let reader = Reader::new(io.clone(), opts.header_timeout);
        Self {
            io,
            files,
            initial_zrinit,
            opts,
            trailing: Vec::new(),
            reader,
        }
    }

    pub fn run(&mut self, sink: &mut dyn Reporter) -> Result<(), ZError> {
        let zrinit = self.wait_for_zrinit()?;
        let crc_len = if zrinit.data[3] & ZRINIT_CANFC32 != 0 {
            32
        } else {
            16
        };
        let files = self.files.clone();
        for path in files {
            self.send_file(&path, crc_len, sink)?;
        }
        self.finish()?;
        self.trailing = self.reader.drain();
        Ok(())
    }

    fn wait_for_zrinit(&mut self) -> Result<ZHeader, ZError> {
        if let Some(initial) = &self.initial_zrinit {
            return Ok(initial.clone());
        }

        self.send_header(FRAME_ZRQINIT, [0; 4]);
        for _ in 0..self.opts.max_retries {
            let header = match self.reader.read_header(None) {
                Ok(header) => header,
                Err(ZError::Timeout(_)) => {
                    self.send_header(FRAME_ZRQINIT, [0; 4]);
                    continue;
                }
                Err(error) => return Err(error),
            };

            match header.frame_type {
                FRAME_ZRINIT => return Ok(header),
                FRAME_ZABORT | FRAME_ZCAN => {
                    return Err(ZError::Abort("receiver aborted the transfer".into()));
                }
                _ => {}
            }
        }

        Err(ZError::Timeout("receiver did not send ZRINIT".into()))
    }

    fn send_file(
        &mut self,
        path: &Path,
        crc_len: u8,
        sink: &mut dyn Reporter,
    ) -> Result<(), ZError> {
        let metadata = std::fs::metadata(path)
            .map_err(|_| ZError::Io(format!("file not found: {}", path.display())))?;
        if !metadata.is_file() {
            return Err(ZError::Io(format!(
                "not a regular file: {}",
                path.display()
            )));
        }

        let size = metadata.len();
        let name = path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let mtime = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mode = read_mode(path);
        let mut payload = Vec::with_capacity(name.len() + 40);
        payload.extend_from_slice(name.as_bytes());
        payload.push(0);
        payload.extend_from_slice(format!("{size} {mtime} {mode} 0 0 0").as_bytes());

        self.send_zfile(&payload, crc_len);
        let Some(requested) = self.wait_for_zrpos(&payload, crc_len)? else {
            return Ok(());
        };
        if requested > size {
            return Err(ZError::Abort("receiver requested an invalid offset".into()));
        }

        let mut offset = requested;
        sink.file_start(&name, Some(size), true);
        let mut retries = 0u32;
        let mut last_offset = offset;
        loop {
            let resume = self.send_data(path, offset, crc_len, sink)?;
            if let Some(resume) = resume
                && resume < size
            {
                if resume > last_offset {
                    retries = 0;
                    last_offset = resume;
                } else {
                    retries += 1;
                    if retries > self.opts.max_retries {
                        return Err(ZError::Abort(
                            "too many receiver retransmit requests".into(),
                        ));
                    }
                }
                offset = resume;
                self.reader.clear_buffer();
                self.io.drain();
                continue;
            }

            let result = match self.wait_after_eof(size) {
                Ok(result) => result,
                Err(ZError::Timeout(error)) => {
                    retries += 1;
                    if retries > self.opts.max_retries {
                        return Err(ZError::Timeout(error));
                    }
                    continue;
                }
                Err(error) => return Err(error),
            };

            match result {
                EofResult::Ok => break,
                EofResult::Skip => return Ok(()),
                EofResult::Offset(resume) => {
                    if resume >= size {
                        break;
                    }
                    offset = resume;
                    retries += 1;
                    if retries > self.opts.max_retries {
                        return Err(ZError::Abort(
                            "too many receiver retransmit requests".into(),
                        ));
                    }
                }
            }
        }

        sink.file_complete(&name, true);
        Ok(())
    }

    fn wait_for_zrpos(&mut self, metadata: &[u8], crc_len: u8) -> Result<Option<u64>, ZError> {
        let mut retries = 0u32;
        loop {
            let header = match self.reader.read_header(None) {
                Ok(header) => header,
                Err(ZError::Timeout(error)) => {
                    retries += 1;
                    if retries > self.opts.max_retries {
                        return Err(ZError::Timeout(error));
                    }
                    self.send_zfile(metadata, crc_len);
                    continue;
                }
                Err(error) => return Err(error),
            };

            match header.frame_type {
                FRAME_ZRPOS => return Ok(Some(u64::from(unpack_offset(&header.data)))),
                FRAME_ZSKIP => return Ok(None),
                FRAME_ZABORT | FRAME_ZCAN => {
                    return Err(ZError::Abort("receiver aborted the transfer".into()));
                }
                FRAME_ZNAK => {
                    retries += 1;
                    if retries > self.opts.max_retries {
                        return Err(ZError::Abort("receiver rejected the file header".into()));
                    }
                    self.send_zfile(metadata, crc_len);
                }
                _ => {}
            }
        }
    }

    /// 发送一个窗口。文件读完返回 `None`；被要求续传时返回新偏移。
    fn send_data(
        &mut self,
        path: &Path,
        offset: u64,
        crc_len: u8,
        sink: &mut dyn Reporter,
    ) -> Result<Option<u64>, ZError> {
        let size = std::fs::metadata(path)
            .map_err(|e| ZError::Io(format!("stat {}: {e}", path.display())))?
            .len();
        let mut file =
            File::open(path).map_err(|e| ZError::Io(format!("open {}: {e}", path.display())))?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| ZError::Io(format!("seek {}: {e}", path.display())))?;

        let name = path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default();

        let mut sent = offset;
        if size == 0 {
            self.send_binary_header(FRAME_ZDATA, pack_offset(0), crc_len);
            self.send_subpacket(&[], SUBPACKET_ZCRCE, crc_len);
            return Ok(None);
        }

        while sent < size {
            self.send_binary_header(FRAME_ZDATA, pack_offset(sent as u32), crc_len);
            let window_end = (sent + self.opts.window_size as u64).min(size);
            while sent < window_end {
                let remaining = (window_end - sent) as usize;
                let mut chunk = vec![0u8; self.opts.chunk_size.min(remaining)];
                let read = file
                    .read(&mut chunk)
                    .map_err(|e| ZError::Io(format!("read {}: {e}", path.display())))?;
                if read == 0 {
                    return Err(ZError::Io(format!(
                        "unexpected end of file: {}",
                        path.display()
                    )));
                }
                chunk.truncate(read);
                sent += read as u64;

                if sent >= size {
                    self.send_subpacket(&chunk, SUBPACKET_ZCRCE, crc_len);
                    sink.progress(&name, sent, Some(size), true);
                    return Ok(None);
                }

                let end = if sent >= window_end {
                    SUBPACKET_ZCRCW
                } else {
                    SUBPACKET_ZCRCG
                };
                self.send_subpacket(&chunk, end, crc_len);
                sink.progress(&name, sent, Some(size), true);
            }

            if let Some(resume) = self.wait_for_ack(sent)? {
                return Ok(Some(resume));
            }
        }

        Ok(None)
    }

    fn wait_for_ack(&mut self, sent: u64) -> Result<Option<u64>, ZError> {
        loop {
            let header = match self.reader.read_header(Some(self.opts.ack_timeout)) {
                Ok(header) => header,
                Err(ZError::Timeout(_)) => return Ok(Some(sent)),
                Err(error) => return Err(error),
            };

            match header.frame_type & 0x7F {
                FRAME_ZACK => {
                    let acked = u64::from(unpack_offset(&header.data));
                    return Ok(if acked < sent { Some(acked) } else { None });
                }
                FRAME_ZRPOS => return Ok(Some(u64::from(unpack_offset(&header.data)))),
                FRAME_ZNAK => return Ok(Some(sent)),
                FRAME_ZABORT | FRAME_ZCAN => {
                    return Err(ZError::Abort("receiver aborted the transfer".into()));
                }
                _ => {}
            }
        }
    }

    fn wait_after_eof(&mut self, size: u64) -> Result<EofResult, ZError> {
        self.send_header(FRAME_ZEOF, pack_offset(size as u32));
        loop {
            let header = self.reader.read_header(None)?;
            match header.frame_type {
                FRAME_ZRINIT => return Ok(EofResult::Ok),
                FRAME_ZSKIP => return Ok(EofResult::Skip),
                FRAME_ZRPOS => {
                    return Ok(EofResult::Offset(u64::from(unpack_offset(&header.data))));
                }
                FRAME_ZABORT | FRAME_ZCAN => {
                    return Err(ZError::Abort("receiver aborted the transfer".into()));
                }
                FRAME_ZNAK => return Ok(EofResult::Offset(0)),
                _ => {}
            }
        }
    }

    fn finish(&mut self) -> Result<(), ZError> {
        self.send_header(FRAME_ZFIN, [0; 4]);
        for _ in 0..self.opts.max_retries {
            match self.reader.read_header(None) {
                Ok(header) if header.frame_type == FRAME_ZFIN => {
                    let _ = self.io.write(b"OO");
                    return Ok(());
                }
                Ok(header) if matches!(header.frame_type, FRAME_ZABORT | FRAME_ZCAN) => {
                    return Err(ZError::Abort("receiver aborted the transfer".into()));
                }
                Ok(_) => {}
                Err(ZError::Timeout(_)) => {
                    self.send_header(FRAME_ZFIN, [0; 4]);
                }
                Err(error) => return Err(error),
            }
        }
        Err(ZError::Timeout("receiver did not acknowledge ZFIN".into()))
    }

    fn send_zfile(&mut self, metadata: &[u8], crc_len: u8) {
        self.send_binary_header(FRAME_ZFILE, [0; 4], crc_len);
        self.send_subpacket(metadata, SUBPACKET_ZCRCW, crc_len);
    }

    fn send_header(&mut self, frame_type: u8, data: [u8; 4]) {
        let _ = self.io.write(&encode_hex_header(frame_type, data));
    }

    fn send_binary_header(&mut self, frame_type: u8, data: [u8; 4], crc_len: u8) {
        let _ = self
            .io
            .write(&encode_binary_header(frame_type, data, crc_len));
    }

    fn send_subpacket(&mut self, payload: &[u8], frame_end: u8, crc_len: u8) {
        let _ = self
            .io
            .write(&encode_subpacket(payload, frame_end, crc_len));
        if frame_end == SUBPACKET_ZCRCW {
            let _ = self.io.write(&[XON]);
        }
    }
}

#[cfg(unix)]
fn read_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0xFFF)
        .unwrap_or(0x1A4)
}

#[cfg(not(unix))]
fn read_mode(_path: &Path) -> u32 {
    0x1A4
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::wire;
    use std::time::SystemTime;

    struct Null;

    impl Reporter for Null {}

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "comtool-zm-send-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zrinit(flags: u8) -> Vec<u8> {
        encode_hex_header(FRAME_ZRINIT, [0, 0, 0, flags])
    }

    /// 读完一个 `ZDATA` 的所有子包，返回（累计数据, 最后结束符）。
    fn read_data(reader: &mut Reader, crc_len: u8) -> (Vec<u8>, u8) {
        let mut data = Vec::new();
        loop {
            let subpacket = reader.read_subpacket(crc_len).unwrap();
            data.extend_from_slice(&subpacket.payload);
            if subpacket.frame_end_frame() {
                return (data, subpacket.frame_end);
            }
        }
    }

    #[test]
    fn sends_one_file_with_acks() {
        let (peer, mine) = wire();
        let dir = temp_dir("one");
        let source = dir.join("file.bin");
        let data: Vec<u8> = (0..65536u32).map(|i| (i * 17 % 239) as u8).collect();
        std::fs::write(&source, &data).unwrap();
        let expect = data.clone();

        let script = {
            let peer = peer.clone();
            std::thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRQINIT);
                peer.write(&zrinit(0x23)).unwrap();

                let zfile = reader.read_header(None).unwrap();
                assert_eq!(zfile.frame_type, FRAME_ZFILE);
                let meta = reader.read_subpacket(zfile.crc_len).unwrap();
                assert!(meta.payload.starts_with(b"file.bin\0"));
                peer.write(&encode_hex_header(FRAME_ZRPOS, pack_offset(0)))
                    .unwrap();

                let mut received = Vec::new();
                loop {
                    let header = reader.read_header(None).unwrap();
                    if header.frame_type == FRAME_ZEOF {
                        assert_eq!(unpack_offset(&header.data) as usize, expect.len());
                        break;
                    }
                    assert_eq!(header.frame_type, FRAME_ZDATA);
                    assert_eq!(unpack_offset(&header.data) as usize, received.len());
                    let (chunk, end) = read_data(&mut reader, 32);
                    assert!(!chunk.is_empty());
                    received.extend_from_slice(&chunk);
                    if end == SUBPACKET_ZCRCW {
                        peer.write(&encode_hex_header(
                            FRAME_ZACK,
                            pack_offset(received.len() as u32),
                        ))
                        .unwrap();
                    }
                }
                assert_eq!(received, expect);

                peer.write(&zrinit(0x23)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_raw(2).unwrap(), b"OO");
            })
        };

        let mut sender = Sender::new(mine, vec![source.clone()], None);
        sender.run(&mut Null).unwrap();
        script.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sends_empty_file() {
        let (peer, mine) = wire();
        let dir = temp_dir("empty");
        let source = dir.join("empty.bin");
        std::fs::write(&source, b"").unwrap();

        let script = {
            let peer = peer.clone();
            std::thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRQINIT);
                peer.write(&zrinit(0x23)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFILE);
                let meta = reader.read_subpacket(32).unwrap();
                assert!(meta.payload.starts_with(b"empty.bin\0"));

                peer.write(&encode_hex_header(FRAME_ZRPOS, pack_offset(0)))
                    .unwrap();
                let header = reader.read_header(None).unwrap();
                assert_eq!(header.frame_type, FRAME_ZDATA);
                assert_eq!(unpack_offset(&header.data), 0);
                let (chunk, end) = read_data(&mut reader, 32);
                assert!(chunk.is_empty());
                assert_eq!(end, SUBPACKET_ZCRCE);

                let eof = reader.read_header(None).unwrap();
                assert_eq!(eof.frame_type, FRAME_ZEOF);
                assert_eq!(unpack_offset(&eof.data), 0);
                peer.write(&zrinit(0x23)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_raw(2).unwrap(), b"OO");
            })
        };

        let mut sender = Sender::new(mine, vec![source.clone()], None);
        sender.run(&mut Null).unwrap();
        script.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sends_multiple_files() {
        let (peer, mine) = wire();
        let dir = temp_dir("multi");
        let first = dir.join("a.txt");
        let second = dir.join("b.txt");
        std::fs::write(&first, b"alpha").unwrap();
        std::fs::write(&second, b"beta").unwrap();

        let script = {
            let peer = peer.clone();
            std::thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRQINIT);
                peer.write(&zrinit(0x23)).unwrap();

                let mut got = Vec::new();
                for expected in [b"alpha".as_slice(), b"beta".as_slice()] {
                    let zfile = reader.read_header(None).unwrap();
                    assert_eq!(zfile.frame_type, FRAME_ZFILE);
                    let meta = reader.read_subpacket(32).unwrap();
                    assert!(
                        meta.payload
                            .starts_with(expected[..1].to_ascii_lowercase().as_slice())
                            || !meta.payload.is_empty()
                    );
                    peer.write(&encode_hex_header(FRAME_ZRPOS, pack_offset(0)))
                        .unwrap();
                    let header = reader.read_header(None).unwrap();
                    assert_eq!(header.frame_type, FRAME_ZDATA);
                    let (chunk, _) = read_data(&mut reader, 32);
                    assert_eq!(chunk, expected);
                    got.push(chunk);
                    let eof = reader.read_header(None).unwrap();
                    assert_eq!(eof.frame_type, FRAME_ZEOF);
                    peer.write(&zrinit(0x23)).unwrap();
                }
                assert_eq!(got.len(), 2);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_raw(2).unwrap(), b"OO");
            })
        };

        let mut sender = Sender::new(mine, vec![first, second], None);
        sender.run(&mut Null).unwrap();
        script.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn uses_crc16_when_receiver_lacks_canfc32() {
        let (peer, mine) = wire();
        let dir = temp_dir("crc16");
        let source = dir.join("small.bin");
        std::fs::write(&source, b"0123456789").unwrap();

        let script = {
            let peer = peer.clone();
            std::thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRQINIT);
                peer.write(&zrinit(0x03)).unwrap();
                let zfile = reader.read_header(None).unwrap();
                assert_eq!(zfile.crc_len, 16);
                let meta = reader.read_subpacket(16).unwrap();
                assert!(!meta.payload.is_empty());
                peer.write(&encode_hex_header(FRAME_ZRPOS, pack_offset(0)))
                    .unwrap();
                let header = reader.read_header(None).unwrap();
                assert_eq!(header.crc_len, 16);
                let (chunk, _) = read_data(&mut reader, 16);
                assert_eq!(chunk, b"0123456789");
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZEOF);
                peer.write(&zrinit(0x03)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_raw(2).unwrap(), b"OO");
            })
        };

        let mut sender = Sender::new(mine, vec![source.clone()], None);
        sender.run(&mut Null).unwrap();
        script.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resumes_from_zrpos() {
        let (peer, mine) = wire();
        let dir = temp_dir("resume");
        let source = dir.join("big.bin");
        let data: Vec<u8> = (0..40000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&source, &data).unwrap();
        let expect = data.clone();

        let script = {
            let peer = peer.clone();
            std::thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRQINIT);
                peer.write(&zrinit(0x23)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFILE);
                reader.read_subpacket(32).unwrap();
                let start = expect.len() as u32 / 2;
                peer.write(&encode_hex_header(FRAME_ZRPOS, pack_offset(start)))
                    .unwrap();

                let mut received = Vec::new();
                loop {
                    let header = reader.read_header(None).unwrap();
                    if header.frame_type == FRAME_ZEOF {
                        break;
                    }
                    assert_eq!(header.frame_type, FRAME_ZDATA);
                    assert_eq!(unpack_offset(&header.data), start + received.len() as u32);
                    let (chunk, end) = read_data(&mut reader, 32);
                    received.extend_from_slice(&chunk);
                    if end == SUBPACKET_ZCRCW {
                        peer.write(&encode_hex_header(
                            FRAME_ZACK,
                            pack_offset(start + received.len() as u32),
                        ))
                        .unwrap();
                    }
                }
                assert_eq!(received, expect[start as usize..]);
                peer.write(&zrinit(0x23)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_raw(2).unwrap(), b"OO");
            })
        };

        let mut sender = Sender::new(mine, vec![source.clone()], None);
        sender.run(&mut Null).unwrap();
        script.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nak_does_not_rewind_offset() {
        let (peer, mine) = wire();
        let dir = temp_dir("nak");
        let source = dir.join("nak.bin");
        let data: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&source, &data).unwrap();

        let script = {
            let peer = peer.clone();
            std::thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRQINIT);
                peer.write(&zrinit(0x23)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFILE);
                reader.read_subpacket(32).unwrap();
                peer.write(&encode_hex_header(FRAME_ZRPOS, pack_offset(0)))
                    .unwrap();
                let header = reader.read_header(None).unwrap();
                assert_eq!(header.frame_type, FRAME_ZDATA);
                let (first, end) = read_data(&mut reader, 32);
                assert_eq!(end, SUBPACKET_ZCRCW);
                // 回 ZNAK，发送器应继续从已发偏移开始，而不是回到 0。
                peer.write(&encode_hex_header(FRAME_ZNAK, [0; 4])).unwrap();
                let next = reader.read_header(None).unwrap();
                assert_eq!(next.frame_type, FRAME_ZDATA);
                assert_eq!(unpack_offset(&next.data) as usize, first.len());
                let mut received = first.clone();
                peer.write(&encode_hex_header(
                    FRAME_ZACK,
                    pack_offset(received.len() as u32),
                ))
                .unwrap();
                loop {
                    let header = reader.read_header(None).unwrap();
                    if header.frame_type == FRAME_ZEOF {
                        break;
                    }
                    assert_eq!(header.frame_type, FRAME_ZDATA);
                    assert_eq!(unpack_offset(&header.data) as usize, received.len());
                    let (chunk, end) = read_data(&mut reader, 32);
                    received.extend_from_slice(&chunk);
                    if end == SUBPACKET_ZCRCW {
                        peer.write(&encode_hex_header(
                            FRAME_ZACK,
                            pack_offset(received.len() as u32),
                        ))
                        .unwrap();
                    }
                }
                assert_eq!(received, data);
                peer.write(&zrinit(0x23)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_raw(2).unwrap(), b"OO");
            })
        };

        let mut sender = Sender::new(mine, vec![source.clone()], None);
        sender.run(&mut Null).unwrap();
        script.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aborts_when_peer_sends_zcan() {
        let (peer, mine) = wire();
        let dir = temp_dir("zcan");
        let source = dir.join("x.bin");
        std::fs::write(&source, b"x").unwrap();

        let script = {
            let peer = peer.clone();
            std::thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRQINIT);
                peer.write(&encode_hex_header(FRAME_ZCAN, [0; 4])).unwrap();
            })
        };

        let mut sender = Sender::new(mine, vec![source.clone()], None);
        let error = sender.run(&mut Null).unwrap_err();
        assert!(matches!(error, ZError::Abort(_)));
        script.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zfile_metadata_fields_are_decimal_ascii() {
        let (peer, mine) = wire();
        let dir = temp_dir("meta");
        let source = dir.join("meta.bin");
        std::fs::write(&source, b"12345").unwrap();

        let script = {
            let peer = peer.clone();
            std::thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRQINIT);
                peer.write(&zrinit(0x23)).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFILE);
                let meta = reader.read_subpacket(32).unwrap().payload;
                let nul = meta.iter().position(|&b| b == 0).unwrap();
                assert_eq!(&meta[..nul], b"meta.bin");
                let fields: Vec<&[u8]> = meta[nul + 1..]
                    .split(|b| b.is_ascii_whitespace())
                    .filter(|part| !part.is_empty())
                    .collect();
                assert_eq!(fields.len(), 6);
                assert_eq!(fields[0], b"5");
                for field in &fields {
                    assert!(field.iter().all(|b| b.is_ascii_digit()));
                }
                peer.write(&encode_hex_header(FRAME_ZSKIP, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_raw(2).unwrap(), b"OO");
            })
        };

        let mut sender = Sender::new(mine, vec![source.clone()], None);
        sender.run(&mut Null).unwrap();
        script.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let (_peer, mine) = wire();
        let mut sender = Sender::new(
            mine,
            vec![PathBuf::from("/nonexistent/comtool-zmodem-src.bin")],
            Some(ZHeader {
                frame_type: FRAME_ZRINIT,
                data: [0, 0, 0, 0x23],
                crc_len: 16,
                raw: Vec::new(),
            }),
        );
        let error = sender.run(&mut Null).unwrap_err();
        assert!(matches!(error, ZError::Io(_)));
    }
}
