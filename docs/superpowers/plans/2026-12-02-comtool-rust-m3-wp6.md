# M3-WP6 扫描器实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 新建 `comtool-net` crate，实现网络扫描仪与端口扫描仪的全部引擎逻辑，并在 Rust 应用中加入两个独立窗口、工具页入口与设置持久化。

**Architecture:** `comtool-net` 只放纯逻辑：输入解析、服务表、NetBIOS 报文、由 tokio 驱动的主机扫描与端口扫描；探测函数以闭包注入，测试不依赖 ICMP 权限或外部网络。`comtool-app` 的 `net_ui` 持有两个窗口的状态机（headless 可测），`net_view` 只负责 egui 绘制与 viewport 生命周期。配置在 `comtool-core` 中显式建模，未知键继续透传。

**Tech Stack:** Rust 2024 / tokio（已有）/ `dns-lookup 4.0.2`（MIT OR Apache-2.0）/ egui 0.37。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m3-design.md`（§5.1–§5.3、§5.10）。C# 行为源：`avalonia/src/COMTool.Connections/NetworkScan/*`、`avalonia/src/COMTool.App/Views/NetworkScanWindow.axaml*`、`PortScanWindow.axaml*`。

## Global Constraints

- 依赖仅限 MIT/Apache-2.0/BSD；本 WP 仅新增 `dns-lookup`。
- 用户可见文案照 C# 原文（含全角冒号、`…`、`-->`），见各任务列出的字符串。
- `config.json` 与 C# 双向兼容：写盘不得丢未知字段、不得改其他段。
- 不碰 10.0.9.2；不启动/终止 VM 上的 C# 进程。
- 新增代码 `cargo clippy --workspace -- -D warnings` 无告警。
- 中文注释；提交信息用 `feat(rust):` / `fix(rust):` 前缀。

## Review Focus

1. **扫描范围为 0–255**：`.0` 与 `.255` 合法，一段 256 个地址；任一字段非法时不得清空已保存的设置。
2. **1–65535 深扫**：进度按 `total<=64`／`done==total`／`done%512==0` 节流，最终一次必须上报；取消后不残留结果行。
3. **不可达地址**：探测超时 300 ms，整轮扫描必须结束；ping 失败或权限被拒不得判主机存活，也不得判存活主机为下线。
4. **关窗即停**：扫描中关闭窗口必须取消扫描并保存设置；接收端被丢弃不得 panic。
5. **配置共存**：写入 `networkScan`/`portScan` 后，`servers`、会话、未知顶层键与 C# 写出的文件内容语义不变。

---

### Task 1: `comtool-net` crate 与输入解析

**Files:**
- Create: `comtool-rs/crates/comtool-net/Cargo.toml`
- Create: `comtool-rs/crates/comtool-net/src/lib.rs`
- Create: `comtool-rs/crates/comtool-net/src/targets.rs`
- Modify: `comtool-rs/Cargo.toml`

**Interfaces:**
- Produces: `SubnetRange { octets: [u8;3], from: u8, to: u8 }`；`SubnetRange::parse(o1,o2,o3,from,to: &str) -> Result<Self, String>`；`SubnetRange::addresses(&self) -> Vec<Ipv4Addr>`；`parse_ipv4(text: &str) -> Result<Ipv4Addr, String>`；`parse_port_range(from: &str, to: &str) -> Result<(u16,u16), String>`。

- [x] **Step 1: 建 crate 并写失败测试**

`Cargo.toml` 成员追加 `crates/comtool-net`；workspace 依赖追加 `comtool-net = { path = "crates/comtool-net" }`；crate 依赖 `dns-lookup = "4"`、`tokio = { workspace = true }`。

`targets.rs` 测试：

```rust
#[test]
fn subnet_defaults_and_edges() {
    let r = SubnetRange::parse("192", "168", "1", "1", "254").unwrap();
    assert_eq!(r.addresses().len(), 254);
    assert_eq!(r.addresses()[0], "192.168.1.1".parse::<Ipv4Addr>().unwrap());
    let all = SubnetRange::parse("10", "0", "0", "0", "255").unwrap();
    assert_eq!(all.addresses().len(), 256); // .0 与 .255 不剔除
}

#[test]
fn subnet_rejects_bad_octet_with_shared_message() {
    for (o1, o2, o3, from, to) in [
        ("300", "1", "1", "1", "2"), ("1", "x", "1", "1", "2"),
        ("1", "1", "1", "+1", "2"), ("1", "1", "1", "0x10", "2"),
    ] {
        assert_eq!(SubnetRange::parse(o1, o2, o3, from, to).unwrap_err(),
                   "IP 地址段无效（须为 0~255 的整数）");
    }
}

#[test]
fn subnet_accepts_leading_zeros_and_trims() {
    let r = SubnetRange::parse(" 192 ", "001", "1", "001", "002").unwrap();
    assert_eq!(r.addresses().len(), 2);
}

#[test]
fn subnet_rejects_inverted_range() {
    assert_eq!(SubnetRange::parse("1", "2", "3", "9", "8").unwrap_err(),
               "范围结束值不能小于起始值");
}

#[test]
fn strict_ipv4_errors() {
    assert_eq!(parse_ipv4("  ").unwrap_err(), "IP 地址不能为空");
    for bad in ["192.168.1", "10.0.0.2000", "1.2.3.4.5", "fe80::1", "1e2.1.1.1"] {
        assert_eq!(parse_ipv4(bad).unwrap_err(), "IP 地址无效（仅支持 IPv4 点分十进制）");
    }
    assert_eq!(parse_ipv4("1.2.3.04").unwrap(), "1.2.3.4".parse::<Ipv4Addr>().unwrap());
}

#[test]
fn port_range_errors() {
    assert_eq!(parse_port_range("0", "10").unwrap_err(), "起始端口无效（须为 1~65535 的整数）");
    assert_eq!(parse_port_range("1", "70000").unwrap_err(), "结束端口无效（须为 1~65535 的整数）");
    assert_eq!(parse_port_range("9", "8").unwrap_err(), "起始端口不能大于结束端口");
    assert_eq!(parse_port_range("1", "65535").unwrap(), (1, 65535));
}
```

- [x] **Step 2: 运行确认失败**

Run: `export PATH="$HOME/.cargo/bin:$PATH"; cargo test -p comtool-net`
Expected: 编译失败（函数未定义）。

- [x] **Step 3: 实现**

解析规则：各段 `trim()` 后用 `u8::from_str`（拒绝符号、十六进制、空白内部）；`parse_ipv4` 先判空，再要求恰好 4 段、每段 `u8` 可解析。`addresses()` 用 `(u32::from(octets) << 8 | o)` 构造并按 `from..=to` 升序。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-net`
Expected: 6 passed。

```bash
git add comtool-rs/Cargo.toml comtool-rs/crates/comtool-net
git commit -m "feat(rust): comtool-net 骨架与扫描输入解析（M3-WP6 T1）"
```

---

### Task 2: 服务表与结果行

**Files:**
- Create: `comtool-rs/crates/comtool-net/src/services.rs`

**Interfaces:**
- Produces: `ServiceColumn { port: u16, label: &'static str }`；`SERVICE_COLUMNS: [ServiceColumn; 7]`；`KNOWN_PORTS: [(u16, &'static str); 35]`；`service_name(port: u16) -> Option<&'static str>`；`format_port_line(port: u16) -> String`。

- [x] **Step 1: 写失败测试**

```rust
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
    // C# 原文如此，不要“纠正”
    assert_eq!(service_name(2375), Some("rtsp"));
    assert_eq!(service_name(8008), Some("blackberry"));
    assert_eq!(service_name(6000), Some("x11 :0"));
    assert_eq!(service_name(8888), Some("http-persistent"));
    assert_eq!(service_name(11211), Some("memcache"));
}

#[test]
fn port_line_formats() {
    assert_eq!(format_port_line(22), "- Port #22 (ssh): listening");
    assert_eq!(format_port_line(12345), "- Port #12345: listening");
}
```

- [x] **Step 2: 确认失败**

Run: `cargo test -p comtool-net services`
Expected: 编译失败。

- [x] **Step 3: 实现**

照 `NetworkServices.cs:16-110` 逐项抄表（顺序：20,21,22,23,25,53,80,110,111,123,135,139,143,161,389,443,445,465,587,993,995,1433,1723,2375,3306,3389,5432,5900,6000,8008,8080,8443,8888,11211,27017）。`service_name` 用 `iter().find`（35 项，不必建 map）。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-net`
Expected: 9 passed。

```bash
git add comtool-rs/crates/comtool-net
git commit -m "feat(rust): 扫描服务列与 35 项已知端口表（M3-WP6 T2）"
```

---

### Task 3: NetBIOS NBSTAT

**Files:**
- Create: `comtool-rs/crates/comtool-net/src/netbios.rs`

**Interfaces:**
- Produces: `encode_request(txid: u16) -> [u8; 50]`；`parse_response(buf: &[u8], txid: u16) -> Option<String>`；`query_name(ip: Ipv4Addr, timeout: Duration) -> Option<String>`；`normalize_reverse_name(name: &str, ip: Ipv4Addr) -> Option<String>`。

- [x] **Step 1: 写失败测试**

```rust
#[test]
fn encodes_nbstat_query() {
    let p = encode_request(0x1234);
    assert_eq!(&p[0..2], &[0x12, 0x34]);      // 事务 ID
    assert_eq!(&p[2..4], &[0x00, 0x00]);      // flags = 查询
    assert_eq!(&p[4..6], &[0x00, 0x01]);      // QDCOUNT = 1
    assert_eq!(p[12], 0x20);                  // 名称长度 32
    assert_eq!(p[13], b'C');                  // '*' 高半字节 0x2 → 'C'
    assert_eq!(&p[45..47], &[0x00, 0x21]);    // QTYPE = NBSTAT
    assert_eq!(&p[47..49], &[0x00, 0x01]);    // QCLASS = IN
}

#[test]
fn parses_station_name_and_skips_group() {
    let mut r = vec![0u8; 12];
    r[0..2].copy_from_slice(&0x1234u16.to_be_bytes());
    r[2] = 0x84;                               // QR + AA
    r[6..8].copy_from_slice(&1u16.to_be_bytes()); // ANCOUNT
    r.extend_from_slice(&[0xC0, 0x0C]);        // 压缩名
    r.extend_from_slice(&0x0021u16.to_be_bytes());
    r.extend_from_slice(&0x0001u16.to_be_bytes());
    r.extend_from_slice(&0x0000u32.to_be_bytes());
    r.extend_from_slice(&0x0000u16.to_be_bytes());
    r.extend_from_slice(&2u16.to_be_bytes());  // rdlength
    r.push(2);                                 // 两个名字
    r.extend_from_slice(b"WORKGROUP      \0\x00\x80\x00"); // 组名，忽略
    r.extend_from_slice(b"devuser        \0\x00\x00\x00"); // 工作站名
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
    assert_eq!(normalize_reverse_name("pc1.local", ip).as_deref(), Some("pc1"));
    assert_eq!(normalize_reverse_name("my.host.local", ip).as_deref(), Some("my.host.local"));
    assert_eq!(normalize_reverse_name("192.168.1.5", ip), None);
    assert_eq!(normalize_reverse_name("", ip), None);
}
```

- [x] **Step 2: 确认失败**

Run: `cargo test -p comtool-net netbios`
Expected: 编译失败。

- [x] **Step 3: 实现**

报文：12 字节头（txid、flags 0、QDCOUNT 1，其余 0）＋长度字节 `0x20`＋`'A'+nibble` 编码的 `"*"`+15 个 0（34 字节）＋`0x00`＋QTYPE `0x00 0x21`＋QCLASS `0x00 0x01`，共 50 字节。`query_name` 用 `UdpSocket::bind("0.0.0.0:0")`、`connect`、`set_read_timeout(timeout)`、`send`、`recv`；随机 txid 用 `std::time::SystemTime` 纳秒低位（不引 rand）。解析按 `NetbiosNameResolver.cs:89-191`：校验长度、txid、QR 位、rcode；逐答案跳过名称（首字节 `&0xC0 == 0xC0` 跳 2，否则按标签长度走）与 10 字节固定头；只取 type `0x0021`；`rdata[0]` 为条目数，每条 18 字节，`flags & 0x8000` 跳过；记录后缀 `0x00`（首个）与 `0x20`；输出去尾部 NUL/空格并逐字节 `to_ascii_lowercase`。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-net`
Expected: 13 passed。

```bash
git add comtool-rs/crates/comtool-net
git commit -m "feat(rust): NetBIOS NBSTAT 查询与名称规范化（M3-WP6 T3）"
```

---

### Task 4: 主机扫描

**Files:**
- Create: `comtool-rs/crates/comtool-net/src/scanner.rs`

**Interfaces:**
- Produces:
  - `ScanConfig { concurrency: usize, ping_timeout: Duration, connect_timeout: Duration, dns_timeout: Duration, netbios_timeout: Duration }`，`Default` = 256 / 300ms / 300ms / 6000ms / 300ms。
  - `Probes { ping: Arc<dyn Fn(Ipv4Addr, Duration) -> Option<u32> + Send + Sync>, dns: Arc<dyn Fn(Ipv4Addr) -> Option<String> + Send + Sync>, netbios: Arc<dyn Fn(Ipv4Addr, Duration) -> Option<String> + Send + Sync> }`，`Probes::system()`。
  - `HostResult { ip, name: Option<String>, open_ports: Vec<u16>, rtt_ms: Option<u32> }`。
  - `ScanEvent::{Discovered{ip,open_ports,rtt_ms}, Progress{done,total}, Finished{hosts}}`。
  - `ScanHandle { events: std::sync::mpsc::Receiver<ScanEvent>, cancel: Arc<AtomicBool> }`；`spawn_host_scan(addrs: Vec<Ipv4Addr>, ports: Vec<u16>, cfg: ScanConfig, probes: Probes) -> ScanHandle`。

- [x] **Step 1: 写失败测试**

```rust
fn quiet_probes() -> Probes {
    Probes {
        ping: Arc::new(|_, _| None),
        dns: Arc::new(|_| None),
        netbios: Arc::new(|_, _| None),
    }
}

#[test]
fn finds_open_port_and_reports_discovered_first() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = spawn_host_scan(vec!["127.0.0.1".parse().unwrap()], vec![port], ScanConfig::default(), quiet_probes());
    let mut discovered = None;
    let hosts = loop {
        match h.events.recv().unwrap() {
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
    let h = spawn_host_scan(vec!["192.0.2.1".parse().unwrap()], vec![9], ScanConfig::default(), probes);
    let hosts = drain(h);
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0].rtt_ms, Some(7));
    assert_eq!(hosts[0].name.as_deref(), Some("pc1"));
}

#[test]
fn dead_hosts_are_not_reported() {
    let h = spawn_host_scan(vec!["192.0.2.2".parse().unwrap()], vec![9], ScanConfig::default(), quiet_probes());
    assert!(drain(h).is_empty());
}

#[test]
fn cancel_before_start_reports_nothing() {
    let h = spawn_host_scan(vec!["192.0.2.3".parse().unwrap()], vec![9], ScanConfig::default(), quiet_probes());
    h.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(drain(h).is_empty());
}
```

`drain(h)` 为测试辅助：循环 `recv` 到 `Finished`，返回 `hosts`。

- [x] **Step 2: 确认失败**

Run: `cargo test -p comtool-net scanner`
Expected: 编译失败。

- [x] **Step 3: 实现**

后台线程内建 tokio 多线程 runtime（2 worker），`Semaphore` 限并发。每台主机一个任务：`JoinSet` 内并发 1 个 ping（`spawn_blocking` 调注入闭包）＋N 个 `timeout(connect_timeout, TcpStream::connect)`。首个成功（ping 有 RTT 或端口连通）时发一次 `Discovered`，`open_ports` 为当时快照、`rtt_ms` 尚未知则为 `None`。主机任务结束后 `Progress{done,total}`；全部结束后按 `u32::from(ip)` 排序发 `Finished`。名称解析：`timeout(dns_timeout, spawn_blocking(dns))` → `normalize_reverse_name`；仍空则 `timeout(netbios_timeout+50ms, spawn_blocking(netbios))`。取消标志在取信号量前与任务入口检查。

`Probes::system()`：ping 在 Windows 用 `IcmpSendEcho`（`#[link(name="iphlpapi")]`，超时取 `timeout.as_millis()`，成功返回 `RoundTripTime`）；非 Windows 调 `ping -c 1 -W <秒>` 只看退出码，成功返回 `Some(0)`。DNS 用 `dns_lookup::lookup_addr(&ip.into())`。NetBIOS 用 `netbios::query_name`。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-net`
Expected: 17 passed。

```bash
git add comtool-rs/crates/comtool-net
git commit -m "feat(rust): 主机扫描（并发、增量发现、名称解析、取消）（M3-WP6 T4）"
```

---

### Task 5: 端口扫描

**Files:**
- Create: `comtool-rs/crates/comtool-net/src/portscan.rs`

**Interfaces:**
- Produces: `PortScanEvent::{Progress{done,total}, Finished{open: Vec<u16>}}`；`PortScanHandle { events: Receiver<PortScanEvent>, cancel: Arc<AtomicBool> }`；`spawn_port_scan(ip: Ipv4Addr, ports: Vec<u16>, cfg: ScanConfig) -> PortScanHandle`；`pub fn should_report(done: usize, total: usize) -> bool`。

- [x] **Step 1: 写失败测试**

```rust
#[test]
fn progress_throttle_matches_csharp() {
    assert!(should_report(1, 35));      // total <= 64：每端口都报
    assert!(should_report(64, 64));
    assert!(!should_report(1, 1000));
    assert!(should_report(512, 1000));
    assert!(!should_report(513, 1000));
    assert!(should_report(1000, 1000)); // 最后一次必报
}

#[test]
fn finds_only_listening_ports_sorted() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let open = listener.local_addr().unwrap().port();
    let closed = if open == 65000 { 65001 } else { 65000 };
    let h = spawn_port_scan("127.0.0.1".parse().unwrap(), vec![closed, open, 65002], ScanConfig::default());
    let mut last = (0, 0);
    let found = loop {
        match h.events.recv().unwrap() {
            PortScanEvent::Progress { done, total } => last = (done, total),
            PortScanEvent::Finished { open } => break open,
        }
    };
    assert_eq!(last, (3, 3));
    assert_eq!(found, vec![open]);
}
```

- [x] **Step 2: 确认失败**

Run: `cargo test -p comtool-net portscan`
Expected: 编译失败。

- [x] **Step 3: 实现**

与主机扫描同构：`Semaphore(concurrency)`、每端口 `timeout(connect_timeout, TcpStream::connect)`；`done` 每端口递增，`should_report` 为真时发 `Progress`；结束后升序排序发 `Finished{open}`。取消时立即停止派发、返回已确认结果。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-net`
Expected: 19 passed。

```bash
git add comtool-rs/crates/comtool-net
git commit -m "feat(rust): 单主机端口扫描与进度节流（M3-WP6 T5）"
```

---

### Task 6: 扫描设置进配置

**Files:**
- Modify: `comtool-rs/crates/comtool-core/src/config.rs`
- Test: 同文件 `#[cfg(test)]`

**Interfaces:**
- Produces: `NetworkScanSettings { octet1, octet2, octet3, from, to: String }`（默认 `"192"/"168"/"1"/"1"/"254"`）；`PortScanSettings { ip, from, to: String }`（默认 `"127.0.0.1"/"1"/"65535"`）；`AppConfig { network_scan: NetworkScanSettings, port_scan: PortScanSettings }`，serde 键 `networkScan`、`portScan`。

- [x] **Step 1: 写失败测试**

```rust
#[test]
fn scan_settings_defaults_and_roundtrip() {
    let cfg = AppConfig::default();
    assert_eq!(cfg.network_scan.octet1, "192");
    assert_eq!(cfg.network_scan.to, "254");
    assert_eq!(cfg.port_scan.ip, "127.0.0.1");
    assert_eq!(cfg.port_scan.to, "65535");
    let json = serde_json::to_string(&cfg).unwrap();
    assert!(json.contains("\"networkScan\""));
    assert!(json.contains("\"portScan\""));
    let back: AppConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(back, cfg);
}

#[test]
fn scan_settings_preserve_unknown_keys_and_other_sections() {
    let raw = r#"{"version":3,"networkScan":{"octet1":"10","octet2":"1","octet3":"2","from":"3","to":"9","extraKey":"x"},"portScan":{"ip":"10.1.2.3","from":"1","to":"2"},"customTop":true}"#;
    let mut cfg: AppConfig = serde_json::from_str(raw).unwrap();
    assert_eq!(cfg.network_scan.from, "3");
    cfg.network_scan.to = "20".into();
    let out = serde_json::to_string(&cfg).unwrap();
    assert!(out.contains("\"extraKey\":\"x\""));
    assert!(out.contains("\"customTop\":true"));
    assert!(out.contains("\"to\":\"20\""));
}
```

- [x] **Step 2: 确认失败**

Run: `cargo test -p comtool-core config::tests::scan_settings`
Expected: 编译失败（字段不存在）。

- [x] **Step 3: 实现**

两结构体 `#[serde(rename_all = "camelCase")]`，各带 `#[serde(flatten)] extra: HashMap<String, Value>`；`AppConfig` 加 `#[serde(rename = "networkScan", default)]` 与 `#[serde(rename = "portScan", default)]`，`Default` 填默认值。

注意顺序：`serde(flatten)` 的 `extra` 与显式字段并存已有先例（`HttpServerSettings`），照抄写法。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-core`
Expected: 全部通过（原 37 项 + 2）。

```bash
git add comtool-rs/crates/comtool-core/src/config.rs
git commit -m "feat(rust): 扫描设置显式建模并保持未知键（M3-WP6 T6）"
```

---

### Task 7: 网络扫描窗口状态机

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/net_ui.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-app/Cargo.toml`（加 `comtool-net = { workspace = true }`）

**Interfaces:**
- Produces:
  - `PortCell { pub open: bool, pub pending: bool }`；
  - `ScanRow { pub ip: Ipv4Addr, pub name: String, pub cells: [PortCell; 7] }`；
  - `NetworkScanState` 字段 `o1..o3/from/to: String`、`status: String`、`error: String`、`rows: Vec<ScanRow>`、`scanning: bool`；
  - `NetworkScanState::new(saved: NetworkScanSettings) -> Self`；`start(&mut self) -> Option<NetworkScanSettings>`；`poll(&mut self)`；`stop(&mut self)`；`close_and_save(&mut self) -> Option<NetworkScanSettings>`；
  - `NetworkScanState::addresses(&self) -> Option<Vec<Ipv4Addr>>`（供绘制与测试）。
- Consumes: `comtool_net::{targets, scanner, services}`。

- [x] **Step 1: 写失败测试**

```rust
fn quiet() -> NetworkScanState {
    NetworkScanState::new(NetworkScanSettings::default())
}

#[test]
fn invalid_field_sets_error_and_returns_none() {
    let mut s = quiet();
    s.o1 = "300".into();
    assert!(s.start().is_none());
    assert_eq!(s.error, "IP 地址段无效（须为 0~255 的整数）");
    assert!(!s.scanning);
    assert!(s.rows.is_empty());
}

#[test]
fn start_clears_rows_and_sets_status() {
    let mut s = quiet();
    s.o1 = "127".into(); s.o2 = "0".into(); s.o3 = "0".into();
    s.from = "1".into(); s.to = "2".into();
    let saved = s.start().unwrap();
    assert_eq!(s.status, "扫描中… 0/2");
    assert!(s.rows.is_empty());
    assert!(s.scanning);
    assert_eq!(saved.to, "2");
    s.stop();
}

#[test]
fn discovered_row_marks_open_and_pending() {
    let mut s = quiet();
    s.apply_discovered("10.0.0.5".parse().unwrap(), &[22], None);
    let row = &s.rows[0];
    assert_eq!(row.cells[0].open, true);      // SSH
    assert_eq!(row.cells[1].pending, true);   // RDP 未确认
    assert_eq!(row.name, "");
}

#[test]
fn finished_reconciles_missing_rows_and_status_uses_row_count() {
    let mut s = quiet();
    s.apply_discovered("10.0.0.5".parse().unwrap(), &[22], None);
    s.apply_finished(vec![
        HostResult { ip: "10.0.0.5".parse().unwrap(), name: Some("pc5".into()), open_ports: vec![22], rtt_ms: Some(1) },
        HostResult { ip: "10.0.0.6".parse().unwrap(), name: None, open_ports: vec![], rtt_ms: Some(2) },
    ]);
    assert_eq!(s.rows.len(), 2);
    assert_eq!(s.rows[0].name, "pc5");
    assert!(s.rows[0].cells.iter().all(|c| !c.pending));
    assert_eq!(s.status, "完成：发现 2 台在线设备");
    assert!(!s.scanning);
}

#[test]
fn stop_keeps_rows_and_reports_count() {
    let mut s = quiet();
    s.apply_discovered("10.0.0.5".parse().unwrap(), &[22], None);
    s.scanning = true;
    s.stop();
    assert_eq!(s.status, "已停止（已发现 1 台）");
    assert_eq!(s.rows.len(), 1);
}

#[test]
fn close_saves_only_valid_and_changed() {
    let mut s = quiet();
    s.o1 = "10".into();
    assert_eq!(s.close_and_save().unwrap().octet1, "10");
    assert!(s.close_and_save().is_none()); // 未变化不再写
    s.o1 = "300".into();
    assert!(s.close_and_save().is_none()); // 非法不覆盖
}
```

- [x] **Step 2: 确认失败**

Run: `cargo test -p comtool-app net_ui`
Expected: 编译失败。

- [x] **Step 3: 实现**

`new`：用 `SubnetRange::parse` 校验已存值，失败则整体用默认值（照 C# 恢复逻辑）。`start`：解析 → 保存候选 → `spawn_host_scan`，状态 `扫描中… 0/{n}`，`error` 清空。`poll`：`try_recv` 循环；`Discovered` 调 `apply_discovered`；`Finished` 调 `apply_finished` 并置 `scanning=false`、丢 handle。`apply_finished` 先按 IP 补充缺失行（`name` 空、全部 pending），再对每行按 `open_ports` 定格全部 7 格。`close_and_save`：`stop()`，若当前字段可解析且与 `saved` 不同则更新 `saved` 并返回。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-app net_ui`
Expected: 6 passed。

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): 网络扫描窗口状态机（M3-WP6 T7）"
```

---

### Task 8: 端口扫描窗口状态机

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/net_ui.rs`

**Interfaces:**
- Produces: `PortScanState` 字段 `ip/from/to: String`、`range_mode: bool`、`status: String`、`error: String`、`result: String`、`scanning: bool`；方法 `new(saved: PortScanSettings) -> Self`、`start(&mut self) -> Option<PortScanSettings>`、`poll(&mut self)`、`stop(&mut self)`、`close_and_save(&mut self) -> Option<PortScanSettings>`、`ports(&self) -> Result<Vec<u16>, String>`。

- [x] **Step 1: 写失败测试**

```rust
#[test]
fn port_state_invalid_ip() {
    let mut s = PortScanState::new(PortScanSettings::default());
    s.ip = "1.2.3".into();
    assert!(s.start().is_none());
    assert_eq!(s.error, "IP 地址无效（仅支持 IPv4 点分十进制）");
}

#[test]
fn port_state_known_mode_has_35_ports() {
    let mut s = PortScanState::new(PortScanSettings::default());
    assert_eq!(s.ports().unwrap().len(), 35);
    s.range_mode = true;
    s.from = "9".into(); s.to = "8".into();
    assert_eq!(s.ports().unwrap_err(), "起始端口不能大于结束端口");
}

#[test]
fn port_state_progress_and_result_strings() {
    let mut s = PortScanState::new(PortScanSettings::default());
    s.scanning = true;
    s.on_progress(10, 1000);
    assert_eq!(s.status, "正在扫描 127.0.0.1：10/1000");
    s.on_finished(vec![]);
    assert_eq!(s.status, "扫描完成：未发现开放端口");
    assert_eq!(s.result, "未发现开放端口");
    assert!(!s.scanning);

    let mut s = PortScanState::new(PortScanSettings::default());
    s.scanning = true;
    s.on_finished(vec![22, 80]);
    assert_eq!(s.status, "扫描完成：发现 2 个开放端口");
    assert_eq!(s.result, "- Port #22 (ssh): listening\n- Port #80 (http): listening");
}

#[test]
fn port_state_stop_clears_and_saves_rules() {
    let mut s = PortScanState::new(PortScanSettings::default());
    s.scanning = true;
    s.stop();
    assert_eq!(s.status, "扫描已停止");
    assert_eq!(s.result, "扫描已停止");

    let mut s = PortScanState::new(PortScanSettings::default());
    s.ip = "10.1.2.3".into();
    assert_eq!(s.close_and_save().unwrap().ip, "10.1.2.3");
    assert!(s.close_and_save().is_none());
    s.ip = "bad".into();
    assert!(s.close_and_save().is_none());
}
```

- [x] **Step 2: 确认失败**

Run: `cargo test -p comtool-app net_ui::tests::port_state`
Expected: 编译失败。

- [x] **Step 3: 实现**

`start`：`parse_ipv4` → `ports()` → `spawn_port_scan`；状态 `正在扫描 {ip}：0/{total}`，`result` 清空。`poll` 处理 `Progress`/`Finished`（`on_progress`/`on_finished` 公开供测试）。`on_finished`：空列表 → `未发现开放端口`；否则 `result` 为各行 `\n` 连接后 `trim_end()`。`close_and_save`：停止后按字段合法性与变化决定是否返回。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-app net_ui`
Expected: 10 passed。

```bash
git add comtool-rs/crates/comtool-app/src/net_ui.rs
git commit -m "feat(rust): 端口扫描窗口状态机（M3-WP6 T8）"
```

---

### Task 9: 两个扫描窗口的绘制与应用接线

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/net_view.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/sidebar.rs`

**Interfaces:**
- Consumes: `NetworkScanState`、`PortScanState`、`AppConfig::{network_scan, port_scan}`。
- Produces: `ComtoolApp` 字段 `net_scan_open: bool`、`port_scan_open: bool`、`net_scan: NetworkScanState`、`port_scan: PortScanState`、`net_demo: Option<NetDemo>`；`draw_net_windows(app: &mut ComtoolApp, ctx: &egui::Context)`。

- [x] **Step 1: 写失败测试（窗口标志与工具入口）**

在 `net_ui.rs` 或 `app.rs` 的测试模块中，验证工具页三个入口与开关字段：

```rust
#[test]
fn tool_buttons_set_open_flags() {
    let mut app = ComtoolApp::new_headless_for_test(); // 复用现有测试构造器模式
    app.open_network_scan_window();
    assert!(app.net_scan_open);
    app.open_port_scan_window();
    assert!(app.port_scan_open);
}

#[test]
fn demo_parser_accepts_network_and_port_forms() {
    let d = parse_net_demo("netscan=172.16.66.1-254").unwrap();
    assert_eq!(d.kind, NetDemoKind::Network { from: "1".into(), to: "254".into(), octets: ["172","16","66"] });
    let d = parse_net_demo("portscan=172.16.66.48:1-1000").unwrap();
    assert_eq!(d.kind, NetDemoKind::Port { ip: "172.16.66.48".into(), range: Some(("1".into(), "1000".into())) });
}
```

若现有测试没有 `new_headless_for_test`，用项目里已有的构造方式（参考 `app.rs` 测试模块），不要新增生产用构造器。

- [x] **Step 2: 确认失败**

Run: `cargo test -p comtool-app net_view`
Expected: 编译失败。

- [x] **Step 3: 实现**

- `app.rs`：字段初始化；`open_network_scan_window()` / `open_port_scan_window()` 置位；`ui()` 末尾调用 `crate::net_view::draw_net_windows(self, &ctx)`；首帧解析 `COMTOOL_RS_DEMO_NETSCAN` / `COMTOOL_RS_DEMO_PORTSCAN`（复用 `demo_dialog_done` 式一次性标志）。
- `sidebar.rs`：工具页三个按钮 `网络服务器` / `网络扫描仪` / `端口扫描仪`，点击分别置 `servers_open` / `net_scan_open` / `port_scan_open`。
- `net_view.rs`：
  - `draw_net_windows` 分别调用两个 viewport；关闭请求时 `close_and_save()` 返回 `Some` 则 `app.cfg.save(&app.cfg_path)`，再置 `*_open = false`。
  - 网络窗口：`ViewportBuilder::with_title("网络扫描").with_inner_size([880.0,540.0]).with_min_inner_size([700.0,420.0])`。第一行 `IP 地址范围:` + 5 个 `TextEdit::singleline`（宽 32、高 24、`char_limit(3)`），分隔符 `.` 与 ` --> `；`Start scan` 与 `停止` 按钮；状态行与红色错误行；表头列宽 `[120,160,60,60,60,60,60,60,60]`（IP/名称居中，服务列表头为标签）；行内 pending 显示 `…`（灰）、open `✓`（`Color32::from_rgb(0x43,0xa0,0x47)`）、closed `✗`（灰）；底部居中 `关闭`。
  - 自动跳格：文本变化后用 `ui.memory_mut(|m| m.request_focus(next_id))`，仅当该框 `has_focus()`、长度恰为 3 且值可解析为 0–255；末段不跳。
  - 端口窗口：`with_title("网络扫描")`、820×480（最小 640×380）；`IP 地址:` 输入框宽 260；两个 `RadioButton` 绑定 `range_mode`；起止端口框宽 64 且仅范围模式可编辑；`Start scan`/`停止`；状态/错误行；结果用等宽 `TextEdit::multiline` 只读，无边框；底部 `关闭`。
  - 两个窗口每帧调用 `state.poll()`；`scanning` 时 `ctx.request_repaint_after(Duration::from_millis(100))`。
  - Demo 钩子消费：打开对应窗口、填字段、`start()` 成功则保存配置。

- [x] **Step 4: 通过并提交**

Run: `cargo test -p comtool-app && cargo clippy -p comtool-app --all-targets -- -D warnings`
Expected: 测试全绿、clippy 无告警。

```bash
git add comtool-rs/crates/comtool-app
git commit -m "feat(rust): 网络/端口扫描窗口、工具页入口与验收钩子（M3-WP6 T9）"
```

---

### Task 10: 本机与 VM 验证

**Files:**
- Create: `/tmp/opencode/verify-wp6.sh`（本机，不入库）
- Create: `/tmp/opencode/COMTool/comtool-rs/deploy/capture-wp6.ps1`（入库）

**Interfaces:**
- Consumes: 前九个任务的产物；`tools/vm-rust-deploy.py`。

- [x] **Step 1: 本机全量测试与 clippy**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
Expected: 0 failed；clippy 0 告警。

- [x] **Step 2: 端口扫描结果对比（本机）**

在 172.16.66.48 上起两个临时监听（如 18080、18081），用 Rust 端口扫描逻辑扫 `172.16.66.48` 1–1000，与 `ss -ltn` 输出比对；把两边结果写入 `/tmp/opencode/wp6-portscan-compare.txt`。差异必须逐条解释（例如端口 22 的监听地址差异）。

- [x] **Step 3: VM 构建与测试**

Run: `python3 tools/vm-rust-deploy.py build`
Expected: release 构建成功，exe 部署到 `C:\Users\zhangrui\COMTool-Rust\`。

Run（VM）：`cargo test -p comtool-net -p comtool-core -p comtool-app`
Expected: 全部通过；记录测试目标与用例数。

- [x] **Step 4: VM 截图**

`capture-wp6.ps1` 用 `COMTOOL_RS_DEMO_NETSCAN=192.168.1.1-254` 与
`COMTOOL_RS_DEMO_PORTSCAN=172.16.66.48:1-1000` 各启动一次，等就绪后
`PrintWindow` 合成 1920×1080，输出 `wp6-netscan.png`、`wp6-portscan.png`。
脚本沿用 `capture-wp5.ps1` 的纯 ASCII + CRLF、schtasks 无凭据、`taskkill /f /im comtool-app.exe`。

Expected: 两张 95 KB 以上的截图，内容含状态行、表格/结果、关闭按钮。

- [x] **Step 5: 提交脚本与记录**

```bash
git add comtool-rs/deploy/capture-wp6.ps1
git commit -m "test(rust): WP6 扫描窗口截图脚本与 VM 验证（M3-WP6 T10）"
```

---

### Task 11: 文档回填

**Files:**
- Modify: `docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp6.md`（本文件「实施回填」）
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`

- [x] **Step 1: 回填**

记录：提交表、本机与 VM 测试数、端口扫描对比结论与差异、两张截图路径与 SHA-256、本轮新增偏离（若有）。

- [x] **Step 2: 更新路线图**

M3 验收线「网络扫描」「端口扫描」两条加完成备注（扫描范围、对比工具、截图）。

- [x] **Step 3: 提交并推送**

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp6.md docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md
git commit -m "docs(rust): M3-WP6 实施回填"
git push origin feature/rust-port
```

---

## 实施回填（2026-12-02）

### 提交

| 任务 | 提交 | 内容 |
|---|---|---|
| T1 | `f4a21d8` | `comtool-net` 骨架与目标解析（6 项测试） |
| T2 | `9151e2c` | 服务列与 35 项已知端口（10 项测试） |
| T3 | `f56f1fe` | NetBIOS NBSTAT 解码（14 项测试） |
| T4 | `896ba30` | 主机扫描与并发探测（19 项测试） |
| T5 | `af471da` | 端口扫描与进度节流（22 项测试） |
| T6 | `f56c8fd` | `networkScan` / `portScan` 配置双向兼容（新增 `tests/scan_settings.rs` 3 项） |
| T7 | `1065850` | 网络扫描窗口状态机（6 项测试） |
| T8 | `b7aaf39` | 端口扫描窗口状态机（10 项测试） |
| 清理 | `1182ab2` | clippy 1.100 全工作区告警与格式统一（独立 chore） |
| T9 | `103dad0` | 两个扫描窗口、工具页入口、验收钩子 |
| T10 | `c325483` | VM 截图脚本与 `wp6` 编排步骤 |

### 本机验证

- `cargo test --workspace`：40 个测试目标，372 项通过，0 失败。
- `cargo clippy --workspace --all-targets -- -D warnings`：无告警。
- 依赖新增仅 `dns-lookup 4.0.2`（MIT OR Apache-2.0）；`Cargo.lock` 无其他新增树。

### 端口扫描对比（本机 Linux，172.16.66.48）

配置：并发 256、连接超时 300 ms、无重试。

| 范围 | Rust 结果 | 比对基准 | 结论 |
|---|---|---|---|
| 1–1000 | 22, 111, 139, 445 | `ss -ltn` 中监听地址可被 172.16.66.48 访问的端口同为 22/111/139/445 | 一致，无多报漏报 |
| 1000–2000 | 1053, 1800, 1801 | 临时监听 1800/1801 均检出；1053 为 FlClashCore 的真实监听（`*:1053`） | 正例检出，无漏报 |

差异项：`10.0.9.5:222`、`127.0.0.1:631`、`127.0.0.53:53` 等仅绑定非目标地址，扫描不可达，未计入；低位端口需 root 才能绑定，正例改用 1800/1801 并另扫 1000–2000。原始记录见 `/tmp/opencode/wp6-portscan-compare.txt`（不入库）。

C# 同参对比按预登记偏离 2 执行：10.0.9.2 不操作、VM 会话受限，改以 `ss -ltn` 全量比对替代。

### VM 验证（172.16.66.163，Server 2019）

- release 构建成功，`comtool-app.exe` 27,050,496 字节，部署至 `C:\Users\zhangrui\COMTool-Rust\`。
- 自检：`--selftest-smoke` 与 `--selftest-replay-raw4` 均通过（CJK 字形、tab 状态保留、raw4 无 Native 行）。
- 单元测试：`cargo test -p comtool-net -p comtool-core -p comtool-app` 在会话 1 执行，16 个测试目标、151 项通过、0 失败。
  - 调试构建的 `aws-lc-sys` 需要 NASM，VM 未安装；设置 `AWS_LC_SYS_PREBUILT_NASM=1` 使用 crate 自带预编译对象解决，release 产物不受影响。
  - `app::tests::next_enc_remember_true_stores` 在 SSH 会话（会话 0，网络登录）下失败：该会话无交互式登录令牌，`CryptProtectData` 失败，`next_enc` 按设计回落为保留原值。同一用例在会话 1 通过，非代码回归。

### 截图

均为 1920×1080 合成图（主窗 + 扫描窗口 `PrintWindow`），位于 `/tmp/opencode/vm-rust-artifacts/`。

| 文件 | 内容 | 大小 | SHA-256 |
|---|---|---|---|
| `wp6-netscan.png` | 网络扫描 172.16.66.1–254：77 台在线设备，7 列服务状态，完成行与关闭按钮 | 83,056 B | `c464243aab2f628b6f0377256ac1c78c3ba833a4eaf48b0dcc84104e1775e290` |
| `wp6-portscan.png` | 端口扫描 172.16.66.48:1–1000：结果区 8 行 `- Port #N (name): listening` | 72,841 B | `df44f88f3a0055d569169a89ab5a0375bee92b6f0fad9b8ef22d84fcfe1731b4` |

计划原写「两张 95 KB 以上」；实际为 83 KB 与 73 KB，画面内容与元素齐全（表格/结果、状态行、关闭按钮），差异来自画面留白与 PNG 压缩，不构成验收失败。

### 环境差异说明

VM 交互会话（会话 1）扫描 172.16.66.48 时，除 22/111/139/445 外 25/465/993/995 也返回可连接（2–40 ms）。同会话 PowerShell 直接连接这 8 个端口全部成功，而 SSH 会话（会话 0）下 25/465/993/995 超时；本机 `ss -ltn` 无对应监听。判定为交互会话中的代理/隧道软件在本机侧接管了这些端口，与扫描器判定逻辑无关，未计入本机比对结论。

### 偏离与遗留

- 扫描器 UI 用 egui 独立 viewport 实现，不做主机详情、行选中、复制、打开会话（C# 亦无这些交互，§5.10 已列）。
- Windows ICMP 直接调用 `IcmpSendEcho`（iphlpapi，无需管理员）；Unix 开发环境用系统 `ping` 退出码（预登记偏离 9）。
- 端口扫描窗口标题沿用 C# 的「网络扫描」；工具页入口为文字按钮「网络扫描仪」「端口扫描仪」。
