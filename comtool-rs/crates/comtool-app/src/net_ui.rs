//! 扫描窗口的宿主状态机（headless 可测）。
//!
//! 两个窗口共用 7 个服务列的单元格模型；绘制在 `net_view.rs`。
//! 状态与文案照 C# `NetworkScanWindow.axaml.cs` / `PortScanWindow.axaml.cs`。

use std::net::Ipv4Addr;
use std::sync::atomic::Ordering;

use comtool_core::config::{NetworkScanSettings, PortScanSettings};
use comtool_net::portscan::{PortScanEvent, PortScanHandle, spawn_port_scan};
use comtool_net::scanner::{
    HostResult, Probes, ScanConfig, ScanEvent, ScanHandle, spawn_host_scan,
};
use comtool_net::services::{KNOWN_PORTS, SERVICE_COLUMNS, format_port_line};
use comtool_net::targets::{SubnetRange, parse_ipv4, parse_port_range};

/// 网络扫描表格中的一个服务格。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PortCell {
    pub open: bool,
    pub pending: bool,
}

/// 网络扫描表格的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRow {
    pub ip: Ipv4Addr,
    pub name: String,
    pub cells: [PortCell; 7],
}

impl ScanRow {
    fn new(ip: Ipv4Addr) -> Self {
        Self {
            ip,
            name: String::new(),
            cells: [PortCell {
                open: false,
                pending: true,
            }; 7],
        }
    }
}

/// 网络扫描窗口状态。
pub struct NetworkScanState {
    pub o1: String,
    pub o2: String,
    pub o3: String,
    pub from: String,
    pub to: String,
    pub status: String,
    pub error: String,
    pub rows: Vec<ScanRow>,
    pub scanning: bool,
    handle: Option<ScanHandle>,
    saved: NetworkScanSettings,
}

impl NetworkScanState {
    /// 打开窗口时恢复上次输入；与 C# 一样，只有五个值都能解析才采用。
    pub fn new(saved: NetworkScanSettings) -> Self {
        let valid = SubnetRange::parse(
            &saved.octet1,
            &saved.octet2,
            &saved.octet3,
            &saved.from,
            &saved.to,
        )
        .is_ok();
        let shown = if valid {
            saved.clone()
        } else {
            NetworkScanSettings::default()
        };
        Self {
            o1: shown.octet1,
            o2: shown.octet2,
            o3: shown.octet3,
            from: shown.from,
            to: shown.to,
            status: String::new(),
            error: String::new(),
            rows: Vec::new(),
            scanning: false,
            handle: None,
            saved,
        }
    }

    /// 当前输入展开的地址；输入非法返回 `None`。
    pub fn addresses(&self) -> Option<Vec<Ipv4Addr>> {
        SubnetRange::parse(&self.o1, &self.o2, &self.o3, &self.from, &self.to)
            .ok()
            .map(|range| range.addresses())
    }

    /// 点 Start scan：校验、清空结果、启动后台扫描。
    /// 返回需要写盘的设置（保留原 `extra`）；输入非法返回 `None`。
    pub fn start(&mut self) -> Option<NetworkScanSettings> {
        if self.scanning {
            return None;
        }
        let range = match SubnetRange::parse(&self.o1, &self.o2, &self.o3, &self.from, &self.to) {
            Ok(range) => range,
            Err(error) => {
                self.error = error;
                return None;
            }
        };
        let addresses = range.addresses();
        let total = addresses.len();
        let ports: Vec<u16> = SERVICE_COLUMNS.iter().map(|column| column.port).collect();
        self.handle = Some(spawn_host_scan(
            addresses,
            ports,
            ScanConfig::default(),
            Probes::system(),
        ));
        self.rows.clear();
        self.error.clear();
        self.scanning = true;
        self.status = format!("扫描中… 0/{total}");

        let mut settings = self.saved.clone();
        settings.octet1 = self.o1.clone();
        settings.octet2 = self.o2.clone();
        settings.octet3 = self.o3.clone();
        settings.from = self.from.clone();
        settings.to = self.to.clone();
        self.saved = settings.clone();
        Some(settings)
    }

    /// 每帧处理后台事件。
    pub fn poll(&mut self) {
        let mut events = Vec::new();
        if let Some(handle) = &self.handle {
            while let Ok(event) = handle.events.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event {
                ScanEvent::Discovered { ip, open_ports, .. } => {
                    self.apply_discovered(ip, &open_ports)
                }
                ScanEvent::Progress { done, total } => {
                    if self.scanning {
                        self.status = format!("扫描中… {done}/{total}");
                    }
                }
                ScanEvent::Finished { hosts } => {
                    self.apply_finished(hosts);
                    self.handle = None;
                }
            }
        }
    }

    /// 增量更新：主机首次出现时插入一行，其余服务格保持未定。
    pub fn apply_discovered(&mut self, ip: Ipv4Addr, open_ports: &[u16]) {
        let index = match self.rows.iter().position(|row| row.ip == ip) {
            Some(index) => index,
            None => {
                self.rows.push(ScanRow::new(ip));
                self.rows.len() - 1
            }
        };
        let row = &mut self.rows[index];
        for (cell, column) in row.cells.iter_mut().zip(SERVICE_COLUMNS) {
            if open_ports.contains(&column.port) {
                cell.open = true;
                cell.pending = false;
            }
        }
    }

    /// 扫描结束：以引擎返回的权威列表补齐并定格。
    pub fn apply_finished(&mut self, hosts: Vec<HostResult>) {
        for host in hosts {
            let index = match self.rows.iter().position(|row| row.ip == host.ip) {
                Some(index) => index,
                None => {
                    self.rows.push(ScanRow::new(host.ip));
                    self.rows.len() - 1
                }
            };
            let row = &mut self.rows[index];
            if let Some(name) = host.name {
                row.name = name;
            }
            for (cell, column) in row.cells.iter_mut().zip(SERVICE_COLUMNS) {
                cell.open = host.open_ports.contains(&column.port);
                cell.pending = false;
            }
        }
        self.scanning = false;
        self.status = format!("完成：发现 {} 台在线设备", self.rows.len());
    }

    /// 停止扫描，保留已发现结果。
    pub fn stop(&mut self) {
        if let Some(handle) = &self.handle {
            handle.cancel.store(true, Ordering::SeqCst);
        }
        self.handle = None;
        self.scanning = false;
        self.status = format!("已停止（已发现 {} 台）", self.rows.len());
    }

    /// 关窗：停止扫描；输入合法且有变化时返回要写盘的设置。
    pub fn close_and_save(&mut self) -> Option<NetworkScanSettings> {
        if self.scanning {
            self.stop();
        }
        SubnetRange::parse(&self.o1, &self.o2, &self.o3, &self.from, &self.to).ok()?;
        let mut candidate = self.saved.clone();
        candidate.octet1 = self.o1.clone();
        candidate.octet2 = self.o2.clone();
        candidate.octet3 = self.o3.clone();
        candidate.from = self.from.clone();
        candidate.to = self.to.clone();
        if candidate == self.saved {
            None
        } else {
            self.saved = candidate.clone();
            Some(candidate)
        }
    }
}

/// 端口扫描窗口状态。
pub struct PortScanState {
    pub ip: String,
    pub range_mode: bool,
    pub from: String,
    pub to: String,
    pub status: String,
    pub error: String,
    pub result: String,
    pub scanning: bool,
    handle: Option<PortScanHandle>,
    saved: PortScanSettings,
}

impl PortScanState {
    /// 打开窗口时恢复上次输入；IP 非法时退回默认值（照 C#）。
    pub fn new(saved: PortScanSettings) -> Self {
        let ip_valid = parse_ipv4(&saved.ip).is_ok();
        let range_valid = parse_port_range(&saved.from, &saved.to).is_ok();
        let defaults = PortScanSettings::default();
        Self {
            ip: if ip_valid {
                saved.ip.clone()
            } else {
                defaults.ip
            },
            range_mode: false,
            from: if range_valid {
                saved.from.clone()
            } else {
                defaults.from
            },
            to: if range_valid {
                saved.to.clone()
            } else {
                defaults.to
            },
            status: String::new(),
            error: String::new(),
            result: String::new(),
            scanning: false,
            handle: None,
            saved,
        }
    }

    /// 本次要探测的端口列表；输入非法时返回错误文案。
    pub fn ports(&self) -> Result<Vec<u16>, String> {
        if self.range_mode {
            let (from, to) = parse_port_range(&self.from, &self.to)?;
            Ok((from..=to).collect())
        } else {
            Ok(KNOWN_PORTS.iter().map(|(port, _)| *port).collect())
        }
    }

    /// 点 Start scan：校验、清空结果、启动后台扫描。
    pub fn start(&mut self) -> Option<PortScanSettings> {
        if self.scanning {
            return None;
        }
        let ip = match parse_ipv4(&self.ip) {
            Ok(ip) => ip,
            Err(error) => {
                self.error = error;
                return None;
            }
        };
        let ports = match self.ports() {
            Ok(ports) => ports,
            Err(error) => {
                self.error = error;
                return None;
            }
        };
        let total = ports.len();
        self.handle = Some(spawn_port_scan(ip, ports, ScanConfig::default()));
        self.error.clear();
        self.result.clear();
        self.scanning = true;
        self.status = format!("正在扫描 {ip}：0/{total}");

        let mut settings = self.saved.clone();
        settings.ip = self.ip.clone();
        if parse_port_range(&self.from, &self.to).is_ok() {
            settings.from = self.from.clone();
            settings.to = self.to.clone();
        }
        self.saved = settings.clone();
        Some(settings)
    }

    /// 每帧处理后台事件。
    pub fn poll(&mut self) {
        let mut events = Vec::new();
        if let Some(handle) = &self.handle {
            while let Ok(event) = handle.events.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event {
                PortScanEvent::Progress { done, total } => self.on_progress(done, total),
                PortScanEvent::Finished { open } => {
                    self.on_finished(open);
                    self.handle = None;
                }
            }
        }
    }

    pub fn on_progress(&mut self, done: usize, total: usize) {
        if self.scanning {
            let ip = self.ip.trim();
            self.status = format!("正在扫描 {ip}：{done}/{total}");
        }
    }

    pub fn on_finished(&mut self, open: Vec<u16>) {
        self.scanning = false;
        if open.is_empty() {
            self.status = "扫描完成：未发现开放端口".to_string();
            self.result = "未发现开放端口".to_string();
            return;
        }
        self.status = format!("扫描完成：发现 {} 个开放端口", open.len());
        self.result = open
            .iter()
            .map(|port| format_port_line(*port))
            .collect::<Vec<_>>()
            .join("\n");
    }

    /// 停止扫描。
    pub fn stop(&mut self) {
        if let Some(handle) = &self.handle {
            handle.cancel.store(true, Ordering::SeqCst);
        }
        self.handle = None;
        self.scanning = false;
        self.status = "扫描已停止".to_string();
        self.result = "扫描已停止".to_string();
    }

    /// 关窗：停止扫描；IP 合法且有变化时返回要写盘的设置。
    pub fn close_and_save(&mut self) -> Option<PortScanSettings> {
        if self.scanning {
            self.stop();
        }
        parse_ipv4(&self.ip).ok()?;
        let mut candidate = self.saved.clone();
        candidate.ip = self.ip.clone();
        if parse_port_range(&self.from, &self.to).is_ok() {
            candidate.from = self.from.clone();
            candidate.to = self.to.clone();
        }
        if candidate == self.saved {
            None
        } else {
            self.saved = candidate.clone();
            Some(candidate)
        }
    }
}

/// 验收钩子：把环境变量里的扫描目标填进窗口并立即开始（截图用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetDemo {
    pub kind: NetDemoKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetDemoKind {
    /// `a.b.c.from-to`。
    Network {
        octets: [String; 3],
        from: String,
        to: String,
    },
    /// `ip` 或 `ip:from-to`；省略范围即「仅扫描已知端口」。
    Port {
        ip: String,
        range: Option<(String, String)>,
    },
}

/// 解析 `COMTOOL_RS_DEMO_NETSCAN` / `COMTOOL_RS_DEMO_PORTSCAN` 的值。
/// 允许带 `netscan=` / `portscan=` 前缀；无前缀时按是否含 `:` 判断。
pub fn parse_net_demo(raw: &str) -> Option<NetDemo> {
    let raw = raw.trim();
    let (raw, forced_port) = if let Some(rest) = raw.strip_prefix("netscan=") {
        (rest.trim(), Some(false))
    } else if let Some(rest) = raw.strip_prefix("portscan=") {
        (rest.trim(), Some(true))
    } else {
        (raw, None)
    };
    if raw.is_empty() {
        return None;
    }
    let looks_like_port = raw.contains(':');
    if forced_port.unwrap_or(looks_like_port) {
        let (ip, rest) = raw.split_once(':')?;
        let ip = ip.trim();
        if ip.is_empty() {
            return None;
        }
        let range = if rest.trim().is_empty() {
            None
        } else {
            let (from, to) = rest.split_once('-')?;
            let (from, to) = (from.trim(), to.trim());
            if from.is_empty() || to.is_empty() {
                return None;
            }
            Some((from.to_string(), to.to_string()))
        };
        return Some(NetDemo {
            kind: NetDemoKind::Port {
                ip: ip.to_string(),
                range,
            },
        });
    }

    let Some((head, to)) = raw.split_once('-') else {
        // 无范围：`portscan=a.b.c.d` 或裸 IPv4，按「仅扫描已知端口」处理。
        let parts: Vec<&str> = raw.split('.').collect();
        if parts.len() == 4 && parts.iter().all(|part| !part.trim().is_empty()) {
            return Some(NetDemo {
                kind: NetDemoKind::Port {
                    ip: raw.to_string(),
                    range: None,
                },
            });
        }
        return None;
    };
    let parts: Vec<&str> = head.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let octets = [
        parts[0].trim().to_string(),
        parts[1].trim().to_string(),
        parts[2].trim().to_string(),
    ];
    let from = parts[3].trim().to_string();
    let to = to.trim().to_string();
    if octets.iter().any(|part| part.is_empty()) || from.is_empty() || to.is_empty() {
        return None;
    }
    Some(NetDemo {
        kind: NetDemoKind::Network { octets, from, to },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet() -> NetworkScanState {
        NetworkScanState::new(NetworkScanSettings::default())
    }

    #[test]
    fn invalid_field_sets_error_and_returns_none() {
        let mut state = quiet();
        state.o1 = "300".into();
        assert!(state.start().is_none());
        assert_eq!(state.error, "IP 地址段无效（须为 0~255 的整数）");
        assert!(!state.scanning);
        assert!(state.rows.is_empty());
    }

    #[test]
    fn start_clears_rows_and_sets_status() {
        let mut state = quiet();
        state.o1 = "127".into();
        state.o2 = "0".into();
        state.o3 = "0".into();
        state.from = "1".into();
        state.to = "2".into();
        let saved = state.start().unwrap();
        assert_eq!(state.status, "扫描中… 0/2");
        assert!(state.rows.is_empty());
        assert!(state.scanning);
        assert_eq!(saved.to, "2");
        state.stop();
    }

    #[test]
    fn discovered_row_marks_open_and_pending() {
        let mut state = quiet();
        state.apply_discovered("10.0.0.5".parse().unwrap(), &[22]);
        let row = &state.rows[0];
        assert!(row.cells[0].open);
        assert!(row.cells[1].pending);
        assert_eq!(row.name, "");
    }

    #[test]
    fn finished_reconciles_missing_rows_and_status_uses_row_count() {
        let mut state = quiet();
        state.apply_discovered("10.0.0.5".parse().unwrap(), &[22]);
        state.apply_finished(vec![
            HostResult {
                ip: "10.0.0.5".parse().unwrap(),
                name: Some("pc5".into()),
                open_ports: vec![22],
                rtt_ms: Some(1),
            },
            HostResult {
                ip: "10.0.0.6".parse().unwrap(),
                name: None,
                open_ports: vec![],
                rtt_ms: Some(2),
            },
        ]);
        assert_eq!(state.rows.len(), 2);
        assert_eq!(state.rows[0].name, "pc5");
        assert!(state.rows[0].cells.iter().all(|cell| !cell.pending));
        assert_eq!(state.status, "完成：发现 2 台在线设备");
        assert!(!state.scanning);
    }

    #[test]
    fn stop_keeps_rows_and_reports_count() {
        let mut state = quiet();
        state.apply_discovered("10.0.0.5".parse().unwrap(), &[22]);
        state.scanning = true;
        state.stop();
        assert_eq!(state.status, "已停止（已发现 1 台）");
        assert_eq!(state.rows.len(), 1);
    }

    #[test]
    fn close_saves_only_valid_and_changed() {
        let mut state = quiet();
        state.o1 = "10".into();
        assert_eq!(state.close_and_save().unwrap().octet1, "10");
        assert!(state.close_and_save().is_none());
        state.o1 = "300".into();
        assert!(state.close_and_save().is_none());
    }
    #[test]
    fn port_state_invalid_ip() {
        let mut state = PortScanState::new(PortScanSettings::default());
        state.ip = "1.2.3".into();
        assert!(state.start().is_none());
        assert_eq!(state.error, "IP 地址无效（仅支持 IPv4 点分十进制）");
    }

    #[test]
    fn port_state_known_mode_has_35_ports() {
        let mut state = PortScanState::new(PortScanSettings::default());
        assert_eq!(state.ports().unwrap().len(), 35);
        state.range_mode = true;
        state.from = "9".into();
        state.to = "8".into();
        assert_eq!(state.ports().unwrap_err(), "起始端口不能大于结束端口");
    }

    #[test]
    fn port_state_progress_and_result_strings() {
        let mut state = PortScanState::new(PortScanSettings::default());
        state.scanning = true;
        state.on_progress(10, 1000);
        assert_eq!(state.status, "正在扫描 127.0.0.1：10/1000");
        state.on_finished(Vec::new());
        assert_eq!(state.status, "扫描完成：未发现开放端口");
        assert_eq!(state.result, "未发现开放端口");
        assert!(!state.scanning);

        let mut state = PortScanState::new(PortScanSettings::default());
        state.scanning = true;
        state.on_finished(vec![22, 80]);
        assert_eq!(state.status, "扫描完成：发现 2 个开放端口");
        assert_eq!(
            state.result,
            "- Port #22 (ssh): listening\n- Port #80 (http): listening"
        );
    }

    #[test]
    fn port_state_stop_clears_and_saves_rules() {
        let mut state = PortScanState::new(PortScanSettings::default());
        state.scanning = true;
        state.stop();
        assert_eq!(state.status, "扫描已停止");
        assert_eq!(state.result, "扫描已停止");

        let mut state = PortScanState::new(PortScanSettings::default());
        state.ip = "10.1.2.3".into();
        assert_eq!(state.close_and_save().unwrap().ip, "10.1.2.3");
        assert!(state.close_and_save().is_none());
        state.ip = "bad".into();
        assert!(state.close_and_save().is_none());
    }
    #[test]
    fn demo_parser_accepts_network_and_port_forms() {
        let demo = parse_net_demo("netscan=172.16.66.1-254").unwrap();
        assert_eq!(
            demo.kind,
            NetDemoKind::Network {
                octets: ["172".into(), "16".into(), "66".into()],
                from: "1".into(),
                to: "254".into()
            }
        );
        let demo = parse_net_demo("172.16.66.1-254").unwrap();
        assert!(matches!(demo.kind, NetDemoKind::Network { .. }));

        let demo = parse_net_demo("portscan=172.16.66.48:1-1000").unwrap();
        assert_eq!(
            demo.kind,
            NetDemoKind::Port {
                ip: "172.16.66.48".into(),
                range: Some(("1".into(), "1000".into()))
            }
        );
        let demo = parse_net_demo("172.16.66.48:1-1000").unwrap();
        assert!(matches!(demo.kind, NetDemoKind::Port { .. }));

        assert_eq!(
            parse_net_demo("10.0.0.5"),
            Some(NetDemo {
                kind: NetDemoKind::Port {
                    ip: "10.0.0.5".into(),
                    range: None
                }
            })
        );
        assert!(parse_net_demo("172.16.66").is_none());
        assert!(parse_net_demo("").is_none());
    }

    #[test]
    fn start_marks_settings_as_saved() {
        let mut state = quiet();
        state.o1 = "10".into();
        let settings = state.start().unwrap();
        assert_eq!(state.close_and_save(), None, "已保存过则关窗不再写");
        assert_eq!(settings.octet1, "10");
        state.stop();
    }
}
