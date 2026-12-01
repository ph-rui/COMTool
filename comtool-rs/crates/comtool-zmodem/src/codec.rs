//! Zmodem 帧编解码：十六进制/二进制头、ZDLE 转义、数据子包、文件偏移。
//!
//! 全部常量与判定顺序照 C# `COMTool.Zmodem.ZmodemCodec`，字节序不能改。

use crate::crc::{crc16, crc32, pack_crc16, pack_crc32, unpack_crc16, unpack_crc32};

pub const FRAME_ZRQINIT: u8 = 0;
pub const FRAME_ZRINIT: u8 = 1;
pub const FRAME_ZSINIT: u8 = 2;
pub const FRAME_ZACK: u8 = 3;
pub const FRAME_ZFILE: u8 = 4;
pub const FRAME_ZSKIP: u8 = 5;
pub const FRAME_ZNAK: u8 = 6;
pub const FRAME_ZABORT: u8 = 7;
pub const FRAME_ZFIN: u8 = 8;
pub const FRAME_ZRPOS: u8 = 9;
pub const FRAME_ZDATA: u8 = 10;
pub const FRAME_ZEOF: u8 = 11;
pub const FRAME_ZFERR: u8 = 12;
pub const FRAME_ZCRC: u8 = 13;
pub const FRAME_ZCHALLENGE: u8 = 14;
pub const FRAME_ZCOMPL: u8 = 15;
pub const FRAME_ZCAN: u8 = 16;
pub const FRAME_ZFREECNT: u8 = 17;
pub const FRAME_ZCOMMAND: u8 = 18;
pub const FRAME_ZSTDERR: u8 = 19;

pub const SUBPACKET_ZCRCE: u8 = 0x68;
pub const SUBPACKET_ZCRCG: u8 = 0x69;
pub const SUBPACKET_ZCRCQ: u8 = 0x6A;
pub const SUBPACKET_ZCRCW: u8 = 0x6B;

pub const ZRINIT_CANFDX: u8 = 0x01;
pub const ZRINIT_CANOVIO: u8 = 0x02;
pub const ZRINIT_CANBRK: u8 = 0x04;
pub const ZRINIT_CANCRY: u8 = 0x08;
pub const ZRINIT_CANLZW: u8 = 0x10;
pub const ZRINIT_CANFC32: u8 = 0x20;
pub const ZRINIT_ESCCTL: u8 = 0x40;
pub const ZRINIT_ESC8: u8 = 0x80;

pub const ZPAD: u8 = 0x2A;
pub const ZDLE: u8 = 0x18;
pub const ZBIN: u8 = 0x41;
pub const ZHEX: u8 = 0x42;
pub const ZBIN32: u8 = 0x43;
pub const XON: u8 = 0x11;
pub const XOFF: u8 = 0x13;
pub const XON_HIGH: u8 = 0x91;
pub const XOFF_HIGH: u8 = 0x93;

const HEX_PREFIX: [u8; 4] = [ZPAD, ZPAD, ZDLE, ZHEX];
const BIN16_PREFIX: [u8; 3] = [ZPAD, ZDLE, ZBIN];
const BIN32_PREFIX: [u8; 3] = [ZPAD, ZDLE, ZBIN32];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderParseStatus {
    Ok,
    NeedMore,
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZHeader {
    pub frame_type: u8,
    pub data: [u8; 4],
    pub crc_len: u8,
    pub raw: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderParseResult {
    pub status: HeaderParseStatus,
    pub header: Option<ZHeader>,
    pub consumed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZSubpacket {
    pub frame_end: u8,
    pub payload: Vec<u8>,
    pub crc_len: u8,
    pub raw_len: usize,
}

impl ZSubpacket {
    pub fn frame_end_frame(&self) -> bool {
        matches!(self.frame_end, SUBPACKET_ZCRCE | SUBPACKET_ZCRCW)
    }

    pub fn ack_expected(&self) -> bool {
        matches!(self.frame_end, SUBPACKET_ZCRCQ | SUBPACKET_ZCRCW)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZError {
    Protocol(String),
    Timeout(String),
    Abort(String),
    Io(String),
}

impl std::fmt::Display for ZError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZError::Protocol(m) | ZError::Timeout(m) | ZError::Abort(m) | ZError::Io(m) => {
                f.write_str(m)
            }
        }
    }
}

impl std::error::Error for ZError {}

pub fn parse_header_at(data: &[u8], offset: usize) -> HeaderParseResult {
    let need_more = || HeaderParseResult {
        status: HeaderParseStatus::NeedMore,
        header: None,
        consumed: 0,
    };
    let invalid = || HeaderParseResult {
        status: HeaderParseStatus::Invalid,
        header: None,
        consumed: 0,
    };

    if offset >= data.len() {
        return need_more();
    }

    let rest = &data[offset..];
    if rest.starts_with(&HEX_PREFIX) {
        return parse_hex_header(data, offset);
    }
    if rest.starts_with(&BIN32_PREFIX) {
        return parse_binary_header(data, offset, 32);
    }
    if rest.starts_with(&BIN16_PREFIX) {
        return parse_binary_header(data, offset, 16);
    }

    for prefix in [&HEX_PREFIX[..], &BIN16_PREFIX[..], &BIN32_PREFIX[..]] {
        if rest.len() < prefix.len() && prefix.starts_with(rest) {
            return need_more();
        }
    }

    invalid()
}

pub fn encode_hex_header(frame_type: u8, data: [u8; 4]) -> Vec<u8> {
    let body = [frame_type, data[0], data[1], data[2], data[3]];
    let crc = pack_crc16(crc16(&body));
    let mut out = Vec::with_capacity(HEX_PREFIX.len() + 14 + 3);
    out.extend_from_slice(&HEX_PREFIX);
    for byte in body.iter().chain(crc.iter()) {
        out.push(hex_digit(byte >> 4));
        out.push(hex_digit(byte & 0x0F));
    }
    out.extend_from_slice(&[0x0D, 0x0A, XON]);
    out
}

pub fn encode_binary_header(frame_type: u8, data: [u8; 4], crc_len: u8) -> Vec<u8> {
    let body = [frame_type, data[0], data[1], data[2], data[3]];
    let mut combined = body.to_vec();
    match crc_len {
        32 => combined.extend_from_slice(&pack_crc32(crc32(&body))),
        16 => combined.extend_from_slice(&pack_crc16(crc16(&body))),
        _ => panic!("crc_len must be 16 or 32"),
    }
    let prefix = if crc_len == 32 {
        BIN32_PREFIX
    } else {
        BIN16_PREFIX
    };
    let mut out = Vec::with_capacity(prefix.len() + combined.len() + 8);
    out.extend_from_slice(&prefix);
    out.extend_from_slice(&encode_zdle(&combined, false, false));
    out
}

pub fn zdle_encode(data: &[u8]) -> Vec<u8> {
    encode_zdle(data, false, false)
}

pub fn encode_zdle(data: &[u8], escape_control: bool, escape_8bit: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 8);
    let mut previous = 0u8;
    for &value in data {
        if should_escape(value, escape_control, escape_8bit, previous) {
            out.push(ZDLE);
            out.push(value ^ 0x40);
        } else {
            out.push(value);
        }
        previous = value;
    }
    out
}

pub fn zdle_decode(data: &[u8], ignore_xon_off: bool) -> Result<Vec<u8>, ZError> {
    let mut out = Vec::with_capacity(data.len());
    let mut index = 0;
    while index < data.len() {
        let value = data[index];
        if value == ZDLE {
            if index + 1 >= data.len() {
                return Err(ZError::Protocol("trailing ZDLE".into()));
            }
            index += 1;
            out.push(decode_zdle_byte(data[index]));
        } else if ignore_xon_off && matches!(value, XON | XOFF | XON_HIGH | XOFF_HIGH) {
            // XON/XOFF 是线路噪声，忽略
        } else {
            out.push(value);
        }
        index += 1;
    }
    Ok(out)
}

pub fn encode_subpacket(payload: &[u8], frame_end: u8, crc_len: u8) -> Vec<u8> {
    if !matches!(
        frame_end,
        SUBPACKET_ZCRCE | SUBPACKET_ZCRCG | SUBPACKET_ZCRCQ | SUBPACKET_ZCRCW
    ) {
        panic!("invalid subpacket frame end");
    }
    if !matches!(crc_len, 16 | 32) {
        panic!("crc_len must be 16 or 32");
    }

    let mut body = payload.to_vec();
    body.push(frame_end);
    let crc = if crc_len == 32 {
        pack_crc32(crc32(&body)).to_vec()
    } else {
        pack_crc16(crc16(&body)).to_vec()
    };

    let mut out = Vec::with_capacity(payload.len() + 16);
    out.extend_from_slice(&encode_zdle(payload, false, false));
    out.push(ZDLE);
    out.push(frame_end);
    out.extend_from_slice(&encode_zdle(&crc, false, false));
    out
}

/// 解析一个数据子包。数据不足返回 `Ok(None)`；CRC 错误返回 `Err(Protocol)`。
pub fn parse_subpacket(data: &[u8], crc_len: u8) -> Result<Option<(ZSubpacket, usize)>, ZError> {
    if !matches!(crc_len, 16 | 32) {
        return Err(ZError::Protocol("crc_len must be 16 or 32".into()));
    }

    let mut delimiter = None;
    let mut index = 0;
    while index < data.len() {
        let value = data[index];
        if value == ZDLE {
            if index + 1 >= data.len() {
                return Ok(None);
            }
            if is_subpacket_end(data[index + 1]) {
                delimiter = Some(index);
                break;
            }
            index += 2;
        } else {
            index += 1;
        }
    }

    let Some(delimiter) = delimiter else {
        return Ok(None);
    };

    let frame_end = data[delimiter + 1];
    let payload = zdle_decode(&data[..delimiter], true)?;
    let Some((crc_bytes, encoded_crc_len)) =
        decode_exactly(&data[delimiter + 2..], crc_len as usize / 8)
    else {
        return Ok(None);
    };

    let mut body = payload.clone();
    body.push(frame_end);
    let (expected, got) = if crc_len == 32 {
        (crc32(&body), unpack_crc32(&crc_bytes))
    } else {
        (crc16(&body) as u32, unpack_crc16(&crc_bytes) as u32)
    };
    if expected != got {
        return Err(ZError::Protocol("bad subpacket CRC".into()));
    }

    let consumed = delimiter + 2 + encoded_crc_len;
    Ok(Some((
        ZSubpacket {
            frame_end,
            payload,
            crc_len,
            raw_len: consumed,
        },
        consumed,
    )))
}

pub fn pack_offset(offset: u32) -> [u8; 4] {
    [
        offset as u8,
        (offset >> 8) as u8,
        (offset >> 16) as u8,
        (offset >> 24) as u8,
    ]
}

pub fn unpack_offset(data: &[u8; 4]) -> u32 {
    (data[0] as u32) | ((data[1] as u32) << 8) | ((data[2] as u32) << 16) | ((data[3] as u32) << 24)
}

fn hex_digit(value: u8) -> u8 {
    match value {
        0..=9 => b'0' + value,
        _ => b'a' + (value - 10),
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn should_escape(value: u8, escape_control: bool, escape_8bit: bool, previous: u8) -> bool {
    if matches!(
        value,
        ZDLE | XON | XOFF | XON_HIGH | XOFF_HIGH | 0x10 | 0x90
    ) {
        return true;
    }
    if escape_control && (value & 0x7F) < 0x20 {
        return true;
    }
    if escape_8bit && (value & 0x80) != 0 {
        return true;
    }
    matches!(value, 0x0D | 0x8D) && (previous & 0x7F) == 0x40
}

fn decode_zdle_byte(value: u8) -> u8 {
    match value {
        0x6C => 0x7F,
        0x6D => 0xFF,
        _ => value ^ 0x40,
    }
}

fn is_subpacket_end(value: u8) -> bool {
    matches!(
        value,
        SUBPACKET_ZCRCE | SUBPACKET_ZCRCG | SUBPACKET_ZCRCQ | SUBPACKET_ZCRCW
    )
}

fn parse_hex_header(data: &[u8], offset: usize) -> HeaderParseResult {
    let need_more = || HeaderParseResult {
        status: HeaderParseStatus::NeedMore,
        header: None,
        consumed: 0,
    };
    let invalid = || HeaderParseResult {
        status: HeaderParseStatus::Invalid,
        header: None,
        consumed: 0,
    };

    let start = offset + HEX_PREFIX.len();
    let hex_end = start + 14;
    if data.len() < hex_end {
        return need_more();
    }

    let mut raw_body = [0u8; 7];
    for (i, slot) in raw_body.iter_mut().enumerate() {
        let hi = hex_value(data[start + i * 2]);
        let lo = hex_value(data[start + i * 2 + 1]);
        let (Some(hi), Some(lo)) = (hi, lo) else {
            return invalid();
        };
        *slot = (hi << 4) | lo;
    }

    let mut index = hex_end;
    if index >= data.len() {
        return need_more();
    }
    if data[index] == 0x0D {
        if index + 1 >= data.len() {
            return need_more();
        }
        if !matches!(data[index + 1], 0x0A | 0x8A) {
            return invalid();
        }
        index += 2;
    } else if data[index] == 0x0A {
        index += 1;
    } else {
        return invalid();
    }

    if index < data.len() && data[index] == XON {
        index += 1;
    }

    let body = &raw_body[..5];
    if crc16(body) != unpack_crc16(&raw_body[5..]) {
        return invalid();
    }

    HeaderParseResult {
        status: HeaderParseStatus::Ok,
        header: Some(ZHeader {
            frame_type: raw_body[0],
            data: [raw_body[1], raw_body[2], raw_body[3], raw_body[4]],
            crc_len: 16,
            raw: data[offset..index].to_vec(),
        }),
        consumed: index - offset,
    }
}

fn parse_binary_header(data: &[u8], offset: usize, crc_len: u8) -> HeaderParseResult {
    let prefix = if crc_len == 32 {
        BIN32_PREFIX
    } else {
        BIN16_PREFIX
    };
    let start = offset + prefix.len();
    let Some((body_and_crc, encoded_len)) =
        decode_exactly(&data[start..], 5 + crc_len as usize / 8)
    else {
        return HeaderParseResult {
            status: HeaderParseStatus::NeedMore,
            header: None,
            consumed: 0,
        };
    };

    let body = &body_and_crc[..5];
    let (expected, got) = if crc_len == 32 {
        (crc32(body), unpack_crc32(&body_and_crc[5..9]))
    } else {
        (crc16(body) as u32, unpack_crc16(&body_and_crc[5..7]) as u32)
    };
    if expected != got {
        return HeaderParseResult {
            status: HeaderParseStatus::Invalid,
            header: None,
            consumed: 0,
        };
    }

    let consumed = prefix.len() + encoded_len;
    HeaderParseResult {
        status: HeaderParseStatus::Ok,
        header: Some(ZHeader {
            frame_type: body_and_crc[0],
            data: [
                body_and_crc[1],
                body_and_crc[2],
                body_and_crc[3],
                body_and_crc[4],
            ],
            crc_len,
            raw: data[offset..offset + consumed].to_vec(),
        }),
        consumed,
    }
}

fn decode_exactly(data: &[u8], count: usize) -> Option<(Vec<u8>, usize)> {
    let mut out = Vec::with_capacity(count);
    let mut index = 0;
    while out.len() < count {
        if index >= data.len() {
            return None;
        }
        let value = data[index];
        index += 1;
        if value == ZDLE {
            if index >= data.len() {
                return None;
            }
            out.push(decode_zdle_byte(data[index]));
            index += 1;
        } else if matches!(value, XON | XOFF | XON_HIGH | XOFF_HIGH) {
            continue;
        } else {
            out.push(value);
        }
    }
    Some((out, index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_header_exact_bytes() {
        assert_eq!(
            encode_hex_header(FRAME_ZRQINIT, [0, 0, 0, 0]),
            b"**\x18B00000000000000\r\n\x11"
        );
        assert_eq!(
            encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x27]),
            b"**\x18B0100000027fed4\r\n\x11"
        );
    }

    #[test]
    fn parse_lrzsz_cr_8a_ending() {
        let raw = encode_hex_header(FRAME_ZFIN, [0; 4]);
        let raw: Vec<u8> = if let Some(i) = raw.windows(3).position(|w| w == b"\r\n\x11") {
            let mut v = raw[..i].to_vec();
            v.extend_from_slice(b"\r\x8a");
            v
        } else {
            panic!("编码头应含 CR LF XON");
        };
        let r = parse_header_at(&raw, 0);
        assert_eq!(r.status, HeaderParseStatus::Ok);
        assert_eq!(r.header.unwrap().frame_type, FRAME_ZFIN);
    }

    #[test]
    fn hex_header_need_more_and_invalid() {
        let raw = encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x27]);
        assert_eq!(
            parse_header_at(&raw[..10], 0).status,
            HeaderParseStatus::NeedMore
        );
        let mut bad = raw.clone();
        bad[8] = if bad[8] == b'F' { b'E' } else { b'F' };
        assert_eq!(parse_header_at(&bad, 0).status, HeaderParseStatus::Invalid);
    }

    #[test]
    fn binary_header_roundtrip() {
        for crc_len in [16u8, 32] {
            let raw = encode_binary_header(FRAME_ZRINIT, [0, 0, 0, 0x27], crc_len);
            let r = parse_header_at(&raw, 0);
            assert_eq!(r.status, HeaderParseStatus::Ok);
            let h = r.header.unwrap();
            assert_eq!(
                (h.frame_type, h.data, h.crc_len),
                (FRAME_ZRINIT, [0, 0, 0, 0x27], crc_len)
            );
            assert_eq!(r.consumed, raw.len());
        }
    }

    #[test]
    fn binary_header_rejects_bad_crc() {
        let mut raw = encode_binary_header(FRAME_ZFIN, [0; 4], 16);
        let last = raw.len() - 1;
        raw[last] ^= 0x01;
        assert_eq!(parse_header_at(&raw, 0).status, HeaderParseStatus::Invalid);
    }

    #[test]
    fn zdle_exact_table() {
        let raw = [
            0x00, 0x01, 0x0D, 0x0A, 0x10, 0x11, 0x13, 0x18, 0x20, 0x7F, 0x8D, 0x90, 0x91, 0x93,
            0xFF,
        ];
        assert_eq!(
            zdle_encode(&raw),
            vec![
                0x00, 0x01, 0x0D, 0x0A, 0x18, 0x50, 0x18, 0x51, 0x18, 0x53, 0x18, 0x58, 0x20, 0x7F,
                0x8D, 0x18, 0xD0, 0x18, 0xD1, 0x18, 0xD3, 0xFF
            ]
        );
        assert_eq!(zdle_decode(&zdle_encode(&raw), false).unwrap(), raw);
        assert_eq!(zdle_decode(b"\x18\x6c", false).unwrap(), vec![0x7F]);
        assert_eq!(zdle_decode(b"\x18\x6d", false).unwrap(), vec![0xFF]);
        assert!(matches!(
            zdle_decode(b"abc\x18", false),
            Err(ZError::Protocol(_))
        ));
    }

    #[test]
    fn zdle_escapes_all_controls_when_requested() {
        let raw = [0x00, 0x01, 0x0D, 0x0A, 0x20, 0x7F, 0xFF];
        assert_eq!(
            encode_zdle(&raw, true, false),
            vec![
                0x18, 0x40, 0x18, 0x41, 0x18, 0x4D, 0x18, 0x4A, 0x20, 0x7F, 0xFF
            ]
        );
    }

    #[test]
    fn zdle_skips_xon_off_when_decoding_subpackets() {
        assert_eq!(zdle_decode(b"a\x11b\x13c\x91d\x93", true).unwrap(), b"abcd");
        assert_eq!(zdle_decode(b"a\x11b", false).unwrap(), b"a\x11b");
    }

    #[test]
    fn subpacket_roundtrip_all_endings_and_crcs() {
        let payload: Vec<u8> = (0u8..64).chain(*b"hello\0\xff").collect();
        for end in [
            SUBPACKET_ZCRCE,
            SUBPACKET_ZCRCG,
            SUBPACKET_ZCRCQ,
            SUBPACKET_ZCRCW,
        ] {
            for crc_len in [16u8, 32] {
                let raw = encode_subpacket(&payload, end, crc_len);
                let (sp, used) = parse_subpacket(&raw, crc_len).unwrap().unwrap();
                assert_eq!(sp.payload, payload);
                assert_eq!(sp.frame_end, end);
                assert_eq!(sp.raw_len, used);
                assert_eq!(used, raw.len());
                assert_eq!(
                    sp.frame_end_frame(),
                    matches!(end, SUBPACKET_ZCRCE | SUBPACKET_ZCRCW)
                );
                assert_eq!(
                    sp.ack_expected(),
                    matches!(end, SUBPACKET_ZCRCQ | SUBPACKET_ZCRCW)
                );
            }
        }
        assert_eq!(
            encode_subpacket(b"abc", SUBPACKET_ZCRCW, 16),
            b"abc\x18k\x59\xd9"
        );
    }

    #[test]
    fn subpacket_incomplete_and_bad_crc() {
        let raw = encode_subpacket(b"abc", SUBPACKET_ZCRCW, 16);
        assert!(parse_subpacket(&raw[..4], 16).unwrap().is_none());
        let mut bad = raw.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0x01;
        assert!(matches!(
            parse_subpacket(&bad, 16),
            Err(ZError::Protocol(_))
        ));
    }

    #[test]
    fn offsets_are_little_endian() {
        assert_eq!(pack_offset(0x0102_0304), [0x04, 0x03, 0x02, 0x01]);
        assert_eq!(unpack_offset(&[0x04, 0x03, 0x02, 0x01]), 0x0102_0304);
    }
}
