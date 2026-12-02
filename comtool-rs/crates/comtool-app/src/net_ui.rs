//! 扫描窗口的宿主状态机（headless 可测）。
//!
//! 两个窗口共用 7 个服务列的单元格模型；绘制在 `net_view.rs`。
//! 状态与文案照 C# `NetworkScanWindow.axaml.cs` / `PortScanWindow.axaml.cs`。

use std::net::Ipv4Addr;
use std::sync::atomic::Ordering;

use comtool_core::config::NetworkScanSettings;
use comtool_net::scanner::{HostResult, Probes, ScanConfig, ScanEvent, ScanHandle, spawn_host_scan};
use comtool_net::services::SERVICE_COLUMNS;
use comtool_net::targets::SubnetRange;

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
            cells: [PortCell { open: false, pending: true }; 7],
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
        Some(settings)
    }

    /// 每帧处理后台事件。
    pub fn poll(&mut self) {
        let mut events = Vec::new();
        if let Some(handle) = &self.handle {
            loop {
                match handle.events.try_recv() {
                    Ok(event) => events.push(event),
                    Err(_) => break,
                }
            }
        }
        for event in events {
            match event {
                ScanEvent::Discovered {
                    ip, open_ports, ..
                } => self.apply_discovered(ip, &open_ports),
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
}
