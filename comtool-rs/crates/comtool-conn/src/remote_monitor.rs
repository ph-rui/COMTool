//! 远程监控：`MON_*` 采集解析、差分与状态行格式
//! （C# `RemoteMetricsParser` / `MonitorSnapshot` 对等）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use comtool_core::RemoteMonitorConfig;

/// 与 C# `RemoteMonitor.DumpScript` 一致的单行采集脚本。
pub const DUMP_SCRIPT: &str = r#"echo "MON_HOST=$(hostname 2>/dev/null)"; echo "MON_CPU=$(head -n1 /proc/stat 2>/dev/null)"; echo "MON_MEM=$(grep -E '^(MemTotal|MemAvailable):' /proc/meminfo 2>/dev/null | tr '\n' '|')"; echo "MON_UP=$(cat /proc/uptime 2>/dev/null)"; echo "MON_NET=$(awk 'NR>2 && $1!="lo:" {rx+=$2; tx+=$10} END{print rx+0" "tx+0}' /proc/net/dev 2>/dev/null)"; echo "MON_DF=$(df -P -x tmpfs -x devtmpfs -x squashfs -x overlay 2>/dev/null | awk 'NR>1 {m=$6; for(i=7;i<=NF;i++) m=m" "$i; print $5" "m}' | paste -sd'|' -)"; echo MON_END"#;

/// 默认轮询间隔：2 s。
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(2);

/// 连续失败达到该次数即停止轮询。
pub const MAX_CONSECUTIVE_FAILURES: u32 = 2;

/// 状态栏各段显隐（C# `MonitorOptions`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorOptions {
    pub show_host: bool,
    pub show_cpu: bool,
    pub show_ram: bool,
    pub show_net_up: bool,
    pub show_net_down: bool,
    pub show_uptime: bool,
    pub show_partitions: bool,
}

impl Default for MonitorOptions {
    fn default() -> Self {
        Self {
            show_host: true,
            show_cpu: true,
            show_ram: true,
            show_net_up: true,
            show_net_down: true,
            show_uptime: true,
            show_partitions: true,
        }
    }
}

impl From<&RemoteMonitorConfig> for MonitorOptions {
    fn from(cfg: &RemoteMonitorConfig) -> Self {
        Self {
            show_host: cfg.show_host,
            show_cpu: cfg.show_cpu,
            show_ram: cfg.show_ram,
            show_net_up: cfg.show_net_up,
            show_net_down: cfg.show_net_down,
            show_uptime: cfg.show_uptime,
            show_partitions: cfg.show_partitions,
        }
    }
}

/// 一次 dump 的解析结果；未取到的段为 `None`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DumpData {
    pub host: Option<String>,
    /// `(idle, total)`，`/proc/stat` 聚合行计数器。
    pub cpu: Option<(i64, i64)>,
    /// `(total_kb, used_kb)`，`used = MemTotal - MemAvailable`。
    pub mem: Option<(i64, i64)>,
    /// `(rx_bytes, tx_bytes)`，除 `lo` 外全部接口累计。
    pub net: Option<(i64, i64)>,
    pub uptime_seconds: Option<f64>,
    pub partitions: Option<Vec<(String, u8)>>,
}

impl DumpData {
    /// 非 Linux 远端（无任何可解析段）时为 false。
    pub fn has_any_section(&self) -> bool {
        self.host.as_deref().is_some_and(|h| !h.is_empty())
            || self.cpu.is_some()
            || self.mem.is_some()
            || self.net.is_some()
            || self.uptime_seconds.is_some()
            || self.partitions.is_some()
    }
}

/// 单次采样快照（C# `MonitorSnapshot`）。
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorSnapshot {
    pub host: Option<String>,
    pub cpu_percent: Option<f64>,
    /// `(used_gb, total_gb)`。
    pub ram: Option<(f64, f64)>,
    pub net_up_mbps: Option<f64>,
    pub net_down_mbps: Option<f64>,
    pub uptime: Option<f64>,
    pub partitions: Option<Vec<(String, u8)>>,
}

impl MonitorSnapshot {
    /// 渲染状态栏整行文本：段间两个空格，关闭或缺失的段省略。
    pub fn format(&self, options: MonitorOptions) -> String {
        let mut parts: Vec<String> = Vec::new();
        if options.show_host
            && let Some(host) = self.host.as_deref().filter(|h| !h.is_empty())
        {
            parts.push(host.to_string());
        }
        if options.show_cpu
            && let Some(cpu) = self.cpu_percent
        {
            let pct = cpu.round().clamp(0.0, 100.0) as i32;
            parts.push(format!("{pct}%"));
        }
        if options.show_ram
            && let Some((used, total)) = self.ram
        {
            parts.push(format!("{used:.2} GB / {total:.2} GB"));
        }
        let mut net: Vec<String> = Vec::new();
        if options.show_net_up
            && let Some(up) = self.net_up_mbps
        {
            net.push(format!("↑{up:.2}Mb/s"));
        }
        if options.show_net_down
            && let Some(down) = self.net_down_mbps
        {
            net.push(format!("↓{down:.2}Mb/s"));
        }
        if !net.is_empty() {
            parts.push(net.join(" "));
        }
        if options.show_uptime
            && let Some(uptime) = self.uptime
        {
            parts.push(format_uptime(uptime));
        }
        if options.show_partitions
            && let Some(partitions) = self.partitions.as_ref().filter(|p| !p.is_empty())
        {
            parts.push(
                partitions
                    .iter()
                    .map(|(mount, pct)| format!("{mount}: {pct}%"))
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        parts.join("  ")
    }
}

/// 解析整段 dump 输出；格式错误的段返回 `None`，不抛错。
pub fn parse_dump(output: &str) -> DumpData {
    let mut data = DumpData::default();
    if output.is_empty() {
        return data;
    }
    for raw_line in output.split('\n') {
        let line = raw_line.trim_end_matches(['\r', ' ', '\t']);
        let Some(eq) = line.find('=') else { continue };
        if eq < 5 || !line.starts_with("MON_") {
            continue;
        }
        let key = &line[..eq];
        let value = line[eq + 1..].trim();
        if value.is_empty() {
            continue;
        }
        match key {
            "MON_HOST" => data.host = Some(value.to_string()),
            "MON_CPU" => data.cpu = parse_cpu_line(value),
            "MON_MEM" => data.mem = parse_mem_info(value),
            "MON_NET" => data.net = parse_net_dev(value),
            "MON_UP" => data.uptime_seconds = parse_seconds(value),
            "MON_DF" => data.partitions = parse_df(value),
            _ => {}
        }
    }
    data
}

fn parse_cpu_line(value: &str) -> Option<(i64, i64)> {
    let fields: Vec<&str> = value.split_whitespace().collect();
    // 至少需要 cpu user nice system idle 五个字段。
    if fields.len() < 5 || fields[0] != "cpu" {
        return None;
    }
    let mut total = 0i64;
    let mut idle = 0i64;
    for (i, field) in fields.iter().enumerate().skip(1) {
        let v: i64 = field.parse().ok()?;
        total += v;
        // fields[4]=idle fields[5]=iowait
        if i == 4 || i == 5 {
            idle += v;
        }
    }
    Some((idle, total))
}

fn parse_mem_info(value: &str) -> Option<(i64, i64)> {
    let mut total = None;
    let mut available = None;
    for token in value.split('|') {
        let token = token.trim();
        let Some(colon) = token.find(':') else {
            continue;
        };
        let fields: Vec<&str> = token[colon + 1..].split_whitespace().collect();
        let Some(first) = fields.first() else {
            continue;
        };
        let Ok(v) = first.parse::<i64>() else {
            continue;
        };
        if token.starts_with("MemTotal:") {
            total = Some(v);
        } else if token.starts_with("MemAvailable:") {
            available = Some(v);
        }
    }
    let total = total?;
    let available = available?;
    if available > total {
        return None;
    }
    Some((total, total - available))
}

fn parse_net_dev(value: &str) -> Option<(i64, i64)> {
    let fields: Vec<&str> = value.split_whitespace().collect();
    if fields.len() < 2 {
        return None;
    }
    Some((fields[0].parse().ok()?, fields[1].parse().ok()?))
}

fn parse_seconds(value: &str) -> Option<f64> {
    let first = value.split_whitespace().next()?;
    let seconds: f64 = first.parse().ok()?;
    (seconds >= 0.0).then_some(seconds)
}

fn parse_df(value: &str) -> Option<Vec<(String, u8)>> {
    let mut list = Vec::new();
    for token in value.split('|') {
        let token = token.trim();
        let Some(pct) = token.find('%') else { continue };
        if pct == 0 {
            continue;
        }
        let Ok(p) = token[..pct].parse::<u8>() else {
            continue;
        };
        let mount = token[pct + 1..].trim();
        if mount.is_empty() {
            continue;
        }
        list.push((mount.to_string(), p));
    }
    (!list.is_empty()).then_some(list)
}

/// CPU 占用率：`100 * (dTotal - dIdle) / dTotal`；计数回退返回 `None`。
pub fn cpu_delta(prev: Option<(i64, i64)>, cur: Option<(i64, i64)>) -> Option<f64> {
    let (p_idle, p_total) = prev?;
    let (c_idle, c_total) = cur?;
    let d_total = c_total - p_total;
    if d_total <= 0 {
        return None;
    }
    let d_idle = c_idle - p_idle;
    Some((100.0 * (d_total - d_idle) as f64 / d_total as f64).clamp(0.0, 100.0))
}

/// 网络速率（Mb/s，十进制 1e6）：`(Δbytes * 8) / Δt`；`dt <= 50 ms` 或计数
/// 回退按 0 处理。返回 `(上传, 下载)`，`rx` 对应下载、`tx` 对应上传。
pub fn net_rate(prev: Option<(i64, i64)>, cur: Option<(i64, i64)>, dt_sec: f64) -> (f64, f64) {
    let (Some((p_rx, p_tx)), Some((c_rx, c_tx))) = (prev, cur) else {
        return (0.0, 0.0);
    };
    if dt_sec <= 0.05 {
        return (0.0, 0.0);
    }
    let d_rx = (c_rx - p_rx).max(0);
    let d_tx = (c_tx - p_tx).max(0);
    (
        d_tx as f64 * 8.0 / 1e6 / dt_sec,
        d_rx as f64 * 8.0 / 1e6 / dt_sec,
    )
}

/// 运行时长取主单位，单数用 `day`/`hour`。
pub fn format_uptime(seconds: f64) -> String {
    if seconds >= 86_400.0 {
        let days = (seconds / 86_400.0) as i64;
        return format!("{days} {}", if days == 1 { "day" } else { "days" });
    }
    if seconds >= 3_600.0 {
        let hours = (seconds / 3_600.0) as i64;
        return format!("{hours} {}", if hours == 1 { "hour" } else { "hours" });
    }
    if seconds >= 60.0 {
        return format!("{} min", (seconds / 60.0) as i64);
    }
    format!("{} s", seconds as i64)
}

// ---- 轮询引擎与后台句柄 ----

/// 一次轮询的判定结果。
#[derive(Debug, Clone, PartialEq)]
pub enum SampleOutcome {
    Snapshot(MonitorSnapshot),
    /// 本轮失败但未达停止阈值（或本轮为首次基线）。
    Skip,
    /// 连续失败达到阈值，调用方应停止轮询。
    Failed(&'static str),
}

/// 由连接层提供的单次 exec 实现。
pub type ExecSource = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// 轮询引擎：维护相邻采样基线并应用连续失败策略（C# `RemoteMonitor`）。
#[derive(Debug, Default)]
pub struct MonitorEngine {
    prev_cpu: Option<(i64, i64)>,
    prev_net: Option<(i64, i64)>,
    prev_sample: Option<Instant>,
    failures: u32,
}

impl MonitorEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// 清空差分基线与失败计数（对应 C# `Start` 的重置）。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// 拉取并解析一轮采样；`now` 仅用于网络速率的时间差。
    pub fn poll(
        &mut self,
        source: &dyn Fn() -> Result<String, String>,
        now: Instant,
    ) -> SampleOutcome {
        let raw = match source() {
            Ok(raw) => raw,
            Err(_) => return self.fail("transport"),
        };
        let data = parse_dump(&raw);
        if !data.has_any_section() {
            return self.fail("unsupported");
        }

        self.failures = 0;

        let cpu_percent = cpu_delta(self.prev_cpu, data.cpu);
        if data.cpu.is_some() {
            self.prev_cpu = data.cpu;
        }

        let (net_up_mbps, net_down_mbps) = if data.net.is_some() {
            // 首次只有基线，速率为 null（spec §3.1）。
            let rates = if self.prev_net.is_some() {
                let dt = self
                    .prev_sample
                    .map_or(0.0, |prev| (now - prev).as_secs_f64());
                let (up, down) = net_rate(self.prev_net, data.net, dt);
                (Some(up), Some(down))
            } else {
                (None, None)
            };
            self.prev_net = data.net;
            self.prev_sample = Some(now);
            rates
        } else {
            (None, None)
        };

        SampleOutcome::Snapshot(MonitorSnapshot {
            host: data.host,
            cpu_percent,
            ram: data
                .mem
                .map(|(total, used)| (used as f64 / 1_048_576.0, total as f64 / 1_048_576.0)),
            net_up_mbps,
            net_down_mbps,
            uptime: data.uptime_seconds,
            partitions: data.partitions,
        })
    }

    fn fail(&mut self, reason: &'static str) -> SampleOutcome {
        self.failures += 1;
        if self.failures >= MAX_CONSECUTIVE_FAILURES {
            SampleOutcome::Failed(reason)
        } else {
            SampleOutcome::Skip
        }
    }
}

/// 后台线程推给 UI 的事件。
#[derive(Debug, Clone, PartialEq)]
pub enum MonitorEvent {
    Snapshot(MonitorSnapshot),
    Failed(&'static str),
}

/// 后台轮询句柄；`Drop` 或 `stop` 停止线程。
pub struct MonitorHandle {
    rx: Receiver<MonitorEvent>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl MonitorHandle {
    pub fn try_recv(&self) -> Option<MonitorEvent> {
        self.rx.try_recv().ok()
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // 轮询线程可能正阻塞在 `ExecSource` 的 5 s 等待里；在 UI 线程 join
            // 会让切 tab/关 tab 卡住整窗。已结束的线程顺手回收，仍在运行的
            // 丢弃句柄即可：stop 标志与接收端 drop 都会让它尽快退出。
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

impl Drop for MonitorHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 启动后台轮询线程：立即采样一次，之后按 `interval` 重复。
pub fn spawn_monitor(source: ExecSource, interval: Duration) -> MonitorHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("remote-monitor".into())
        .spawn(move || {
            let mut engine = MonitorEngine::new();
            loop {
                if thread_stop.load(Ordering::Relaxed) {
                    return;
                }
                match engine.poll(&|| source(DUMP_SCRIPT), Instant::now()) {
                    SampleOutcome::Snapshot(snapshot) => {
                        if tx.send(MonitorEvent::Snapshot(snapshot)).is_err() {
                            return;
                        }
                    }
                    SampleOutcome::Failed(reason) => {
                        let _ = tx.send(MonitorEvent::Failed(reason));
                        return;
                    }
                    SampleOutcome::Skip => {}
                }
                let deadline = Instant::now() + interval;
                while Instant::now() < deadline {
                    if thread_stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let remain = deadline.saturating_duration_since(Instant::now());
                    std::thread::sleep(remain.min(Duration::from_millis(25)));
                }
            }
        })
        .expect("spawn remote-monitor thread");
    MonitorHandle {
        rx,
        stop,
        thread: Some(thread),
    }
}
