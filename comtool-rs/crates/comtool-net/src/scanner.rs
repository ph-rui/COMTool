//! 主机扫描，行为对齐 C# `NetworkScanner.ScanAsync`。
//!
//! - 每台主机并发 1 个 ICMP ping 与 N 个 TCP 连接，任一成功即视为存活；
//! - 首个存活信号立即上报一次 `Discovered`；
//! - 名称解析只对存活主机做：先反向 DNS，再 NetBIOS；
//! - 探测函数可注入，测试不需要 ICMP 权限。

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// 扫描参数，默认值照 C#（`NetworkScanner.cs:60-81`）。
#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub concurrency: usize,
    pub ping_timeout: Duration,
    pub connect_timeout: Duration,
    pub dns_timeout: Duration,
    pub netbios_timeout: Duration,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            concurrency: 256,
            ping_timeout: Duration::from_millis(300),
            connect_timeout: Duration::from_millis(300),
            dns_timeout: Duration::from_millis(6000),
            netbios_timeout: Duration::from_millis(300),
        }
    }
}

/// 可注入的探测函数；`system()` 使用真实系统调用。
#[derive(Clone)]
pub struct Probes {
    /// 返回 RTT（毫秒）；`None` 表示无回复。
    pub ping: Arc<dyn Fn(Ipv4Addr, Duration) -> Option<u32> + Send + Sync>,
    /// 反向 DNS；`None` 表示无 PTR。
    pub dns: Arc<dyn Fn(Ipv4Addr) -> Option<String> + Send + Sync>,
    /// NetBIOS 名称；`None` 表示无响应。
    pub netbios: Arc<dyn Fn(Ipv4Addr, Duration) -> Option<String> + Send + Sync>,
}

impl Probes {
    pub fn system() -> Self {
        Self {
            ping: Arc::new(system_ping),
            dns: Arc::new(|ip| {
                dns_lookup::lookup_addr(&std::net::IpAddr::V4(ip))
                    .ok()
                    .filter(|name| !name.is_empty())
            }),
            netbios: Arc::new(crate::netbios::query_name),
        }
    }
}

/// 扫描结束时的权威主机行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostResult {
    pub ip: Ipv4Addr,
    pub name: Option<String>,
    pub open_ports: Vec<u16>,
    pub rtt_ms: Option<u32>,
}

/// 扫描事件；UI 每帧 `try_recv` 处理。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanEvent {
    Discovered {
        ip: Ipv4Addr,
        open_ports: Vec<u16>,
        rtt_ms: Option<u32>,
    },
    Progress {
        done: usize,
        total: usize,
    },
    Finished {
        hosts: Vec<HostResult>,
    },
}

/// 扫描句柄：事件接收端 + 取消标志。
pub struct ScanHandle {
    pub events: mpsc::Receiver<ScanEvent>,
    pub cancel: Arc<AtomicBool>,
}

/// 在后台线程启动主机扫描。
pub fn spawn_host_scan(
    addrs: Vec<Ipv4Addr>,
    ports: Vec<u16>,
    cfg: ScanConfig,
    probes: Probes,
) -> ScanHandle {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let thread_cancel = cancel.clone();
    let _ = std::thread::Builder::new()
        .name("comtool-netscan".to_string())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build();
            match result {
                Ok(rt) => rt.block_on(run_scan(addrs, ports, cfg, probes, tx, thread_cancel)),
                Err(_) => {
                    let _ = tx.send(ScanEvent::Finished { hosts: Vec::new() });
                }
            }
        });
    ScanHandle { events: rx, cancel }
}

enum Outcome {
    Ping(Option<u32>),
    Port(u16, bool),
}

async fn run_scan(
    addrs: Vec<Ipv4Addr>,
    ports: Vec<u16>,
    cfg: ScanConfig,
    probes: Probes,
    tx: mpsc::Sender<ScanEvent>,
    cancel: Arc<AtomicBool>,
) {
    let total = addrs.len();
    let done = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(tokio::sync::Semaphore::new(cfg.concurrency.max(1)));
    let mut set = tokio::task::JoinSet::new();

    for ip in addrs {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let Ok(permit) = gate.clone().acquire_owned().await else {
            break;
        };
        let cfg = cfg.clone();
        let probes = probes.clone();
        let task_tx = tx.clone();
        let task_ports = ports.clone();
        let task_cancel = cancel.clone();
        let task_done = done.clone();
        set.spawn(async move {
            let _permit = permit;
            let host = probe_host(ip, task_ports, cfg, probes, task_tx.clone(), task_cancel).await;
            let finished = task_done.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = task_tx.send(ScanEvent::Progress {
                done: finished,
                total,
            });
            host
        });
    }

    let mut up_hosts = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(Some(host)) = joined {
            up_hosts.push(host);
        }
    }
    up_hosts.sort_by_key(|host| u32::from(host.ip));
    let _ = tx.send(ScanEvent::Finished { hosts: up_hosts });
}

async fn probe_host(
    ip: Ipv4Addr,
    ports: Vec<u16>,
    cfg: ScanConfig,
    probes: Probes,
    tx: mpsc::Sender<ScanEvent>,
    cancel: Arc<AtomicBool>,
) -> Option<HostResult> {
    if cancel.load(Ordering::SeqCst) {
        return None;
    }

    let mut set: tokio::task::JoinSet<Outcome> = tokio::task::JoinSet::new();

    // ICMP 探测在阻塞线程池执行（`IcmpSendEcho` / `ping` 都是阻塞调用）。
    {
        let ping = probes.ping.clone();
        let timeout = cfg.ping_timeout;
        set.spawn(async move {
            let rtt = tokio::task::spawn_blocking(move || (ping)(ip, timeout))
                .await
                .ok()
                .flatten();
            Outcome::Ping(rtt)
        });
    }

    for port in ports {
        let timeout = cfg.connect_timeout;
        set.spawn(async move {
            let ok = tokio::time::timeout(
                timeout,
                tokio::net::TcpStream::connect(SocketAddr::from((ip, port))),
            )
            .await
            .map(|result| result.is_ok())
            .unwrap_or(false);
            Outcome::Port(port, ok)
        });
    }

    let mut open_ports = Vec::new();
    let mut rtt_ms = None;
    let mut signalled = false;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(Outcome::Ping(Some(rtt))) => {
                rtt_ms = Some(rtt);
                if !signalled {
                    signalled = true;
                    let _ = tx.send(ScanEvent::Discovered {
                        ip,
                        open_ports: open_ports.clone(),
                        rtt_ms: Some(rtt),
                    });
                }
            }
            Ok(Outcome::Port(port, true)) => {
                open_ports.push(port);
                if !signalled {
                    signalled = true;
                    let _ = tx.send(ScanEvent::Discovered {
                        ip,
                        open_ports: open_ports.clone(),
                        rtt_ms,
                    });
                }
            }
            Ok(_) | Err(_) => {}
        }
    }

    if !signalled {
        return None;
    }

    let name = resolve_name(ip, &cfg, &probes).await;
    Some(HostResult {
        ip,
        name,
        open_ports,
        rtt_ms,
    })
}

async fn resolve_name(ip: Ipv4Addr, cfg: &ScanConfig, probes: &Probes) -> Option<String> {
    let dns = probes.dns.clone();
    let resolved = tokio::time::timeout(
        cfg.dns_timeout,
        tokio::task::spawn_blocking(move || dns(ip)),
    )
    .await;
    if let Ok(Ok(Some(name))) = resolved
        && let Some(short) = crate::netbios::normalize_reverse_name(&name, ip)
    {
        return Some(short);
    }

    let netbios = probes.netbios.clone();
    let timeout = cfg.netbios_timeout;
    let query = tokio::time::timeout(
        timeout + Duration::from_millis(50),
        tokio::task::spawn_blocking(move || netbios(ip, timeout)),
    )
    .await;
    match query {
        Ok(Ok(Some(name))) if !name.is_empty() => Some(name),
        _ => None,
    }
}

/// `IcmpSendEcho` 的 `DestinationAddress` 取值：内存表示必须是网络字节序
/// （即 `a.b.c.d` 四字节顺序）。`u32::from(ip)` 是数值主机序，不能直接用。
#[cfg(any(windows, test))]
fn icmp_destination(ip: Ipv4Addr) -> u32 {
    u32::from_ne_bytes(ip.octets())
}

#[cfg(windows)]
fn system_ping(ip: Ipv4Addr, timeout: Duration) -> Option<u32> {
    use std::ffi::c_void;

    #[repr(C)]
    struct IpOptionInformation {
        ttl: u8,
        tos: u8,
        flags: u8,
        options_data: u32,
        options_size: u32,
    }

    #[repr(C)]
    struct IcmpEchoReply {
        address: u32,
        status: u32,
        round_trip_time: u32,
        data_size: u16,
        reserved: u16,
        data: *mut c_void,
        options: IpOptionInformation,
    }

    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn IcmpCreateFile() -> *mut c_void;
        fn IcmpSendEcho(
            handle: *mut c_void,
            destination: u32,
            request_data: *const c_void,
            request_size: u16,
            request_options: *const IpOptionInformation,
            reply_buffer: *mut c_void,
            reply_size: u32,
            timeout: u32,
        ) -> u32;
        fn IcmpCloseHandle(handle: *mut c_void) -> i32;
    }

    const IP_SUCCESS: u32 = 0;

    // `IcmpSendEcho` 的 `DestinationAddress` 要求网络字节序（Win32 文档：
    // "in network byte order"）。`u32::from(ip)` 是主机字节序数值，在小端
    // 机器上会把 192.168.90.14 发成 14.90.168.192；改用 `from_ne_bytes`
    // 后内存表示正好是 a.b.c.d，与 `inet_addr` 的返回值一致。
    let destination = icmp_destination(ip);

    unsafe {
        let handle = IcmpCreateFile();
        if handle.is_null() || handle as isize == -1 {
            return None;
        }
        let payload = [0u8; 32];
        // 回复缓冲区按 8 字节对齐，容纳 ICMP_ECHO_REPLY + 请求 + 8。
        let bytes = std::mem::size_of::<IcmpEchoReply>() + payload.len() + 8;
        let mut buffer = vec![0u64; bytes.div_ceil(8)];
        let millis = timeout.as_millis().min(u32::MAX as u128) as u32;
        let sent = IcmpSendEcho(
            handle,
            destination,
            payload.as_ptr().cast(),
            payload.len() as u16,
            std::ptr::null(),
            buffer.as_mut_ptr().cast(),
            (buffer.len() * 8) as u32,
            millis,
        );
        IcmpCloseHandle(handle);
        if sent == 0 {
            return None;
        }
        let reply = &*(buffer.as_ptr() as *const IcmpEchoReply);
        if reply.status == IP_SUCCESS {
            Some(reply.round_trip_time)
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
fn system_ping(ip: Ipv4Addr, timeout: Duration) -> Option<u32> {
    let seconds = timeout.as_millis().div_ceil(1000).max(1).to_string();
    let status = std::process::Command::new("ping")
        .args(["-c", "1", "-W", &seconds, &ip.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    status.success().then_some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet_probes() -> Probes {
        Probes {
            ping: Arc::new(|_, _| None),
            dns: Arc::new(|_| None),
            netbios: Arc::new(|_, _| None),
        }
    }

    fn drain(handle: ScanHandle) -> Vec<HostResult> {
        loop {
            if let ScanEvent::Finished { hosts } = handle.events.recv().unwrap() {
                return hosts;
            }
        }
    }

    #[test]
    fn finds_open_port_and_reports_discovered_first() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = spawn_host_scan(
            vec!["127.0.0.1".parse().unwrap()],
            vec![port],
            ScanConfig::default(),
            quiet_probes(),
        );
        let mut discovered = None;
        let hosts = loop {
            match handle.events.recv().unwrap() {
                ScanEvent::Discovered { ip, open_ports, .. } => discovered = Some((ip, open_ports)),
                ScanEvent::Progress { .. } => {}
                ScanEvent::Finished { hosts } => break hosts,
            }
        };
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].open_ports, vec![port]);
        assert_eq!(discovered.unwrap().1, vec![port]);
    }

    #[test]
    fn ping_only_host_is_alive() {
        let probes = Probes {
            ping: Arc::new(|_, _| Some(7)),
            dns: Arc::new(|_| Some("pc1.local".into())),
            netbios: Arc::new(|_, _| None),
        };
        let handle = spawn_host_scan(
            vec!["192.0.2.1".parse().unwrap()],
            vec![9],
            ScanConfig::default(),
            probes,
        );
        let hosts = drain(handle);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].rtt_ms, Some(7));
        assert_eq!(hosts[0].name.as_deref(), Some("pc1"));
    }

    #[test]
    fn dead_hosts_are_not_reported() {
        let handle = spawn_host_scan(
            vec!["192.0.2.2".parse().unwrap()],
            vec![9],
            ScanConfig::default(),
            quiet_probes(),
        );
        assert!(drain(handle).is_empty());
    }

    #[test]
    fn cancel_before_start_reports_nothing() {
        let handle = spawn_host_scan(
            vec!["192.0.2.3".parse().unwrap()],
            vec![9],
            ScanConfig::default(),
            quiet_probes(),
        );
        handle.cancel.store(true, Ordering::SeqCst);
        assert!(drain(handle).is_empty());
    }

    #[test]
    fn netbios_fallback_used_when_dns_empty() {
        let probes = Probes {
            ping: Arc::new(|_, _| Some(1)),
            dns: Arc::new(|_| None),
            netbios: Arc::new(|_, _| Some("board".into())),
        };
        let handle = spawn_host_scan(
            vec!["192.0.2.4".parse().unwrap()],
            vec![9],
            ScanConfig::default(),
            probes,
        );
        let hosts = drain(handle);
        assert_eq!(hosts[0].name.as_deref(), Some("board"));
    }

    /// 回归：ICMP 目标地址必须按网络字节序传给 Win32，否则会 ping 到
    /// 字节反转后的公网地址，把不存在的内网 IP 误判为在线。
    #[test]
    fn icmp_destination_is_network_byte_order() {
        let ip = Ipv4Addr::new(192, 168, 90, 14);
        assert_eq!(
            icmp_destination(ip).to_ne_bytes(),
            [192, 168, 90, 14],
            "IcmpSendEcho 需要 a.b.c.d 的内存顺序"
        );
        let loopback = Ipv4Addr::new(127, 0, 0, 1);
        assert_eq!(icmp_destination(loopback).to_ne_bytes(), [127, 0, 0, 1]);
    }
}
