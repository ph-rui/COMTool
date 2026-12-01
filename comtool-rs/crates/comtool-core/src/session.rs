//! 会话显示规则与 config 操作（对齐 C# 版 SerialSessionRules / SshSessionRules / *SessionStore）。
//!
//! 纯逻辑、无平台依赖：密码加密由调用方完成（`comtool_core::cred`），
//! 本模块只按值存取 `passwd_enc`。

use std::cmp::Ordering;
use std::collections::HashMap;
use std::iter::Peekable;
use std::str::Chars;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{
    AppConfig, SerialParams, SerialSession, SshSession, TcpSession, TelnetSession,
};

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 端口名归一：trim + 小写（仅用于去重/查找键；存储值保持原大小写）。
pub fn normalize_port_name(port: &str) -> String {
    port.trim().to_lowercase()
}

/// SSH 端口归一：1..=65535 保留，越界回落 22（C# `SshSessionRules.NormalizePort`）。
pub fn normalize_ssh_port(port: u16) -> u16 {
    if (1..=65535).contains(&port) {
        port
    } else {
        22
    }
}

/// SSH 会话 key：`user@host:port`（host 小写归一，C# `SshSessionRules.Key`）。
pub fn ssh_key(user: &str, host: &str, port: u16) -> String {
    format!(
        "{}@{}:{}",
        user.trim(),
        host.trim().to_lowercase(),
        normalize_ssh_port(port)
    )
}

/// 串口参数摘要：`115200 8N1` / `460800 7E2 · RTS/CTS`（C# `ConnectionSummary`）。
/// baud≤0→115200、bytesize∉5..=8→8、stopbits 空→"1"；
/// flowcontrol 非空且 ≠None（不区分大小写）时追加 ` · {原值}`。
pub fn serial_connection_summary(p: &SerialParams) -> String {
    let baud = if p.baudrate > 0 { p.baudrate } else { 115200 };
    let bytes = if (5..=8).contains(&p.bytesize) {
        p.bytesize
    } else {
        8
    };
    let parity = match p.parity.trim().to_lowercase().as_str() {
        "" | "none" => "N",
        "even" => "E",
        "odd" => "O",
        "mark" => "M",
        "space" => "S",
        _ => "?",
    };
    let stop = p.stopbits.trim();
    let stop = if stop.is_empty() { "1" } else { stop };
    let mut out = format!("{baud} {bytes}{parity}{stop}");
    let flow = p.flowcontrol.trim();
    if !flow.is_empty() && flow.to_lowercase() != "none" {
        out.push_str(" · ");
        out.push_str(flow);
    }
    out
}

/// 串口会话行 detail：自定义名（trim 非空且 ≠port，不区分大小写）优先，
/// 否则取实时端口枚举中的描述；皆无 → None（C# LoadSessions 的 detail 选择）。
pub fn serial_detail(name: &str, port: &str, live_ports: &[(String, String)]) -> Option<String> {
    let name = name.trim();
    if !name.is_empty() && !name.eq_ignore_ascii_case(port.trim()) {
        return Some(name.to_string());
    }
    for (p, desc) in live_ports {
        if p.eq_ignore_ascii_case(port.trim()) {
            let desc = desc.trim();
            if desc.is_empty() {
                return None;
            }
            return Some(desc.to_string());
        }
    }
    None
}

/// 串口行首行标题：`COM99 (detail)` 或裸 `COM99`（C# `SessionItem.RowTitle`）。
pub fn serial_row_title(port: &str, detail: Option<&str>) -> String {
    match detail.map(str::trim) {
        Some(d) if !d.is_empty() && !d.eq_ignore_ascii_case(port.trim()) => {
            format!("{port} ({d})")
        }
        _ => port.trim().to_string(),
    }
}

/// SSH 显示名：alias 非空取 alias，否则 host（C# `DisplayName`）。
pub fn ssh_display_name(s: &SshSession) -> String {
    let alias = s.alias.trim();
    if alias.is_empty() {
        s.host.trim().to_string()
    } else {
        alias.to_string()
    }
}

/// SSH detail：`user@host:port`（C# `Detail`）。
pub fn ssh_detail(s: &SshSession) -> String {
    format!("{}@{}:{}", s.user.trim(), s.host.trim(), s.port)
}

/// SSH 行首行标题：`lab (root@192.168.1.10:22)`；name 与 detail 相同时只出 name
/// （C# `SessionItem.RowTitle`）。
pub fn ssh_row_title(s: &SshSession) -> String {
    let name = ssh_display_name(s);
    let detail = ssh_detail(s);
    if name.eq_ignore_ascii_case(&detail) {
        name
    } else {
        format!("{name} ({detail})")
    }
}

/// 自然序比较：数字段按数值比较（`COM2` < `COM10`），非数字段按字符比较。
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia: Peekable<Chars> = a.chars().peekable();
    let mut ib: Peekable<Chars> = b.chars().peekable();
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                if x.is_ascii_digit() && y.is_ascii_digit() {
                    let na = read_num(&mut ia, x);
                    let nb = read_num(&mut ib, y);
                    match na.cmp(&nb) {
                        Ordering::Equal => {}
                        other => return other,
                    }
                } else if x != y {
                    return x.cmp(&y);
                }
            }
        }
    }
}

fn read_num(p: &mut Peekable<Chars>, first: char) -> u64 {
    let mut n: u64 = first.to_digit(10).expect("digit") as u64;
    while let Some(&c) = p.peek() {
        if c.is_ascii_digit() {
            n = n.saturating_mul(10) + c.to_digit(10).expect("digit") as u64;
            p.next();
        } else {
            break;
        }
    }
    n
}

/// 新增/更新串口会话（按归一 port 去重，C# `SerialSessionStore.Upsert` 语义）。
/// 命中时保留旧 `serial.extra`（未知字段不丢）；`name` 为空时置 port。
/// 返回下标；port 空 → None。
pub fn upsert_serial_session(cfg: &mut AppConfig, params: &SerialParams) -> Option<usize> {
    let port = params.port.trim();
    if port.is_empty() {
        return None;
    }
    let key = normalize_port_name(port);
    let now = now_ms();
    if let Some(pos) = cfg
        .serial_sessions
        .iter()
        .position(|s| normalize_port_name(&s.port) == key)
    {
        let s = &mut cfg.serial_sessions[pos];
        let mut np = params.clone();
        np.extra = std::mem::take(&mut s.serial.extra);
        s.serial = np;
        s.port = port.to_string();
        if s.name.trim().is_empty() {
            s.name = port.to_string();
        }
        s.updated = now;
        Some(pos)
    } else {
        let s = SerialSession {
            port: port.to_string(),
            name: port.to_string(),
            serial: params.clone(),
            updated: now,
            extra: HashMap::new(),
        };
        cfg.serial_sessions.push(s);
        Some(cfg.serial_sessions.len() - 1)
    }
}

/// 按 port（大小写不敏感）移除串口会话。返回是否命中。
pub fn remove_serial_session(cfg: &mut AppConfig, port: &str) -> bool {
    let key = normalize_port_name(port);
    if let Some(pos) = cfg
        .serial_sessions
        .iter()
        .position(|s| normalize_port_name(&s.port) == key)
    {
        cfg.serial_sessions.remove(pos);
        true
    } else {
        false
    }
}

/// 新增/更新 SSH 会话（按 key=`user@host:port` 去重，C# `SshSessionStore.Upsert` 语义）。
/// `passwd_enc` 由调用方按 remember 语义算好后原样传入（core 不做加密）。
/// 返回下标；host/user 空 → None。
pub fn upsert_ssh_session(
    cfg: &mut AppConfig,
    host: &str,
    port: u16,
    user: &str,
    alias: &str,
    keyfile: &str,
    passwd_enc: &str,
) -> Option<usize> {
    let host = host.trim();
    let user = user.trim();
    if host.is_empty() || user.is_empty() {
        return None;
    }
    let port = normalize_ssh_port(port);
    let key = ssh_key(user, host, port);
    let now = now_ms();
    if let Some(pos) = cfg.ssh_sessions.iter().position(|s| s.key == key) {
        let s = &mut cfg.ssh_sessions[pos];
        s.host = host.to_string();
        s.port = port;
        s.user = user.to_string();
        s.alias = alias.trim().to_string();
        s.ssh_key = keyfile.trim().to_string();
        s.passwd_enc = passwd_enc.to_string();
        s.updated = now;
        Some(pos)
    } else {
        let s = SshSession {
            key,
            host: host.to_string(),
            port,
            user: user.to_string(),
            alias: alias.trim().to_string(),
            ssh_key: keyfile.trim().to_string(),
            passwd_enc: passwd_enc.to_string(),
            monitor: false,
            updated: now,
            extra: HashMap::new(),
        };
        cfg.ssh_sessions.push(s);
        Some(cfg.ssh_sessions.len() - 1)
    }
}

/// 按 key 精确移除 SSH 会话。返回是否命中。
pub fn remove_ssh_session(cfg: &mut AppConfig, key: &str) -> bool {
    if let Some(pos) = cfg.ssh_sessions.iter().position(|s| s.key == key) {
        cfg.ssh_sessions.remove(pos);
        true
    } else {
        false
    }
}

// ── Telnet（C# `TelnetSessionRules` / `TelnetSessionStore`）──

/// Telnet 主机归一：trim + 小写（C# `NormalizeHost`）。
pub fn normalize_telnet_host(host: &str) -> String {
    host.trim().to_lowercase()
}

/// Telnet 端口归一：1..=65535 保留，越界回落 23（C# `NormalizePort`）。
pub fn normalize_telnet_port(port: i32) -> i32 {
    if (1..=65535).contains(&port) {
        port
    } else {
        23
    }
}

/// Telnet 会话 key：`telnet:{user}@{lower(host)}:{port}`（C# `Key`）。
pub fn telnet_key(host: &str, port: i32, user: &str) -> String {
    format!(
        "telnet:{}@{}:{}",
        user.trim(),
        normalize_telnet_host(host),
        normalize_telnet_port(port)
    )
}

/// Telnet 显示名：alias 非空取 alias，否则 host（C# `DisplayName`）。
pub fn telnet_display_name(s: &TelnetSession) -> String {
    let alias = s.alias.trim();
    if alias.is_empty() {
        s.host.trim().to_string()
    } else {
        alias.to_string()
    }
}

/// Telnet detail：`user@host:port`，无 user 时 `host:port`（host 保持原大小写，
/// C# `Detail`）。
pub fn telnet_detail(s: &TelnetSession) -> String {
    let host = s.host.trim();
    let port = normalize_telnet_port(s.port);
    let user = s.user.trim();
    if user.is_empty() {
        format!("{host}:{port}")
    } else {
        format!("{user}@{host}:{port}")
    }
}

/// Telnet 行首行标题：`lab (root@host:23)`；name 与 detail 相同时只出 name
/// （C# `SessionItem.RowTitle`）。
pub fn telnet_row_title(s: &TelnetSession) -> String {
    let name = telnet_display_name(s);
    let detail = telnet_detail(s);
    if name.eq_ignore_ascii_case(&detail) {
        name
    } else {
        format!("{name} ({detail})")
    }
}

/// 归一单个 Telnet 会话（C# `Clean`）：host 空 → None；key 用归一 host/port
/// 重算；host 显示值保留原大小写；`updated`/`extra` 原样保留。
pub fn clean_telnet_session(raw: &TelnetSession) -> Option<TelnetSession> {
    let host = raw.host.trim();
    if host.is_empty() {
        return None;
    }
    let port = normalize_telnet_port(raw.port);
    Some(TelnetSession {
        transport: "telnet".into(),
        key: telnet_key(host, port, &raw.user),
        host: host.to_string(),
        port,
        user: raw.user.trim().to_string(),
        alias: raw.alias.trim().to_string(),
        passwd_enc: raw.passwd_enc.trim().to_string(),
        updated: raw.updated,
        extra: raw.extra.clone(),
    })
}

/// 装载时归一：丢弃无效项，按 key 去重（保留首次位置、写入末次值，
/// C# `TelnetSessionStore.Load`）。
pub fn normalize_telnet_sessions(cfg: &mut AppConfig) {
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut loaded: Vec<TelnetSession> = Vec::new();
    for raw in std::mem::take(&mut cfg.telnet_sessions) {
        let Some(cleaned) = clean_telnet_session(&raw) else {
            continue;
        };
        if let Some(&idx) = by_key.get(&cleaned.key) {
            loaded[idx] = cleaned;
        } else {
            by_key.insert(cleaned.key.clone(), loaded.len());
            loaded.push(cleaned);
        }
    }
    cfg.telnet_sessions = loaded;
}

/// 新增/更新 Telnet 会话（按 key 去重，C# `TelnetSessionStore.Upsert`）。
/// `passwd_enc = None` 保留旧 token；`Some("")` 清空。命中时保留 `extra`
/// （C# 新建对象会丢，登记偏离）。返回下标；host 空 → None。
pub fn upsert_telnet_session(
    cfg: &mut AppConfig,
    host: &str,
    port: i32,
    user: &str,
    alias: &str,
    passwd_enc: Option<&str>,
) -> Option<usize> {
    let host = host.trim();
    if host.is_empty() {
        return None;
    }
    let port = normalize_telnet_port(port);
    let user = user.trim();
    let key = telnet_key(host, port, user);
    let now = now_ms();
    if let Some(pos) = cfg.telnet_sessions.iter().position(|s| s.key == key) {
        let s = &mut cfg.telnet_sessions[pos];
        s.transport = "telnet".into();
        s.host = host.to_string();
        s.port = port;
        s.user = user.to_string();
        s.alias = alias.trim().to_string();
        if let Some(enc) = passwd_enc {
            s.passwd_enc = enc.trim().to_string();
        }
        s.updated = now;
        Some(pos)
    } else {
        let s = TelnetSession {
            transport: "telnet".into(),
            key,
            host: host.to_string(),
            port,
            user: user.to_string(),
            alias: alias.trim().to_string(),
            passwd_enc: passwd_enc.map(|e| e.trim().to_string()).unwrap_or_default(),
            updated: now,
            extra: HashMap::new(),
        };
        cfg.telnet_sessions.push(s);
        Some(cfg.telnet_sessions.len() - 1)
    }
}

/// 按 key 精确移除 Telnet 会话。返回是否命中。
pub fn remove_telnet_session(cfg: &mut AppConfig, key: &str) -> bool {
    if let Some(pos) = cfg.telnet_sessions.iter().position(|s| s.key == key) {
        cfg.telnet_sessions.remove(pos);
        true
    } else {
        false
    }
}

// ── TCP / UDP（C# `TcpTarget` / `TcpSessionRules` / `TcpSessionStore`）──

/// TCP 客户端/服务端会话的默认端口（C# `TcpSessionRules.DefaultPort`）。
pub const TCP_DEFAULT_PORT: i32 = 2345;
/// `TcpTarget` 省略端口时的默认值（C# `TcpTarget.DefaultPort`）。
pub const TCP_TARGET_DEFAULT_PORT: i32 = 80;

/// 解析后的 TCP 端点。宿主保留原大小写（仅 key 归一为小写）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcpTarget {
    pub host: String,
    pub port: i32,
}

impl TcpTarget {
    /// 按 C# `TcpTarget.TryParse` 解析：支持省略端口（默认 80）、全角冒号、
    /// `http(s)://` 前缀、末尾斜杠；拒绝路径、其他 scheme、带符号/空白的端口。
    pub fn parse(raw: &str) -> Option<TcpTarget> {
        let text = raw.trim();
        if text.is_empty() {
            return None;
        }
        let text = text.replace('\u{FF1A}', ":"); // 全角冒号 U+FF1A

        let text = if let Some(idx) = text.find("://") {
            let scheme = &text[..idx];
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                return None;
            }
            text[idx + 3..].to_string()
        } else {
            text
        };

        let text = text.trim_end_matches('/');
        if text.is_empty() || text.contains('/') {
            return None;
        }

        let (host, port) = match text.rfind(':') {
            Some(colon) => {
                let host = text[..colon].trim();
                let port_text = text[colon + 1..].trim();
                if port_text.is_empty() {
                    (host, TCP_TARGET_DEFAULT_PORT)
                } else {
                    if !port_text.chars().all(|c| c.is_ascii_digit()) {
                        return None;
                    }
                    let port: i32 = port_text.parse().ok()?;
                    (host, port)
                }
            }
            None => (text, TCP_TARGET_DEFAULT_PORT),
        };

        if host.is_empty()
            || host.contains(':')
            || host.chars().any(char::is_whitespace)
            || !(1..=65535).contains(&port)
        {
            return None;
        }
        Some(TcpTarget {
            host: host.to_string(),
            port,
        })
    }
}

impl std::fmt::Display for TcpTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.host, self.port)
    }
}

/// 协议归一：`udp`（忽略大小写）否则 `tcp`（C# `NormalizeProtocol`）。
pub fn normalize_tcp_protocol(protocol: &str) -> &'static str {
    if protocol.trim().eq_ignore_ascii_case("udp") {
        "udp"
    } else {
        "tcp"
    }
}

/// 模式归一：`server`（忽略大小写）否则 `client`（C# `NormalizeMode`）。
pub fn normalize_tcp_mode(mode: &str) -> &'static str {
    if mode.trim().eq_ignore_ascii_case("server") {
        "server"
    } else {
        "client"
    }
}

/// 端口合法：1..=65535（C# `IsValidPort`）。
pub fn valid_tcp_port(port: i32) -> bool {
    (1..=65535).contains(&port)
}

/// 重连间隔归一：有限且 >0 → clamp(0.1, 3600)，否则 1.0
/// （C# `NormalizeReconnectInterval`）。
pub fn normalize_reconnect_interval(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v.clamp(0.1, 3600.0)
    } else {
        1.0
    }
}

/// 客户端 target 归一为 `lower(host):port`；解析失败返回空串
/// （C# `ClientTarget`）。
fn tcp_client_target(target: &str) -> String {
    match TcpTarget::parse(target) {
        Some(t) => format!("{}:{}", t.host.to_lowercase(), t.port),
        None => String::new(),
    }
}

/// 会话 key（C# `Key`）：`port` 非法 → 空串；UDP →
/// `udp:{mode}:{port}:{lower(host)}:{targetPort}`；TCP server →
/// `tcp:server:{port}`；TCP client → `tcp:client:{lower(host)}:{targetPort}`。
pub fn tcp_key(protocol: &str, mode: &str, target: &str, port: i32) -> String {
    let protocol = normalize_tcp_protocol(protocol);
    let mode = normalize_tcp_mode(mode);
    if !valid_tcp_port(port) {
        return String::new();
    }
    if protocol == "udp" {
        let normalized = tcp_client_target(target);
        return if normalized.is_empty() {
            String::new()
        } else {
            format!("udp:{mode}:{port}:{normalized}")
        };
    }
    if mode == "server" {
        return format!("tcp:server:{port}");
    }
    let normalized = tcp_client_target(target);
    if normalized.is_empty() {
        String::new()
    } else {
        format!("tcp:client:{normalized}")
    }
}

/// 显示名（C# `DisplayName`）：UDP server `UDP server :{port}`、UDP client
/// `UDP {target}`；TCP server `TCP server :{port}`、TCP client = target。
pub fn tcp_display_name(s: &TcpSession) -> String {
    if normalize_tcp_protocol(&s.protocol) == "udp" {
        return if normalize_tcp_mode(&s.mode) == "server" {
            format!("UDP server :{}", s.port)
        } else {
            format!("UDP {}", s.target)
        };
    }
    if normalize_tcp_mode(&s.mode) == "server" {
        format!("TCP server :{}", s.port)
    } else {
        s.target.clone()
    }
}

/// detail（C# `Detail`）：UDP `Local :{port} -> {target}`；TCP server
/// `Listening on 0.0.0.0:{port}`；TCP client `TCP client`。
pub fn tcp_detail(s: &TcpSession) -> String {
    if normalize_tcp_protocol(&s.protocol) == "udp" {
        return format!("Local :{} -> {}", s.port, s.target);
    }
    if normalize_tcp_mode(&s.mode) == "server" {
        format!("Listening on 0.0.0.0:{}", s.port)
    } else {
        "TCP client".to_string()
    }
}

/// 行首行标题：name 与 detail 相同（忽略大小写）→ name，否则
/// `name (detail)`（与 `telnet_row_title` 同规则）。
pub fn tcp_row_title(s: &TcpSession) -> String {
    let name = tcp_display_name(s);
    let detail = tcp_detail(s);
    if name.eq_ignore_ascii_case(&detail) {
        name
    } else {
        format!("{name} ({detail})")
    }
}

/// 是否 UDP 会话（protocol 归一后为 `udp`）。
pub fn is_udp_session(s: &TcpSession) -> bool {
    normalize_tcp_protocol(&s.protocol) == "udp"
}

/// 归一单个 TCP/UDP 会话（C# `Clean`）；无效返回 `None`。
/// 客户端端口取自 target；TCP 之外的会话强制清 `auto_reconnect`。
pub fn clean_tcp_session(raw: &TcpSession) -> Option<TcpSession> {
    let protocol = normalize_tcp_protocol(&raw.protocol);
    let mode = normalize_tcp_mode(&raw.mode);
    let (target, port) = if protocol == "udp" {
        if !valid_tcp_port(raw.port) {
            return None;
        }
        let parsed = TcpTarget::parse(&raw.target)?;
        (parsed.to_string(), raw.port)
    } else if mode == "server" {
        if !valid_tcp_port(raw.port) {
            return None;
        }
        (String::new(), raw.port)
    } else {
        let parsed = TcpTarget::parse(&raw.target)?;
        (parsed.to_string(), parsed.port)
    };
    let key = tcp_key(protocol, mode, &target, port);
    if key.is_empty() {
        return None;
    }
    Some(TcpSession {
        protocol: protocol.into(),
        key,
        mode: mode.into(),
        target,
        port,
        auto_reconnect: protocol == "tcp" && mode == "client" && raw.auto_reconnect,
        auto_reconnect_interval: normalize_reconnect_interval(raw.auto_reconnect_interval),
        updated: raw.updated,
        extra: raw.extra.clone(),
    })
}

/// 装载时归一：丢弃无效项，按 key 去重（保留首次位置、写入末次值）。
/// UDP 会话保留（本轮不提供连接，但配置不得丢）。
pub fn normalize_tcp_sessions(cfg: &mut AppConfig) {
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut loaded: Vec<TcpSession> = Vec::new();
    for raw in std::mem::take(&mut cfg.tcp_sessions) {
        let Some(cleaned) = clean_tcp_session(&raw) else {
            continue;
        };
        if let Some(&idx) = by_key.get(&cleaned.key) {
            loaded[idx] = cleaned;
        } else {
            by_key.insert(cleaned.key.clone(), loaded.len());
            loaded.push(cleaned);
        }
    }
    cfg.tcp_sessions = loaded;
}

/// 新增/更新 TCP/UDP 会话（C# `TcpSessionStore.Upsert`）。命中时保留 `extra`
/// （C# 新建对象会丢，登记偏离）。返回下标；校验失败 → `None`。
pub fn upsert_tcp_session(
    cfg: &mut AppConfig,
    protocol: &str,
    mode: &str,
    target: &str,
    port: i32,
    auto_reconnect: bool,
    reconnect_interval: f64,
) -> Option<usize> {
    let protocol = normalize_tcp_protocol(protocol);
    let mode = normalize_tcp_mode(mode);
    let (normalized_target, normalized_port) = if protocol == "udp" {
        if !valid_tcp_port(port) {
            return None;
        }
        (TcpTarget::parse(target)?.to_string(), port)
    } else if mode == "server" {
        if !valid_tcp_port(port) {
            return None;
        }
        (String::new(), port)
    } else {
        let parsed = TcpTarget::parse(target)?;
        (parsed.to_string(), parsed.port)
    };
    let key = tcp_key(protocol, mode, &normalized_target, normalized_port);
    if key.is_empty() {
        return None;
    }
    let auto_reconnect = protocol == "tcp" && mode == "client" && auto_reconnect;
    let reconnect_interval = normalize_reconnect_interval(reconnect_interval);
    let now = now_ms();
    if let Some(pos) = cfg.tcp_sessions.iter().position(|s| s.key == key) {
        let s = &mut cfg.tcp_sessions[pos];
        s.protocol = protocol.into();
        s.mode = mode.into();
        s.target = normalized_target;
        s.port = normalized_port;
        s.auto_reconnect = auto_reconnect;
        s.auto_reconnect_interval = reconnect_interval;
        s.updated = now;
        Some(pos)
    } else {
        let s = TcpSession {
            protocol: protocol.into(),
            key,
            mode: mode.into(),
            target: normalized_target,
            port: normalized_port,
            auto_reconnect,
            auto_reconnect_interval: reconnect_interval,
            updated: now,
            extra: HashMap::new(),
        };
        cfg.tcp_sessions.push(s);
        Some(cfg.tcp_sessions.len() - 1)
    }
}

/// 按 key 精确移除 TCP/UDP 会话。返回是否命中。
pub fn remove_tcp_session(cfg: &mut AppConfig, key: &str) -> bool {
    if let Some(pos) = cfg.tcp_sessions.iter().position(|s| s.key == key) {
        cfg.tcp_sessions.remove(pos);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, SerialParams, SshSession};
    use std::cmp::Ordering;

    fn sp(port: &str, baud: u32, bytes: u8, parity: &str, stop: &str, flow: &str) -> SerialParams {
        SerialParams {
            port: port.into(),
            baudrate: baud,
            bytesize: bytes,
            parity: parity.into(),
            stopbits: stop.into(),
            flowcontrol: flow.into(),
            rts: false,
            dtr: false,
            extra: Default::default(),
        }
    }

    fn ss(key: &str, host: &str, port: u16, user: &str, alias: &str) -> SshSession {
        SshSession {
            key: key.into(),
            host: host.into(),
            port,
            user: user.into(),
            alias: alias.into(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }
    }

    #[test]
    fn summary_default() {
        assert_eq!(
            serial_connection_summary(&sp("COM99", 115200, 8, "None", "1", "None")),
            "115200 8N1"
        );
    }

    #[test]
    fn summary_full_flow() {
        assert_eq!(
            serial_connection_summary(&sp("COM99", 460800, 7, "Even", "2", "RTS/CTS")),
            "460800 7E2 · RTS/CTS"
        );
        assert_eq!(
            serial_connection_summary(&sp("COM99", 115200, 8, "None", "1", "DSR/DTR")),
            "115200 8N1 · DSR/DTR"
        );
    }

    #[test]
    fn summary_fallbacks() {
        // baud≤0 → 115200；bytesize∉5..=8 → 8；parity 映射 Mark→M、未知→?；stopbits 空 → 1
        assert_eq!(
            serial_connection_summary(&sp("c", 0, 8, "None", "1", "None")),
            "115200 8N1"
        );
        assert_eq!(
            serial_connection_summary(&sp("c", 9600, 4, "None", "1", "None")),
            "9600 8N1"
        );
        assert_eq!(
            serial_connection_summary(&sp("c", 9600, 8, "Mark", "1", "None")),
            "9600 8M1"
        );
        assert_eq!(
            serial_connection_summary(&sp("c", 9600, 8, "weird", "1", "None")),
            "9600 8?1"
        );
        assert_eq!(
            serial_connection_summary(&sp("c", 9600, 8, "None", "", "None")),
            "9600 8N1"
        );
    }

    #[test]
    fn detail_and_row_title() {
        // 自定义名（≠port，不区分大小写）优先
        assert_eq!(
            serial_detail("my-board", "COM99", &[]),
            Some("my-board".into())
        );
        assert_eq!(
            serial_detail("com99", "COM99", &[]),
            None,
            "name==port 回落"
        );
        // 实时端口描述（port 大小写不同也应命中）
        let live = vec![("COM99".to_string(), "USB-SERIAL CH340".to_string())];
        assert_eq!(
            serial_detail("", "com99", &live),
            Some("USB-SERIAL CH340".into())
        );
        assert_eq!(serial_detail("", "COM1", &live), None);
        // 描述为空 → None
        let live2 = vec![("COM1".to_string(), "  ".to_string())];
        assert_eq!(serial_detail("", "COM1", &live2), None);
        // RowTitle
        assert_eq!(serial_row_title("COM99", None), "COM99");
        assert_eq!(serial_row_title("COM99", Some("")), "COM99");
        assert_eq!(
            serial_row_title("COM99", Some("USB-SERIAL CH340")),
            "COM99 (USB-SERIAL CH340)"
        );
    }

    #[test]
    fn ssh_rules() {
        assert_eq!(
            ssh_key("root", "Example.com", 2222),
            "root@example.com:2222"
        );
        assert_eq!(normalize_ssh_port(0), 22, "0 越界回落 22");
        assert_eq!(normalize_ssh_port(65535), 65535, "边界内保留");
        assert_eq!(normalize_ssh_port(2222), 2222);
        assert_eq!(
            ssh_display_name(&ss("k", "192.168.1.10", 22, "root", "lab")),
            "lab"
        );
        assert_eq!(
            ssh_display_name(&ss("k", "192.168.1.10", 22, "root", "  ")),
            "192.168.1.10"
        );
        assert_eq!(
            ssh_detail(&ss("k", "192.168.1.10", 22, "root", "lab")),
            "root@192.168.1.10:22"
        );
        assert_eq!(
            ssh_row_title(&ss("k", "192.168.1.10", 22, "root", "lab")),
            "lab (root@192.168.1.10:22)"
        );
        // alias 与 detail 相同（不区分大小写）→ 只出 name
        let s = ss("k", "192.168.1.10", 22, "root", "ROOT@192.168.1.10:22");
        assert_eq!(ssh_row_title(&s), "ROOT@192.168.1.10:22");
    }

    #[test]
    fn natural_order() {
        assert_eq!(natural_cmp("COM2", "COM10"), Ordering::Less);
        assert_eq!(natural_cmp("COM4210", "COM4211"), Ordering::Less);
        assert_eq!(natural_cmp("COM10", "COM9"), Ordering::Greater);
        assert_eq!(
            natural_cmp("a10b", "a9b"),
            Ordering::Greater,
            "数字段 10 > 9"
        );
        assert_eq!(natural_cmp("COM99", "COM99"), Ordering::Equal);
        assert_eq!(natural_cmp("COM9", "COM9A"), Ordering::Less);
    }

    #[test]
    fn upsert_serial() {
        let mut cfg = AppConfig::default();
        let i0 =
            upsert_serial_session(&mut cfg, &sp("COM99", 115200, 8, "None", "1", "None")).unwrap();
        assert_eq!(i0, 0);
        assert_eq!(cfg.serial_sessions.len(), 1);
        assert_eq!(cfg.serial_sessions[0].name, "COM99");
        assert!(cfg.serial_sessions[0].updated > 0);
        // 大小写不敏感去重：二次 upsert 不新增，更新波特率
        let i1 =
            upsert_serial_session(&mut cfg, &sp("com99", 57600, 8, "None", "1", "None")).unwrap();
        assert_eq!(i1, 0);
        assert_eq!(cfg.serial_sessions.len(), 1);
        assert_eq!(cfg.serial_sessions[0].serial.baudrate, 57600);
        // 旧参数内未知字段保留
        cfg.serial_sessions[0]
            .serial
            .extra
            .insert("customField".into(), serde_json::json!(7));
        upsert_serial_session(&mut cfg, &sp("COM99", 9600, 8, "None", "1", "None")).unwrap();
        assert_eq!(
            cfg.serial_sessions[0].serial.extra.get("customField"),
            Some(&serde_json::json!(7))
        );
        // name 为空 → 置 port
        cfg.serial_sessions[0].name.clear();
        upsert_serial_session(&mut cfg, &sp("COM99", 9600, 8, "None", "1", "None")).unwrap();
        assert_eq!(cfg.serial_sessions[0].name, "COM99");
        // 空 port → None
        assert!(upsert_serial_session(&mut cfg, &sp("  ", 9600, 8, "None", "1", "None")).is_none());
        assert_eq!(cfg.serial_sessions.len(), 1);
    }

    #[test]
    fn upsert_ssh() {
        let mut cfg = AppConfig::default();
        let i0 = upsert_ssh_session(&mut cfg, "10.0.0.5", 22, "root", "rk", "", "enc1").unwrap();
        assert_eq!(i0, 0);
        assert_eq!(cfg.ssh_sessions[0].key, "root@10.0.0.5:22");
        // 同 key 更新（alias/ssh_key/passwd_enc 更新，数量不变）
        let i1 =
            upsert_ssh_session(&mut cfg, "10.0.0.5", 22, "root", "rk2", "/k.pem", "enc2").unwrap();
        assert_eq!(i1, 0);
        assert_eq!(cfg.ssh_sessions.len(), 1);
        assert_eq!(cfg.ssh_sessions[0].alias, "rk2");
        assert_eq!(cfg.ssh_sessions[0].ssh_key, "/k.pem");
        assert_eq!(cfg.ssh_sessions[0].passwd_enc, "enc2");
        // port 越界归 22 → 与 22 同 key
        let i2 = upsert_ssh_session(&mut cfg, "10.0.0.5", 0, "root", "rk3", "", "enc3").unwrap();
        assert_eq!(i2, 0);
        assert_eq!(cfg.ssh_sessions.len(), 1);
        assert_eq!(cfg.ssh_sessions[0].alias, "rk3");
        assert_eq!(cfg.ssh_sessions[0].passwd_enc, "enc3");
        // host/user 空 → None
        assert!(upsert_ssh_session(&mut cfg, "  ", 22, "root", "", "", "").is_none());
        assert!(upsert_ssh_session(&mut cfg, "h", 22, " ", "", "", "").is_none());
        // 不同 key → 新增
        let i3 = upsert_ssh_session(&mut cfg, "10.0.0.9", 2222, "zhangrui", "", "", "").unwrap();
        assert_eq!(i3, 1);
        assert_eq!(cfg.ssh_sessions.len(), 2);
    }

    #[test]
    fn remove_and_roundtrip() {
        let mut cfg = AppConfig::default();
        upsert_serial_session(&mut cfg, &sp("COM99", 115200, 8, "None", "1", "None")).unwrap();
        upsert_ssh_session(&mut cfg, "10.0.0.5", 22, "root", "", "", "").unwrap();
        assert!(remove_serial_session(&mut cfg, "com99"), "大小写不敏感命中");
        assert!(!remove_serial_session(&mut cfg, "com1"));
        assert!(remove_ssh_session(&mut cfg, "root@10.0.0.5:22"));
        assert!(!remove_ssh_session(&mut cfg, "root@10.0.0.5:22"));
        assert!(cfg.serial_sessions.is_empty());
        assert!(cfg.ssh_sessions.is_empty());

        // 圆转：未知顶层字段（模拟 C# 版旧键）+ 新增会话，save → load 全保留
        // 注：telnetSessions/tcpSessions 自 M2-WP3 起已显式建模，这里改用任意旧键。
        let dir = std::env::temp_dir().join(format!("comtool-session-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        cfg.extra.insert(
            "legacySessions".into(),
            serde_json::json!([{"host": "1.2.3.4"}]),
        );
        cfg.extra.insert("legacyFlag".into(), serde_json::json!(42));
        upsert_serial_session(&mut cfg, &sp("COM2", 9600, 8, "None", "1", "None")).unwrap();
        upsert_ssh_session(&mut cfg, "10.0.0.9", 22, "zhangrui", "", "", "enc").unwrap();
        cfg.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap();
        assert_eq!(loaded.extra.get("legacyFlag"), Some(&serde_json::json!(42)));
        assert!(loaded.extra.contains_key("legacySessions"));
        assert_eq!(loaded.serial_sessions.len(), 1);
        assert_eq!(loaded.ssh_sessions.len(), 1);
        assert_eq!(loaded.ssh_sessions[0].passwd_enc, "enc");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
