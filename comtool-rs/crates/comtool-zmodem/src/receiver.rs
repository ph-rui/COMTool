//! Zmodem 接收器。
//!
//! 对应 C# `ZmodemReceiver`：先声明 `ZRINIT`，随后按对端帧驱动单文件接收。
//! 文件先写到输出目录中的唯一路径，取消/失败时删除半成品；传输结束把
//! reader 里的残留字节（shell 提示符）留给调用方。

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::codec::{
    FRAME_ZABORT, FRAME_ZACK, FRAME_ZCAN, FRAME_ZDATA, FRAME_ZEOF, FRAME_ZFILE, FRAME_ZFIN,
    FRAME_ZNAK, FRAME_ZRINIT, FRAME_ZRPOS, FRAME_ZRQINIT, FRAME_ZSINIT, FRAME_ZSKIP,
    SUBPACKET_ZCRCW, ZError, ZHeader, ZRINIT_CANFC32, ZRINIT_CANFDX, ZRINIT_CANOVIO,
    encode_hex_header, pack_offset, unpack_offset,
};
use crate::filename::{FileMeta, parse_metadata, unique_path};
use crate::io::Io;
use crate::reader::Reader;

pub trait Reporter {
    fn file_start(&mut self, _name: &str, _size: Option<u64>, _is_send: bool) {}
    fn progress(&mut self, _name: &str, _sent: u64, _total: Option<u64>, _is_send: bool) {}
    fn file_complete(&mut self, _name: &str, _is_send: bool) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedFile {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub expected_size: Option<u64>,
}

enum FileOutcome {
    Ok,
    Finish,
    Skip,
    Error,
}

enum FileEnd {
    Done { offset: u64, finish_after: bool },
    Skip,
}

pub struct Receiver {
    pub io: Io,
    pub output_dir: PathBuf,
    pub max_retries: u32,
    pub files: Vec<ReceivedFile>,
    pub trailing: Vec<u8>,
    reader: Reader,
}

impl Receiver {
    pub fn new(io: Io, output_dir: impl Into<PathBuf>) -> Self {
        Self::with_timeout(io, output_dir, Duration::from_secs(30))
    }

    pub fn with_timeout(io: Io, output_dir: impl Into<PathBuf>, data_timeout: Duration) -> Self {
        let reader = Reader::new(io.clone(), data_timeout);
        Self {
            io,
            output_dir: output_dir.into(),
            max_retries: 5,
            files: Vec::new(),
            trailing: Vec::new(),
            reader,
        }
    }

    pub fn run(&mut self, sink: &mut dyn Reporter) -> Result<(), ZError> {
        self.send_zrinit();
        loop {
            let header = match self.reader.read_header(None) {
                Ok(header) => header,
                Err(ZError::Protocol(_)) => {
                    self.send_zrinit();
                    continue;
                }
                Err(error) => return Err(error),
            };

            match header.frame_type {
                FRAME_ZRQINIT => self.send_zrinit(),
                FRAME_ZSINIT => {
                    self.reader.read_subpacket(header.crc_len)?;
                    self.send_zack(1);
                }
                FRAME_ZFILE => {
                    if matches!(self.receive_file(&header, sink)?, FileOutcome::Finish) {
                        self.send_header(FRAME_ZFIN, [0; 4]);
                        self.read_oo()?;
                        self.trailing = self.reader.drain();
                        return Ok(());
                    }
                }
                FRAME_ZFIN => {
                    self.send_header(FRAME_ZFIN, [0; 4]);
                    self.read_oo()?;
                    self.trailing = self.reader.drain();
                    return Ok(());
                }
                FRAME_ZSKIP => {}
                FRAME_ZABORT | FRAME_ZCAN => {
                    return Err(ZError::Abort("sender aborted the transfer".into()));
                }
                FRAME_ZNAK => self.send_zrinit(),
                _ => {}
            }
        }
    }

    fn receive_file(
        &mut self,
        header: &ZHeader,
        sink: &mut dyn Reporter,
    ) -> Result<FileOutcome, ZError> {
        let metadata = match self.reader.read_subpacket(header.crc_len) {
            Ok(packet) => packet,
            Err(ZError::Protocol(_)) => {
                self.send_header(FRAME_ZNAK, [0; 4]);
                self.reader.clear_buffer();
                return Ok(FileOutcome::Error);
            }
            Err(error) => return Err(error),
        };

        let meta: FileMeta = parse_metadata(&metadata.payload);
        let path = unique_path(&self.output_dir, &meta.name);
        let mut file = File::create(&path)
            .map_err(|e| ZError::Io(format!("create {}: {e}", path.display())))?;
        sink.file_start(&meta.name, meta.size, false);

        let outcome = self.receive_file_body(&mut file, header.crc_len, &meta, sink);
        let flush = file.flush();
        drop(file);

        match outcome {
            Ok(FileEnd::Skip) => {
                try_delete(&path);
                Ok(FileOutcome::Skip)
            }
            Ok(FileEnd::Done {
                offset,
                finish_after,
            }) => {
                flush.map_err(|e| ZError::Io(format!("flush {}: {e}", path.display())))?;
                self.files.push(ReceivedFile {
                    name: meta.name.clone(),
                    path,
                    size: offset,
                    expected_size: meta.size,
                });
                sink.file_complete(&meta.name, false);
                if finish_after {
                    Ok(FileOutcome::Finish)
                } else {
                    self.send_zrinit();
                    Ok(FileOutcome::Ok)
                }
            }
            Err(error) => {
                try_delete(&path);
                Err(error)
            }
        }
    }

    fn receive_file_body(
        &mut self,
        file: &mut File,
        crc_len: u8,
        meta: &FileMeta,
        sink: &mut dyn Reporter,
    ) -> Result<FileEnd, ZError> {
        let mut offset: u64 = 0;
        let mut retries = 0u32;
        self.send_zrpos(0);

        loop {
            let next = match self.reader.read_header(None) {
                Ok(header) => header,
                Err(ZError::Protocol(error)) => {
                    retries += 1;
                    if retries > self.max_retries {
                        return Err(ZError::Protocol(error));
                    }
                    self.reader.clear_buffer();
                    self.send_zrpos(offset);
                    continue;
                }
                Err(error) => return Err(error),
            };

            match next.frame_type {
                FRAME_ZDATA => {
                    let data_offset = u64::from(unpack_offset(&next.data));
                    if data_offset != offset {
                        retries += 1;
                        if retries > self.max_retries {
                            return Err(ZError::Abort("sender keeps sending a bad offset".into()));
                        }
                        self.send_zrpos(offset);
                        continue;
                    }

                    match self.receive_data_frames(file, crc_len, offset, meta, sink)? {
                        Some(finished) => {
                            offset = finished;
                            retries = 0;
                        }
                        None => {
                            retries += 1;
                            if retries > self.max_retries {
                                return Err(ZError::Abort(
                                    "too many data checksum failures".into(),
                                ));
                            }
                        }
                    }
                }
                FRAME_ZEOF => {
                    let eof_offset = u64::from(unpack_offset(&next.data));
                    if eof_offset != offset {
                        retries += 1;
                        if retries > self.max_retries {
                            return Err(ZError::Abort("ZEOF offset does not match".into()));
                        }
                        self.send_zrpos(offset);
                        continue;
                    }
                    return Ok(FileEnd::Done {
                        offset,
                        finish_after: false,
                    });
                }
                FRAME_ZFIN => {
                    return Ok(FileEnd::Done {
                        offset,
                        finish_after: true,
                    });
                }
                FRAME_ZSKIP => return Ok(FileEnd::Skip),
                FRAME_ZABORT | FRAME_ZCAN => {
                    return Err(ZError::Abort("sender aborted the transfer".into()));
                }
                FRAME_ZNAK => {
                    retries += 1;
                    if retries > self.max_retries {
                        return Err(ZError::Abort("too many ZNAK frames".into()));
                    }
                    self.send_zrpos(offset);
                }
                _ => {}
            }
        }
    }

    /// 读一个 `ZDATA` 后的所有子包。CRC 错误时请求 `ZRPOS(offset)` 并返回 `None`。
    fn receive_data_frames(
        &mut self,
        file: &mut File,
        crc_len: u8,
        mut offset: u64,
        meta: &FileMeta,
        sink: &mut dyn Reporter,
    ) -> Result<Option<u64>, ZError> {
        loop {
            let subpacket = match self.reader.read_subpacket(crc_len) {
                Ok(packet) => packet,
                Err(ZError::Protocol(_)) => {
                    self.reader.clear_buffer();
                    self.send_zrpos(offset);
                    return Ok(None);
                }
                Err(error) => return Err(error),
            };

            file.write_all(&subpacket.payload)
                .map_err(|e| ZError::Io(format!("write data: {e}")))?;
            offset += subpacket.payload.len() as u64;
            sink.progress(&meta.name, offset, meta.size, false);

            if subpacket.ack_expected() && !subpacket.frame_end_frame() {
                self.send_zack(offset);
            }
            if subpacket.frame_end_frame() {
                if subpacket.frame_end == SUBPACKET_ZCRCW {
                    self.send_zack(offset);
                }
                return Ok(Some(offset));
            }
        }
    }

    fn send_zrinit(&mut self) {
        let flags = ZRINIT_CANFDX | ZRINIT_CANOVIO | ZRINIT_CANFC32;
        self.send_header(FRAME_ZRINIT, [0, 0, 0, flags]);
    }

    fn send_zrpos(&mut self, offset: u64) {
        self.send_header(FRAME_ZRPOS, pack_offset(offset as u32));
    }

    fn send_zack(&mut self, offset: u64) {
        self.send_header(FRAME_ZACK, pack_offset(offset as u32));
    }

    fn send_header(&mut self, frame_type: u8, data: [u8; 4]) {
        let _ = self.io.write(&encode_hex_header(frame_type, data));
    }

    fn read_oo(&mut self) -> Result<(), ZError> {
        match self.reader.read_raw(2) {
            Ok(data) if data == b"OO" => Ok(()),
            Ok(data) => {
                self.reader.prepend(&data);
                Ok(())
            }
            Err(ZError::Timeout(_)) | Err(ZError::Io(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

fn try_delete(path: &Path) {
    let _ = std::fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{SUBPACKET_ZCRCE, SUBPACKET_ZCRCQ, encode_binary_header, encode_subpacket};
    use crate::testutil::{wait_until, wire};
    use std::thread;

    struct Null;

    impl Reporter for Null {
        fn progress(&mut self, _: &str, _: u64, _: Option<u64>, _: bool) {}
        fn file_complete(&mut self, _: &str, _: bool) {}
    }

    struct Record {
        progress: Vec<(String, u64)>,
        started: Vec<String>,
        completed: Vec<String>,
    }

    impl Reporter for Record {
        fn file_start(&mut self, name: &str, _size: Option<u64>, _is_send: bool) {
            self.started.push(name.to_string());
        }
        fn progress(&mut self, name: &str, sent: u64, _total: Option<u64>, _is_send: bool) {
            self.progress.push((name.to_string(), sent));
        }
        fn file_complete(&mut self, name: &str, _is_send: bool) {
            self.completed.push(name.to_string());
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "comtool-zm-recv-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn send_metadata(peer: &Io, name: &str, size: usize, crc_len: u8) {
        let mut meta = format!("{name}\0").into_bytes();
        meta.extend_from_slice(format!("{size} 1700000000 100644 0").as_bytes());
        peer.write(&encode_binary_header(FRAME_ZFILE, [0; 4], crc_len))
            .unwrap();
        peer.write(&encode_subpacket(&meta, SUBPACKET_ZCRCW, crc_len))
            .unwrap();
    }

    #[test]
    fn receives_one_file_with_crc32() {
        let (peer, mine) = wire();
        let out = temp_dir("one");
        let data: Vec<u8> = (0..65536u32).map(|i| (i * 31 % 251) as u8).collect();
        let expect = data.clone();

        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                let initial = reader.read_header(None).unwrap();
                assert_eq!(initial.frame_type, FRAME_ZRINIT);
                send_metadata(&peer, "file.bin", expect.len(), 32);
                let pos = reader.read_header(None).unwrap();
                assert_eq!(pos.frame_type, FRAME_ZRPOS);
                assert_eq!(unpack_offset(&pos.data), 0);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 32))
                    .unwrap();
                peer.write(&encode_subpacket(&expect, SUBPACKET_ZCRCE, 32))
                    .unwrap();
                peer.write(&encode_hex_header(
                    FRAME_ZEOF,
                    pack_offset(expect.len() as u32),
                ))
                .unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        let mut sink = Record {
            progress: Vec::new(),
            started: Vec::new(),
            completed: Vec::new(),
        };
        receiver.run(&mut sink).unwrap();
        script.join().unwrap();

        assert_eq!(receiver.files.len(), 1);
        assert_eq!(receiver.files[0].size, 65536);
        assert_eq!(receiver.files[0].expected_size, Some(65536));
        assert_eq!(std::fs::read(&receiver.files[0].path).unwrap(), data);
        assert_eq!(sink.started, vec!["file.bin".to_string()]);
        assert_eq!(sink.completed, vec!["file.bin".to_string()]);
        assert!(sink.progress.iter().any(|(_, sent)| *sent == 65536));
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn receives_two_files() {
        let (peer, mine) = wire();
        let out = temp_dir("two");
        let payload = b"second file body";

        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                send_metadata(&peer, "a.txt", 3, 16);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 16))
                    .unwrap();
                peer.write(&encode_subpacket(b"abc", SUBPACKET_ZCRCE, 16))
                    .unwrap();
                peer.write(&encode_hex_header(FRAME_ZEOF, pack_offset(3)))
                    .unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);

                send_metadata(&peer, "b.txt", payload.len(), 16);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 16))
                    .unwrap();
                peer.write(&encode_subpacket(payload, SUBPACKET_ZCRCE, 16))
                    .unwrap();
                peer.write(&encode_hex_header(
                    FRAME_ZEOF,
                    pack_offset(payload.len() as u32),
                ))
                .unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        receiver.run(&mut Null).unwrap();
        script.join().unwrap();

        assert_eq!(receiver.files.len(), 2);
        assert_eq!(std::fs::read(&receiver.files[0].path).unwrap(), b"abc");
        assert_eq!(std::fs::read(&receiver.files[1].path).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn receives_empty_file() {
        let (peer, mine) = wire();
        let out = temp_dir("empty");

        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                send_metadata(&peer, "empty.bin", 0, 32);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 32))
                    .unwrap();
                peer.write(&encode_subpacket(&[], SUBPACKET_ZCRCE, 32))
                    .unwrap();
                peer.write(&encode_hex_header(FRAME_ZEOF, pack_offset(0)))
                    .unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        receiver.run(&mut Null).unwrap();
        script.join().unwrap();

        assert_eq!(receiver.files.len(), 1);
        assert_eq!(receiver.files[0].size, 0);
        assert_eq!(std::fs::metadata(&receiver.files[0].path).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn bad_offset_requests_zrpos() {
        let (peer, mine) = wire();
        let out = temp_dir("offset");

        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                send_metadata(&peer, "x.bin", 3, 16);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(5), 16))
                    .unwrap();
                let pos = reader.read_header(None).unwrap();
                assert_eq!(pos.frame_type, FRAME_ZRPOS);
                assert_eq!(unpack_offset(&pos.data), 0);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 16))
                    .unwrap();
                peer.write(&encode_subpacket(b"xyz", SUBPACKET_ZCRCE, 16))
                    .unwrap();
                peer.write(&encode_hex_header(FRAME_ZEOF, pack_offset(3)))
                    .unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        receiver.run(&mut Null).unwrap();
        script.join().unwrap();
        assert_eq!(std::fs::read(&receiver.files[0].path).unwrap(), b"xyz");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn zcrcw_is_acknowledged_and_zcrcq_midstream_too() {
        let (peer, mine) = wire();
        let out = temp_dir("acks");

        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                send_metadata(&peer, "acks.bin", 6, 32);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 32))
                    .unwrap();
                peer.write(&encode_subpacket(b"abc", SUBPACKET_ZCRCQ, 32))
                    .unwrap();
                let ack = reader.read_header(None).unwrap();
                assert_eq!(ack.frame_type, FRAME_ZACK);
                assert_eq!(unpack_offset(&ack.data), 3);
                peer.write(&encode_subpacket(b"def", SUBPACKET_ZCRCW, 32))
                    .unwrap();
                let ack = reader.read_header(None).unwrap();
                assert_eq!(ack.frame_type, FRAME_ZACK);
                assert_eq!(unpack_offset(&ack.data), 6);
                peer.write(&encode_hex_header(FRAME_ZEOF, pack_offset(6)))
                    .unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        receiver.run(&mut Null).unwrap();
        script.join().unwrap();
        assert_eq!(std::fs::read(&receiver.files[0].path).unwrap(), b"abcdef");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn zskip_deletes_partial() {
        let (peer, mine) = wire();
        let out = temp_dir("skip");
        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                send_metadata(&peer, "skip.bin", 10, 16);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                peer.write(&encode_hex_header(FRAME_ZSKIP, [0; 4])).unwrap();
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        receiver.run(&mut Null).unwrap();
        script.join().unwrap();
        assert!(receiver.files.is_empty());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn abort_deletes_partial_and_errors() {
        let (peer, mine) = wire();
        let out = temp_dir("abort");
        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                send_metadata(&peer, "abort.bin", 100, 16);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 16))
                    .unwrap();
                peer.write(&encode_subpacket(b"partial", SUBPACKET_ZCRCW, 16))
                    .unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZACK);
                peer.write(&encode_hex_header(FRAME_ZCAN, [0; 4])).unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        let error = receiver.run(&mut Null).unwrap_err();
        assert!(matches!(error, ZError::Abort(_)));
        script.join().unwrap();
        assert!(receiver.files.is_empty());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn trailing_prompt_survives() {
        let (peer, mine) = wire();
        let out = temp_dir("trailing");
        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO$ ").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        receiver.run(&mut Null).unwrap();
        script.join().unwrap();
        assert_eq!(receiver.trailing, b"$ ");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn failed_metadata_subpacket_sends_nak_and_retries() {
        let (peer, mine) = wire();
        let out = temp_dir("nak");

        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                // ZFILE 后的元数据子包 CRC 故意写坏。
                peer.write(&encode_hex_header(FRAME_ZFILE, [0; 4])).unwrap();
                let mut bad = encode_subpacket(b"bad.bin\00010 0 0 0", SUBPACKET_ZCRCW, 16);
                let last = bad.len() - 1;
                bad[last] ^= 0xFF;
                peer.write(&bad).unwrap();
                let nak = reader.read_header(None).unwrap();
                assert_eq!(nak.frame_type, FRAME_ZNAK);

                // 重发正确的 ZFILE 与元数据。
                send_metadata(&peer, "good.bin", 2, 16);
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 16))
                    .unwrap();
                peer.write(&encode_subpacket(b"hi", SUBPACKET_ZCRCE, 16))
                    .unwrap();
                peer.write(&encode_hex_header(FRAME_ZEOF, pack_offset(2)))
                    .unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        receiver.run(&mut Null).unwrap();
        script.join().unwrap();
        assert_eq!(receiver.files.len(), 1);
        assert_eq!(receiver.files[0].name, "good.bin");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn duplicate_names_get_unique_paths() {
        let (peer, mine) = wire();
        let out = temp_dir("dupe");

        let script = {
            let peer = peer.clone();
            thread::spawn(move || {
                let mut reader = Reader::new(peer.clone(), Duration::from_secs(5));
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                for body in [b"one".as_slice(), b"two".as_slice()] {
                    send_metadata(&peer, "same.txt", body.len(), 16);
                    assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRPOS);
                    peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 16))
                        .unwrap();
                    peer.write(&encode_subpacket(body, SUBPACKET_ZCRCE, 16))
                        .unwrap();
                    peer.write(&encode_hex_header(
                        FRAME_ZEOF,
                        pack_offset(body.len() as u32),
                    ))
                    .unwrap();
                    assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
                }
                peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
                assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZFIN);
                peer.write(b"OO").unwrap();
            })
        };

        let mut receiver = Receiver::with_timeout(mine, &out, Duration::from_secs(5));
        receiver.run(&mut Null).unwrap();
        script.join().unwrap();
        assert_eq!(receiver.files.len(), 2);
        assert_ne!(receiver.files[0].path, receiver.files[1].path);
        assert_eq!(std::fs::read(&receiver.files[1].path).unwrap(), b"two");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn cancel_flag_wakes_receiver() {
        let (peer, mine) = wire();
        let out = temp_dir("cancel");
        let io = mine.clone();

        let thread_out = out.clone();
        let handle = thread::spawn(move || {
            let mut receiver = Receiver::with_timeout(io, &thread_out, Duration::from_secs(30));
            receiver.run(&mut Null)
        });

        assert!(wait_until(
            || peer.drain().iter().any(|&b| b == 0x18),
            Duration::from_secs(2)
        ));
        mine.cancel();
        let result = handle.join().unwrap();
        assert!(matches!(result, Err(ZError::Abort(_))));
        let _ = std::fs::remove_dir_all(&out);
    }
}
