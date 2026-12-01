//! 头与子包的读缓冲。
//!
//! 对应 C# `ZmodemReader`：缓冲区只保留协议尚未消费的字节，传输结束后
//! 调用方用 `drain` 取回残留（shell 提示符等）还给终端。

use std::time::Duration;

use crate::codec::{
    HeaderParseStatus, ZDLE, ZError, ZHeader, ZPAD, ZSubpacket, parse_header_at, parse_subpacket,
};
use crate::io::Io;

pub struct Reader {
    io: Io,
    buffer: Vec<u8>,
    read_timeout: Duration,
}

impl Reader {
    pub fn new(io: Io, read_timeout: Duration) -> Self {
        Self {
            io,
            buffer: Vec::new(),
            read_timeout,
        }
    }

    pub fn io(&self) -> &Io {
        &self.io
    }

    pub fn read_timeout(&self) -> Duration {
        self.read_timeout
    }

    pub fn set_read_timeout(&mut self, timeout: Duration) {
        self.read_timeout = timeout;
    }

    pub fn read_header(&mut self, timeout: Option<Duration>) -> Result<ZHeader, ZError> {
        loop {
            if self.buffer.is_empty() {
                self.read_more(timeout)?;
                continue;
            }

            self.check_cancel()?;

            let Some(star) = self.buffer.iter().position(|&b| b == ZPAD) else {
                self.keep_tail(7);
                self.read_more(timeout)?;
                continue;
            };

            if star > 0 {
                self.buffer.drain(..star);
            }

            let result = parse_header_at(&self.buffer, 0);
            match result.status {
                HeaderParseStatus::Ok => {
                    self.buffer.drain(..result.consumed);
                    return result
                        .header
                        .ok_or_else(|| ZError::Protocol("header parse lost payload".into()));
                }
                HeaderParseStatus::NeedMore => {
                    self.read_more(timeout)?;
                }
                HeaderParseStatus::Invalid => {
                    self.buffer.drain(..1);
                }
            }
        }
    }

    pub fn read_subpacket(&mut self, crc_len: u8) -> Result<ZSubpacket, ZError> {
        loop {
            if self.buffer.is_empty() {
                self.read_more(None)?;
                continue;
            }

            self.check_cancel()?;
            match parse_subpacket(&self.buffer, crc_len)? {
                Some((packet, consumed)) => {
                    self.buffer.drain(..consumed);
                    return Ok(packet);
                }
                None => self.read_more(None)?,
            }
        }
    }

    pub fn read_raw(&mut self, count: usize) -> Result<Vec<u8>, ZError> {
        if count == 0 {
            return Ok(Vec::new());
        }
        while self.buffer.len() < count {
            self.read_more(None)?;
        }
        Ok(self.buffer.drain(..count).collect())
    }

    pub fn prepend(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let mut merged = Vec::with_capacity(data.len() + self.buffer.len());
        merged.extend_from_slice(data);
        merged.append(&mut self.buffer);
        self.buffer = merged;
    }

    pub fn clear_buffer(&mut self) {
        self.buffer.clear();
    }

    /// 内部残留 + 队列中未消费的字节，交给终端。
    pub fn drain(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.buffer);
        out.extend(self.io.drain());
        out
    }

    fn read_more(&mut self, timeout: Option<Duration>) -> Result<(), ZError> {
        let data = self
            .io
            .read_some(8192, Some(timeout.unwrap_or(self.read_timeout)))?;
        if data.is_empty() {
            return Err(ZError::Io("ZMODEM stream closed".into()));
        }
        self.buffer.extend_from_slice(&data);
        Ok(())
    }

    fn keep_tail(&mut self, count: usize) {
        if self.buffer.len() > count {
            let drop = self.buffer.len() - count;
            self.buffer.drain(..drop);
        }
    }

    fn check_cancel(&self) -> Result<(), ZError> {
        let mut run = 0;
        for &value in &self.buffer {
            if value == ZDLE {
                run += 1;
                if run >= 8 {
                    return Err(ZError::Abort("peer cancelled the transfer".into()));
                }
            } else {
                run = 0;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{FRAME_ZRINIT, encode_hex_header};

    #[test]
    fn reader_scans_garbage_and_split_headers() {
        let (io, _out) = Io::new();
        let header = encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23]);
        let mut first = vec![b'x'; 30];
        first.extend_from_slice(&header);
        io.feed(&first);
        let mut reader = Reader::new(io.clone(), Duration::from_secs(1));
        let parsed = reader.read_header(None).unwrap();
        assert_eq!(parsed.frame_type, FRAME_ZRINIT);

        for byte in &header {
            io.feed(&[*byte]);
        }
        assert_eq!(reader.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
    }

    #[test]
    fn reader_detects_peer_cancel_run() {
        let (io, _out) = Io::new();
        io.feed(&[0x18; 8]);
        let mut reader = Reader::new(io, Duration::from_secs(1));
        assert!(matches!(reader.read_header(None), Err(ZError::Abort(_))));
    }

    #[test]
    fn drain_returns_internal_then_io_bytes() {
        let (io, _out) = Io::new();
        io.feed(b"tail-from-io");
        let mut reader = Reader::new(io.clone(), Duration::from_millis(50));
        io.feed(b"more");
        assert_eq!(reader.drain(), b"tail-from-iomore");
        // 再次读取会阻塞在超时上，说明队列已空。
        assert!(matches!(reader.read_raw(1), Err(ZError::Timeout(_))));
    }

    #[test]
    fn prepend_restores_consumed_bytes() {
        let (io, _out) = Io::new();
        io.feed(b"OO$ ");
        let mut reader = Reader::new(io, Duration::from_secs(1));
        let head = reader.read_raw(2).unwrap();
        assert_eq!(head, b"OO");
        reader.prepend(&head);
        assert_eq!(reader.read_raw(4).unwrap(), b"OO$ ");
    }
}
