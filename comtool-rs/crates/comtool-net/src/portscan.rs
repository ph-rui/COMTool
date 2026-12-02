//! 单主机端口扫描，行为对齐 C# `NetworkScanner.ScanPortsCoreAsync`。
//!
//! 每端口一次 TCP 连接，并发上限与主机扫描相同；进度按 C# 规则节流。

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use crate::scanner::ScanConfig;

/// 端口扫描事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortScanEvent {
    Progress { done: usize, total: usize },
    Finished { open: Vec<u16> },
}

pub struct PortScanHandle {
    pub events: mpsc::Receiver<PortScanEvent>,
    pub cancel: Arc<AtomicBool>,
}

/// 进度上报节流：`total <= 64` 时每端口都报；否则只在整百倍数（512）与结束时报。
pub fn should_report(done: usize, total: usize) -> bool {
    total <= 64 || done == total || done.is_multiple_of(512)
}

pub fn spawn_port_scan(ip: Ipv4Addr, ports: Vec<u16>, cfg: ScanConfig) -> PortScanHandle {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let thread_cancel = cancel.clone();
    let _ = std::thread::Builder::new()
        .name("comtool-portscan".to_string())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build();
            match result {
                Ok(rt) => rt.block_on(run_port_scan(ip, ports, cfg, tx, thread_cancel)),
                Err(_) => {
                    let _ = tx.send(PortScanEvent::Finished { open: Vec::new() });
                }
            }
        });
    PortScanHandle { events: rx, cancel }
}

async fn run_port_scan(
    ip: Ipv4Addr,
    ports: Vec<u16>,
    cfg: ScanConfig,
    tx: mpsc::Sender<PortScanEvent>,
    cancel: Arc<AtomicBool>,
) {
    let total = ports.len();
    let gate = Arc::new(tokio::sync::Semaphore::new(cfg.concurrency.max(1)));
    let mut set = tokio::task::JoinSet::new();

    for port in ports {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let Ok(permit) = gate.clone().acquire_owned().await else {
            break;
        };
        let timeout = cfg.connect_timeout;
        set.spawn(async move {
            let _permit = permit;
            let ok = tokio::time::timeout(
                timeout,
                tokio::net::TcpStream::connect(SocketAddr::from((ip, port))),
            )
            .await
            .map(|result| result.is_ok())
            .unwrap_or(false);
            (port, ok)
        });
    }

    let mut open = Vec::new();
    let mut done = 0usize;
    while let Some(joined) = set.join_next().await {
        done += 1;
        if let Ok((port, true)) = joined {
            open.push(port);
        }
        if should_report(done, total) {
            let _ = tx.send(PortScanEvent::Progress { done, total });
        }
    }
    open.sort_unstable();
    let _ = tx.send(PortScanEvent::Finished { open });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_throttle_matches_csharp() {
        assert!(should_report(1, 35));
        assert!(should_report(64, 64));
        assert!(!should_report(1, 1000));
        assert!(should_report(512, 1000));
        assert!(!should_report(513, 1000));
        assert!(should_report(1000, 1000));
    }

    #[test]
    fn finds_only_listening_ports_sorted() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let open = listener.local_addr().unwrap().port();
        let closed = if open == 65000 { 65001 } else { 65000 };
        let handle = spawn_port_scan(
            "127.0.0.1".parse().unwrap(),
            vec![closed, open, 65002],
            ScanConfig::default(),
        );
        let mut last = (0, 0);
        let found = loop {
            match handle.events.recv().unwrap() {
                PortScanEvent::Progress { done, total } => last = (done, total),
                PortScanEvent::Finished { open } => break open,
            }
        };
        assert_eq!(last, (3, 3));
        assert_eq!(found, vec![open]);
    }

    #[test]
    fn cancel_stops_scheduling() {
        let handle = spawn_port_scan(
            "192.0.2.9".parse().unwrap(),
            (1..=600).collect(),
            ScanConfig::default(),
        );
        handle.cancel.store(true, Ordering::SeqCst);
        loop {
            if let PortScanEvent::Finished { .. } = handle.events.recv().unwrap() {
                break;
            }
        }
    }
}
