//! 扫描输入解析，行为对齐 C# `NetworkScanTargets.cs`。
//!
//! 关键点：
//! - 各段先 `trim`，再按十进制非负整数解析（拒绝 `+1`、`0x10`、内部空白）；
//! - 任一段非法时五个字段共用同一文案；
//! - 网段允许 `.0` 与 `.255`，一段最多 256 个地址。

use std::net::Ipv4Addr;

/// 「IP 地址范围」五字段解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubnetRange {
    pub octets: [u8; 3],
    pub from: u8,
    pub to: u8,
}

impl SubnetRange {
    /// 解析五段输入。错误文本与 C# 原文一致。
    pub fn parse(
        octet1: &str,
        octet2: &str,
        octet3: &str,
        from: &str,
        to: &str,
    ) -> Result<Self, String> {
        let mut octets = [0u8; 3];
        for (slot, text) in octets.iter_mut().zip([octet1, octet2, octet3]) {
            *slot = parse_octet(text).ok_or_else(octet_error)?;
        }
        let from = parse_octet(from).ok_or_else(octet_error)?;
        let to = parse_octet(to).ok_or_else(octet_error)?;
        if to < from {
            return Err("范围结束值不能小于起始值".to_string());
        }
        Ok(Self { octets, from, to })
    }

    /// 按起始值升序展开地址（含两端）。
    pub fn addresses(&self) -> Vec<Ipv4Addr> {
        (self.from..=self.to)
            .map(|last| Ipv4Addr::new(self.octets[0], self.octets[1], self.octets[2], last))
            .collect()
    }
}

fn octet_error() -> String {
    "IP 地址段无效（须为 0~255 的整数）".to_string()
}

/// 严格点分十进制 IPv4（端口扫描仪的单 IP 输入）。
pub fn parse_ipv4(text: &str) -> Result<Ipv4Addr, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("IP 地址不能为空".to_string());
    }
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() != 4 {
        return Err("IP 地址无效（仅支持 IPv4 点分十进制）".to_string());
    }
    let mut octets = [0u8; 4];
    for (slot, part) in octets.iter_mut().zip(parts) {
        *slot =
            parse_octet(part).ok_or_else(|| "IP 地址无效（仅支持 IPv4 点分十进制）".to_string())?;
    }
    Ok(Ipv4Addr::from(octets))
}

/// 「扫描端口范围」两字段校验；`from`/`to` 均须在 1..=65535。
pub fn parse_port_range(from: &str, to: &str) -> Result<(u16, u16), String> {
    let from = parse_port(from).ok_or_else(|| "起始端口无效（须为 1~65535 的整数）".to_string())?;
    let to = parse_port(to).ok_or_else(|| "结束端口无效（须为 1~65535 的整数）".to_string())?;
    if from > to {
        return Err("起始端口不能大于结束端口".to_string());
    }
    Ok((from, to))
}

fn parse_octet(text: &str) -> Option<u8> {
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u8>().ok()
}

fn parse_port(text: &str) -> Option<u16> {
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match trimmed.parse::<u16>() {
        Ok(port) if port >= 1 => Some(port),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet_defaults_and_edges() {
        let r = SubnetRange::parse("192", "168", "1", "1", "254").unwrap();
        assert_eq!(r.addresses().len(), 254);
        assert_eq!(r.addresses()[0], "192.168.1.1".parse::<Ipv4Addr>().unwrap());
        let all = SubnetRange::parse("10", "0", "0", "0", "255").unwrap();
        assert_eq!(all.addresses().len(), 256);
    }

    #[test]
    fn subnet_rejects_bad_octet_with_shared_message() {
        for (o1, o2, o3, from, to) in [
            ("300", "1", "1", "1", "2"),
            ("1", "x", "1", "1", "2"),
            ("1", "1", "1", "+1", "2"),
            ("1", "1", "1", "0x10", "2"),
        ] {
            assert_eq!(
                SubnetRange::parse(o1, o2, o3, from, to).unwrap_err(),
                "IP 地址段无效（须为 0~255 的整数）"
            );
        }
    }

    #[test]
    fn subnet_accepts_leading_zeros_and_trims() {
        let r = SubnetRange::parse(" 192 ", "001", "1", "001", "002").unwrap();
        assert_eq!(r.addresses().len(), 2);
    }

    #[test]
    fn subnet_rejects_inverted_range() {
        assert_eq!(
            SubnetRange::parse("1", "2", "3", "9", "8").unwrap_err(),
            "范围结束值不能小于起始值"
        );
    }

    #[test]
    fn strict_ipv4_errors() {
        assert_eq!(parse_ipv4("  ").unwrap_err(), "IP 地址不能为空");
        for bad in [
            "192.168.1",
            "10.0.0.2000",
            "1.2.3.4.5",
            "fe80::1",
            "1e2.1.1.1",
        ] {
            assert_eq!(
                parse_ipv4(bad).unwrap_err(),
                "IP 地址无效（仅支持 IPv4 点分十进制）"
            );
        }
        assert_eq!(
            parse_ipv4("1.2.3.04").unwrap(),
            "1.2.3.4".parse::<Ipv4Addr>().unwrap()
        );
    }

    #[test]
    fn port_range_errors() {
        assert_eq!(
            parse_port_range("0", "10").unwrap_err(),
            "起始端口无效（须为 1~65535 的整数）"
        );
        assert_eq!(
            parse_port_range("1", "70000").unwrap_err(),
            "结束端口无效（须为 1~65535 的整数）"
        );
        assert_eq!(
            parse_port_range("9", "8").unwrap_err(),
            "起始端口不能大于结束端口"
        );
        assert_eq!(parse_port_range("1", "65535").unwrap(), (1, 65535));
    }
}
