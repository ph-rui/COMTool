//! 扫描服务表，行为对齐 C# `NetworkServices.cs`。
//!
//! 两套表不要混用：
//! - `SERVICE_COLUMNS`：网络扫描仪固定探测的 7 个端口（显示顺序）；
//! - `KNOWN_PORTS`：端口扫描仪「仅扫描已知端口」的 35 项（按端口升序）。

/// 网络扫描仪的服务列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceColumn {
    pub port: u16,
    pub label: &'static str,
}

/// 7 个服务列，顺序与 C# 显示顺序一致。
pub const SERVICE_COLUMNS: [ServiceColumn; 7] = [
    ServiceColumn {
        port: 22,
        label: "SSH",
    },
    ServiceColumn {
        port: 3389,
        label: "RDP",
    },
    ServiceColumn {
        port: 5900,
        label: "VNC",
    },
    ServiceColumn {
        port: 21,
        label: "FTP",
    },
    ServiceColumn {
        port: 23,
        label: "Telnet",
    },
    ServiceColumn {
        port: 513,
        label: "Rlogin",
    },
    ServiceColumn {
        port: 80,
        label: "HTTP",
    },
];

/// 端口扫描仪的 35 项已知端口，名称照 MobaXterm（含 C# 原表的特殊命名）。
pub const KNOWN_PORTS: [(u16, &str); 35] = [
    (20, "ftp-data"),
    (21, "ftp"),
    (22, "ssh"),
    (23, "telnet"),
    (25, "smtp"),
    (53, "domain"),
    (80, "http"),
    (110, "pop3"),
    (111, "sunrpc"),
    (123, "ntp"),
    (135, "msrpc"),
    (139, "netbios-ssn"),
    (143, "imap"),
    (161, "snmp"),
    (389, "ldap"),
    (443, "https"),
    (445, "microsoft-ds"),
    (465, "smtps"),
    (587, "submission"),
    (993, "imaps"),
    (995, "pop3s"),
    (1433, "ms-sql-s"),
    (1723, "pptp"),
    (2375, "rtsp"),
    (3306, "mysql"),
    (3389, "rdp"),
    (5432, "postgresql"),
    (5900, "vnc"),
    (6000, "x11 :0"),
    (8008, "blackberry"),
    (8080, "http-alt"),
    (8443, "https-alt"),
    (8888, "http-persistent"),
    (11211, "memcache"),
    (27017, "mongodb"),
];

/// 已知端口的服务名；未知端口返回 `None`。
pub fn service_name(port: u16) -> Option<&'static str> {
    KNOWN_PORTS
        .iter()
        .find(|(p, _)| *p == port)
        .map(|(_, name)| *name)
}

/// 端口扫描仪结果行：`- Port #22 (ssh): listening`；未知端口省略括号部分。
pub fn format_port_line(port: u16) -> String {
    match service_name(port) {
        Some(name) => format!("- Port #{port} ({name}): listening"),
        None => format!("- Port #{port}: listening"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_columns_match_csharp_order() {
        let ports: Vec<u16> = SERVICE_COLUMNS.iter().map(|c| c.port).collect();
        assert_eq!(ports, vec![22, 3389, 5900, 21, 23, 513, 80]);
        assert_eq!(SERVICE_COLUMNS[2].label, "VNC");
        assert_eq!(SERVICE_COLUMNS[6].label, "HTTP");
    }

    #[test]
    fn known_ports_are_the_csharp_table() {
        assert_eq!(KNOWN_PORTS.len(), 35);
        assert_eq!(KNOWN_PORTS[0], (20, "ftp-data"));
        assert_eq!(KNOWN_PORTS[24], (3306, "mysql"));
        assert_eq!(KNOWN_PORTS[34], (27017, "mongodb"));
        for (port, name) in KNOWN_PORTS {
            assert_eq!(service_name(port), Some(name));
        }
        // C# 原文如此，不要「纠正」。
        assert_eq!(service_name(2375), Some("rtsp"));
        assert_eq!(service_name(8008), Some("blackberry"));
        assert_eq!(service_name(6000), Some("x11 :0"));
        assert_eq!(service_name(8888), Some("http-persistent"));
        assert_eq!(service_name(11211), Some("memcache"));
    }

    #[test]
    fn known_ports_are_ascending_and_unique() {
        for pair in KNOWN_PORTS.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{:?} 未升序", pair);
        }
    }

    #[test]
    fn port_line_formats() {
        assert_eq!(format_port_line(22), "- Port #22 (ssh): listening");
        assert_eq!(format_port_line(12345), "- Port #12345: listening");
    }
}
