//! 在终端字节流里寻找 Zmodem 会话起点。
//!
//! 可能构成头的尾部字节会扣留到下一块；命中 `ZRQINIT` 表示对端发文件（本端接收），
//! 命中 `ZRINIT` 表示对端准备接收（本端发送）。其余字节原样交给终端。

use crate::codec::{
    FRAME_ZRINIT, FRAME_ZRQINIT, HeaderParseStatus, ZHeader, ZPAD, parse_header_at,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Receive,
    Send,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub direction: Direction,
    pub header: ZHeader,
    pub remainder: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetectionResult {
    pub terminal: Vec<u8>,
    pub detection: Option<Detection>,
}

#[derive(Debug, Default)]
pub struct Detector {
    pending: Vec<u8>,
}

impl Detector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.pending.clear();
    }

    pub fn feed(&mut self, data: &[u8]) -> DetectionResult {
        if data.is_empty() {
            return DetectionResult::default();
        }

        let mut buffer = Vec::with_capacity(self.pending.len() + data.len());
        buffer.extend_from_slice(&self.pending);
        buffer.extend_from_slice(data);
        self.pending.clear();

        let mut terminal = Vec::with_capacity(buffer.len());
        let mut index = 0;
        while index < buffer.len() {
            let Some(star) = buffer[index..].iter().position(|&b| b == ZPAD) else {
                terminal.extend_from_slice(&buffer[index..]);
                break;
            };
            let star = index + star;

            terminal.extend_from_slice(&buffer[index..star]);
            let result = parse_header_at(&buffer, star);
            if result.status == HeaderParseStatus::Ok
                && let Some(header) = result.header
            {
                if matches!(header.frame_type, FRAME_ZRQINIT | FRAME_ZRINIT) {
                    let remainder_start = star + result.consumed;
                    let direction = if header.frame_type == FRAME_ZRQINIT {
                        Direction::Receive
                    } else {
                        Direction::Send
                    };
                    return DetectionResult {
                        terminal,
                        detection: Some(Detection {
                            direction,
                            header,
                            remainder: buffer[remainder_start..].to_vec(),
                        }),
                    };
                }

                terminal.extend_from_slice(&buffer[star..star + result.consumed]);
                index = star + result.consumed;
                continue;
            }

            if result.status == HeaderParseStatus::NeedMore {
                self.pending = buffer[star..].to_vec();
                return DetectionResult {
                    terminal,
                    detection: None,
                };
            }

            terminal.push(buffer[star]);
            index = star + 1;
        }

        DetectionResult {
            terminal,
            detection: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{FRAME_ZFIN, encode_hex_header};

    fn zrq() -> Vec<u8> {
        encode_hex_header(FRAME_ZRQINIT, [0; 4])
    }

    fn zri() -> Vec<u8> {
        encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23])
    }

    #[test]
    fn plain_text_passes_through() {
        let mut d = Detector::new();
        let r = d.feed(b"hello world");
        assert_eq!(r.terminal, b"hello world");
        assert!(r.detection.is_none());
    }

    #[test]
    fn zrqinit_is_receive_and_zrinit_is_send() {
        let mut d = Detector::new();
        let r = d.feed(&zrq());
        assert!(r.terminal.is_empty());
        assert_eq!(r.detection.unwrap().direction, Direction::Receive);

        let mut d = Detector::new();
        let mut raw = b"before".to_vec();
        raw.extend(zri());
        let r = d.feed(&raw);
        assert_eq!(r.terminal, b"before");
        assert_eq!(r.detection.unwrap().direction, Direction::Send);
    }

    #[test]
    fn detection_keeps_remainder() {
        let mut d = Detector::new();
        let mut raw = b"pre".to_vec();
        raw.extend(zri());
        raw.extend(b"after");
        let r = d.feed(&raw);
        assert_eq!(r.terminal, b"pre");
        assert_eq!(r.detection.unwrap().remainder, b"after");
    }

    #[test]
    fn header_split_at_every_boundary() {
        let header = zrq();
        // 末尾的 XON 是可选的：前 20 字节（含 CRLF）已经构成完整头。
        for split in 1..header.len() - 1 {
            let mut d = Detector::new();
            assert!(
                d.feed(&header[..split]).detection.is_none(),
                "split={split}"
            );
            let r = d.feed(&header[split..]);
            assert!(r.detection.is_some(), "split={split}");
        }
    }

    #[test]
    fn header_split_byte_by_byte() {
        let header = zri();
        let mut d = Detector::new();
        let mut terminal = Vec::new();
        let mut detection = None;
        for byte in header {
            let r = d.feed(&[byte]);
            terminal.extend_from_slice(&r.terminal);
            if r.detection.is_some() {
                detection = r.detection;
                break;
            }
        }
        assert!(terminal.is_empty());
        assert_eq!(detection.unwrap().direction, Direction::Send);
    }

    #[test]
    fn invalid_header_returns_star_and_keeps_scanning() {
        let mut d = Detector::new();
        let mut raw = b"**\x18Z".to_vec();
        raw.extend(zrq());
        let r = d.feed(&raw);
        assert_eq!(r.terminal, b"**\x18Z");
        assert_eq!(r.detection.unwrap().direction, Direction::Receive);
    }

    #[test]
    fn other_valid_header_is_terminal_text() {
        let mut d = Detector::new();
        let raw = encode_hex_header(FRAME_ZFIN, [0; 4]);
        let r = d.feed(&raw);
        assert_eq!(r.terminal, raw);
        assert!(r.detection.is_none());
    }

    #[test]
    fn reset_drops_pending() {
        let header = zrq();
        let mut d = Detector::new();
        assert!(d.feed(&header[..6]).detection.is_none());
        d.reset();
        let r = d.feed(&header[6..]);
        assert!(r.detection.is_none());
        assert_eq!(r.terminal, &header[6..]);
    }

    #[test]
    fn empty_feed_changes_nothing() {
        let mut d = Detector::new();
        assert_eq!(d.feed(b""), DetectionResult::default());
    }
}
