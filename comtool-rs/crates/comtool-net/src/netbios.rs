//! NetBIOS 名称查询（NBSTAT，UDP 137），对齐 C# `NetbiosNameResolver.cs`。
//!
//! 只在反向 DNS 无结果时使用；报文与解析逻辑独立成函数以便单测。

use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 构造 NBSTAT 查询报文（50 字节）。
pub fn encode_request(txid: u16) -> [u8; 50] {
    let mut packet = [0u8; 50];
    packet[0..2].copy_from_slice(&txid.to_be_bytes());
    // flags = 0（查询），QDCOUNT = 1。
    packet[4..6].copy_from_slice(&1u16.to_be_bytes());

    // 被查询名：'*' + 15 个 NUL，做第一层编码。
    let mut name = [0u8; 16];
    name[0] = b'*';
    packet[12] = 0x20;
    for (i, byte) in name.iter().enumerate() {
        packet[13 + i * 2] = b'A' + (byte >> 4);
        packet[14 + i * 2] = b'A' + (byte & 0x0F);
    }
    packet[45] = 0x00;
    packet[46..48].copy_from_slice(&0x0021u16.to_be_bytes()); // QTYPE = NBSTAT
    packet[48..50].copy_from_slice(&0x0001u16.to_be_bytes()); // QCLASS = IN
    packet
}

/// 解析 NBSTAT 响应；只取工作站名（后缀 0x00），其次文件服务器名（0x20）。
pub fn parse_response(buf: &[u8], txid: u16) -> Option<String> {
    if buf.len() < 12 {
        return None;
    }
    if u16::from_be_bytes([buf[0], buf[1]]) != txid {
        return None;
    }
    let flags = u16::from_be_bytes([buf[2], buf[3]]);
    if flags & 0x8000 == 0 || flags & 0x000F != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;

    let mut off = 12usize;
    for _ in 0..qdcount {
        off = skip_name(buf, off)?;
        off += 4;
        if off > buf.len() {
            return None;
        }
    }

    let mut station: Option<String> = None;
    let mut file_server: Option<String> = None;
    for _ in 0..ancount {
        off = skip_name(buf, off)?;
        if off + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[off], buf[off + 1]]);
        let rdlength = u16::from_be_bytes([buf[off + 8], buf[off + 9]]) as usize;
        let rdata = off + 10;
        if rdata + rdlength > buf.len() {
            return None;
        }
        if rtype == 0x0021 && rdlength > 0 {
            parse_nbstat_rdata(
                &buf[rdata..rdata + rdlength],
                &mut station,
                &mut file_server,
            );
        }
        off = rdata + rdlength;
    }

    station.or(file_server)
}

fn parse_nbstat_rdata(
    rdata: &[u8],
    station: &mut Option<String>,
    file_server: &mut Option<String>,
) {
    let count = rdata[0] as usize;
    let body = &rdata[1..];
    for i in 0..count {
        let start = i * 18;
        if start + 18 > body.len() {
            return;
        }
        let entry = &body[start..start + 18];
        let flags = u16::from_be_bytes([entry[16], entry[17]]);
        if flags & 0x8000 != 0 {
            continue; // 组名/工作组名
        }
        let suffix = entry[15];
        let name = decode_name(&entry[..15]);
        if name.is_empty() {
            continue;
        }
        match suffix {
            0x00 if station.is_none() => *station = Some(name),
            0x20 if file_server.is_none() => *file_server = Some(name),
            _ => {}
        }
    }
}

fn decode_name(raw: &[u8]) -> String {
    let end = raw
        .iter()
        .rposition(|b| *b != 0 && *b != b' ')
        .map(|i| i + 1)
        .unwrap_or(0);
    raw[..end]
        .iter()
        .map(|b| (*b as char).to_ascii_lowercase())
        .collect()
}

/// 跳过 DNS 名称（支持压缩指针与普通标签）。
fn skip_name(buf: &[u8], mut off: usize) -> Option<usize> {
    loop {
        let len = *buf.get(off)? as usize;
        if len & 0xC0 == 0xC0 {
            return Some(off + 2);
        }
        if len == 0 {
            return Some(off + 1);
        }
        off += 1 + len;
        if off > buf.len() {
            return None;
        }
    }
}

/// 查询主机的 NetBIOS 名称；超时或任何错误返回 `None`。
pub fn query_name(ip: Ipv4Addr, timeout: Duration) -> Option<String> {
    let txid = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.subsec_nanos() & 0xFFFF) as u16)
        .unwrap_or(1);
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect((ip, 137)).ok()?;
    socket.set_read_timeout(Some(timeout)).ok()?;
    socket.send(&encode_request(txid)).ok()?;
    let mut buf = [0u8; 1024];
    let n = socket.recv(&mut buf).ok()?;
    parse_response(&buf[..n], txid)
}

/// 反向 DNS 结果归一化：IP 回显/空名不算名字；`X.local`（X 无点且 ≤15 字符）剥为短名。
pub fn normalize_reverse_name(name: &str, ip: Ipv4Addr) -> Option<String> {
    if name.is_empty() || name.eq_ignore_ascii_case(&ip.to_string()) {
        return None;
    }
    if name.len() > 6 && name.as_bytes()[name.len() - 6..].eq_ignore_ascii_case(b".local") {
        let short = &name[..name.len() - 6];
        if !short.is_empty() && short.len() <= 15 && !short.contains('.') {
            return Some(short.to_string());
        }
    }
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_nbstat_query() {
        let p = encode_request(0x1234);
        assert_eq!(&p[0..2], &[0x12, 0x34]);
        assert_eq!(&p[2..4], &[0x00, 0x00]);
        assert_eq!(&p[4..6], &[0x00, 0x01]);
        assert_eq!(p[12], 0x20);
        assert_eq!(p[13], b'C');
        assert_eq!(p[45], 0x00);
        assert_eq!(&p[46..48], &[0x00, 0x21]);
        assert_eq!(&p[48..50], &[0x00, 0x01]);
    }

    #[test]
    fn parses_station_name_and_skips_group() {
        let mut r = vec![0u8; 12];
        r[0..2].copy_from_slice(&0x1234u16.to_be_bytes());
        r[2] = 0x84;
        r[6..8].copy_from_slice(&1u16.to_be_bytes());
        r.extend_from_slice(&[0xC0, 0x0C]);
        r.extend_from_slice(&0x0021u16.to_be_bytes());
        r.extend_from_slice(&0x0001u16.to_be_bytes());
        r.extend_from_slice(&0x0000u32.to_be_bytes());
        r.extend_from_slice(&37u16.to_be_bytes()); // 1 + 2×18
        r.push(2);
        let mut group = [b' '; 18];
        group[..9].copy_from_slice(b"WORKGROUP");
        group[15] = 0x00;
        group[16..18].copy_from_slice(&0x8000u16.to_be_bytes());
        r.extend_from_slice(&group);
        let mut station = [b' '; 18];
        station[..7].copy_from_slice(b"DEVUSER");
        station[15] = 0x00;
        r.extend_from_slice(&station);
        assert_eq!(parse_response(&r, 0x1234).as_deref(), Some("devuser"));
    }

    #[test]
    fn rejects_wrong_transaction_and_truncated() {
        assert_eq!(parse_response(&encode_request(1), 2), None);
        assert_eq!(parse_response(&[0u8; 11], 1), None);
    }

    #[test]
    fn normalizes_local_suffix_and_ip() {
        let ip: Ipv4Addr = "192.168.1.5".parse().unwrap();
        assert_eq!(
            normalize_reverse_name("pc1.local", ip).as_deref(),
            Some("pc1")
        );
        assert_eq!(
            normalize_reverse_name("my.host.local", ip).as_deref(),
            Some("my.host.local")
        );
        assert_eq!(normalize_reverse_name("192.168.1.5", ip), None);
        assert_eq!(normalize_reverse_name("", ip), None);
    }
}
