//! Cron 表达式与调度（对齐 C# `CronServer`）。
//!
//! 表达式是 5 段（分 时 日 月 周），支持 `*`、`N`、`A-B`、`*/N`、`A-B/N`、
//! `N/N`（= N..max）与逗号列表；周 0 = 周日。日与周同时受限时取 AND，
//! 与 C# 一致（非 POSIX 的 OR）。

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{LogQueue, ServerError, ServerHost};

/// 一次匹配所需的时间字段（本地时间）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CronNow {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    /// 0 = 周日。
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl CronNow {
    /// Windows 用 `GetLocalTime`；其他平台取 UTC（与 `servers_ui` 日志时间同口径）。
    pub fn local() -> CronNow {
        #[cfg(windows)]
        {
            #[repr(C)]
            #[derive(Default)]
            struct SystemTimeFields {
                year: u16,
                month: u16,
                day_of_week: u16,
                day: u16,
                hour: u16,
                minute: u16,
                second: u16,
                milliseconds: u16,
            }

            unsafe extern "system" {
                fn GetLocalTime(lp_system_time: *mut SystemTimeFields);
            }

            let mut time = SystemTimeFields::default();
            // SAFETY: GetLocalTime 只写入调用方提供的 SYSTEMTIME 结构。
            unsafe { GetLocalTime(&mut time) };
            CronNow {
                year: i32::from(time.year),
                month: time.month as u8,
                day: time.day as u8,
                weekday: time.day_of_week as u8,
                hour: time.hour as u8,
                minute: time.minute as u8,
                second: time.second as u8,
            }
        }

        #[cfg(not(windows))]
        {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let days = secs.div_euclid(86_400);
            let rem = secs.rem_euclid(86_400);
            let (year, month, day) = civil_from_days(days);
            CronNow {
                year,
                month,
                day,
                // 1970-01-01 是周四（4）。
                weekday: ((days + 4).rem_euclid(7)) as u8,
                hour: (rem / 3600) as u8,
                minute: (rem % 3600 / 60) as u8,
                second: (rem % 60) as u8,
            }
        }
    }
}

/// Howard Hinnant `civil_from_days`：Unix 纪元天数 → (年, 月, 日)。
#[cfg(not(windows))]
fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m as u8, d as u8)
}

/// 五段 cron 表达式编译后的位掩码。
#[derive(Debug, Clone)]
pub struct CronPattern {
    masks: [Vec<bool>; 5],
}

const SPECS: [(i32, i32); 5] = [
    (0, 59), // 分
    (0, 23), // 时
    (1, 31), // 日
    (1, 12), // 月
    (0, 6),  // 周，0 = 周日
];

impl CronPattern {
    pub fn parse(expression: &str) -> Result<Self, String> {
        let parts: Vec<&str> = expression
            .trim()
            .split(' ')
            .filter(|part| !part.is_empty())
            .collect();
        if parts.len() != 5 {
            return Err("cron 表达式必须是 5 段（分 时 日 月 周）".into());
        }

        let mut masks: [Vec<bool>; 5] = Default::default();
        for (i, part) in parts.iter().enumerate() {
            let (min, max) = SPECS[i];
            masks[i] = parse_field(part, min, max)?;
        }
        Ok(Self { masks })
    }

    pub fn matches(&self, now: &CronNow) -> bool {
        let in_mask = |index: usize, value: usize| {
            self.masks[index]
                .get(value)
                .copied()
                .unwrap_or(false)
        };
        in_mask(0, usize::from(now.minute))
            && in_mask(1, usize::from(now.hour))
            && now
                .day
                .checked_sub(1)
                .map(|day| in_mask(2, usize::from(day)))
                .unwrap_or(false)
            && now
                .month
                .checked_sub(1)
                .map(|month| in_mask(3, usize::from(month)))
                .unwrap_or(false)
            && in_mask(4, usize::from(now.weekday))
    }
}

fn parse_field(text: &str, min: i32, max: i32) -> Result<Vec<bool>, String> {
    let mut mask = vec![false; (max - min + 1) as usize];

    for part in text.split(',') {
        if part.is_empty() {
            return Err("cron 字段存在空项".into());
        }

        let has_step = part.contains('/');
        let (body, step) = if let Some(slash) = part.find('/') {
            let step = part[slash + 1..]
                .parse::<i32>()
                .map_err(|_| format!("cron 步长非法: {part}"))?;
            if step < 1 {
                return Err(format!("cron 步长非法: {part}"));
            }
            (&part[..slash], step)
        } else {
            (part, 1)
        };

        let (lo, hi) = if body == "*" {
            (min, max)
        } else if body.contains('-') {
            let bounds: Vec<&str> = body.split('-').collect();
            if bounds.len() != 2 {
                return Err(format!("cron 范围非法: {part}"));
            }
            let lo = bounds[0]
                .parse::<i32>()
                .map_err(|_| format!("cron 范围非法: {part}"))?;
            let hi = bounds[1]
                .parse::<i32>()
                .map_err(|_| format!("cron 范围非法: {part}"))?;
            (lo, hi)
        } else {
            match body.parse::<i32>() {
                // "N/step" 从 N 跑到 max。
                Ok(single) => (single, if has_step { max } else { single }),
                Err(_) => return Err(format!("cron 项非法: {part}")),
            }
        };

        if lo < min || hi > max || lo > hi {
            return Err(format!("cron 值超出 {min}-{max}: {part}"));
        }

        let mut value = lo;
        while value <= hi {
            mask[(value - min) as usize] = true;
            value += step;
        }
    }

    Ok(mask)
}

/// Cron 服务器配置（C# `CronServerSettings` 中被引擎使用的两项）。
#[derive(Debug, Clone, Default)]
pub struct CronConfig {
    pub expression: String,
    pub command: String,
}

/// 轮询状态：命中后异步执行命令，同一分钟只触发一次。
struct CronTicker {
    pattern: CronPattern,
    command: String,
    logs: LogQueue,
    last_minute: Option<(i32, u8, u8, u8, u8)>,
    busy: Arc<AtomicBool>,
    pid: Arc<Mutex<Option<u32>>>,
}

impl CronTicker {
    fn new(pattern: CronPattern, command: String, logs: LogQueue) -> Self {
        Self {
            pattern,
            command,
            logs,
            last_minute: None,
            busy: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(Mutex::new(None)),
        }
    }

    /// C# 只在每分钟第 0 秒命中；同一分钟最多执行一次（C# 同秒多次轮询
    /// 会重复触发，这里按分钟去重）。
    fn tick(&mut self, now: &CronNow) {
        if now.second != 0 {
            return;
        }
        let key = (now.year, now.month, now.day, now.hour, now.minute);
        if self.last_minute == Some(key) {
            return;
        }
        if !self.pattern.matches(now) {
            return;
        }
        if self.busy.load(Ordering::SeqCst) {
            return;
        }

        self.last_minute = Some(key);
        if self.command.trim().is_empty() {
            return;
        }

        self.busy.store(true, Ordering::SeqCst);
        let command = self.command.clone();
        let logs = self.logs.clone();
        let pid = self.pid.clone();
        let busy = self.busy.clone();
        std::thread::spawn(move || run_command(command, logs, pid, busy));
    }

    fn kill_current(&self) {
        let pid = self.pid.lock().ok().and_then(|mut slot| slot.take());
        if let Some(pid) = pid {
            crate::process::kill_tree(pid);
        }
    }
}

fn build_shell(command: &str) -> Command {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd.exe");
        cmd.arg("/c").arg(command);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

fn read_all(mut stream: impl Read) -> String {
    let mut text = String::new();
    let _ = stream.read_to_string(&mut text);
    text
}

fn run_command(
    command: String,
    logs: LogQueue,
    pid: Arc<Mutex<Option<u32>>>,
    busy: Arc<AtomicBool>,
) {
    logs.push(format!("[cron] 执行: {command}"));
    let mut cmd = build_shell(&command);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    crate::process::configure_child(&mut cmd);

    match cmd.spawn() {
        Ok(mut child) => {
            if let Ok(mut slot) = pid.lock() {
                *slot = Some(child.id());
            }

            let stdout = child.stdout.take().map(|s| std::thread::spawn(move || read_all(s)));
            let stderr = child.stderr.take().map(|s| std::thread::spawn(move || read_all(s)));
            let status = child.wait();

            let out = stdout
                .and_then(|handle| handle.join().ok())
                .unwrap_or_default();
            let err = stderr
                .and_then(|handle| handle.join().ok())
                .unwrap_or_default();
            let out = out.trim();
            let err = err.trim();
            if !out.is_empty() {
                logs.push(format!("[cron] {out}"));
            }
            if !err.is_empty() {
                logs.push(format!("[cron][err] {err}"));
            }
            let code = status
                .ok()
                .and_then(|status| status.code())
                .unwrap_or(-1);
            logs.push(format!("[cron] 结束 (exit {code})"));
        }
        Err(err) => logs.push(format!("[cron] 执行失败: {err}")),
    }

    if let Ok(mut slot) = pid.lock() {
        *slot = None;
    }
    busy.store(false, Ordering::SeqCst);
}

/// 每 250 ms 轮询本地时间，命中表达式时执行命令（C# `CronServer`）。
pub struct CronServer {
    expression: String,
    command: String,
    parse_error: Option<String>,
    logs: LogQueue,
    ticker: Option<Arc<Mutex<CronTicker>>>,
    thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    running: bool,
}

impl CronServer {
    pub fn new(cfg: CronConfig, logs: LogQueue) -> Self {
        let (ticker, parse_error) = match CronPattern::parse(&cfg.expression) {
            Ok(pattern) => (
                Some(Arc::new(Mutex::new(CronTicker::new(
                    pattern,
                    cfg.command.clone(),
                    logs.clone(),
                )))),
                None,
            ),
            Err(error) => (None, Some(error)),
        };

        Self {
            expression: cfg.expression,
            command: cfg.command,
            parse_error,
            logs,
            ticker,
            thread: None,
            stop: Arc::new(AtomicBool::new(false)),
            running: false,
        }
    }

    /// 测试钩子：按给定时间触发一次（不依赖真实时钟）。
    #[cfg(test)]
    fn force_tick(&self, now: &CronNow) {
        if let Some(ticker) = &self.ticker
            && let Ok(mut ticker) = ticker.lock()
        {
            ticker.tick(now);
        }
    }
}

impl ServerHost for CronServer {
    fn name(&self) -> &'static str {
        "Cron server"
    }

    fn port(&self) -> u16 {
        0
    }

    fn is_running(&self) -> bool {
        self.running
    }

    fn start(&mut self) -> Result<(), ServerError> {
        if self.running {
            return Ok(());
        }

        if let Some(error) = &self.parse_error {
            self.logs.push(format!("Cron 表达式无效：{error}"));
            return Ok(());
        }

        if self.command.trim().is_empty() {
            self.logs
                .push("执行命令为空，Cron 服务器已就绪但不会执行任务");
        }

        let ticker = self
            .ticker
            .clone()
            .expect("表达式有效时构造了 ticker");
        let stop = self.stop.clone();
        self.thread = Some(std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let now = CronNow::local();
                if let Ok(mut ticker) = ticker.lock() {
                    ticker.tick(&now);
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }));

        self.running = true;
        self.logs
            .push(format!("Cron server started ({})", self.expression));
        Ok(())
    }

    fn stop(&mut self) {
        if !self.running && self.thread.is_none() {
            return;
        }

        self.stop.store(true, Ordering::SeqCst);
        if let Some(ticker) = &self.ticker
            && let Ok(ticker) = ticker.lock()
        {
            ticker.kill_current();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.running = false;
        self.logs.push("Cron server stopped");
    }
}

impl Drop for CronServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::{CronConfig, CronNow, CronPattern, CronTicker, CronServer};
    use crate::{LogQueue, ServerHost};
    use std::time::{Duration, Instant};

    fn now(minute: u8, hour: u8, day: u8, month: u8, weekday: u8) -> CronNow {
        CronNow {
            year: 2026,
            month,
            day,
            weekday,
            hour,
            minute,
            second: 0,
        }
    }

    #[test]
    fn wildcard_and_step() {
        let p = CronPattern::parse("*/5 * * * *").unwrap();
        assert!(p.matches(&now(0, 0, 1, 1, 4)));
        assert!(p.matches(&now(55, 23, 31, 12, 0)));
        assert!(!p.matches(&now(3, 0, 1, 1, 4)));
    }

    #[test]
    fn ranges_lists_and_n_over_step() {
        let p = CronPattern::parse("1-10/2,20 9-17 * * 1-5").unwrap();
        assert!(p.matches(&now(1, 9, 1, 1, 1)));
        assert!(p.matches(&now(20, 17, 1, 1, 5)));
        assert!(!p.matches(&now(2, 9, 1, 1, 1)));
        assert!(!p.matches(&now(1, 9, 1, 1, 0)));

        // N/N = N..max。
        let p = CronPattern::parse("58/1 * * * *").unwrap();
        assert!(p.matches(&now(59, 0, 1, 1, 4)));
    }

    #[test]
    fn day_and_weekday_are_and_not_or() {
        let p = CronPattern::parse("0 0 1 * 0").unwrap();
        assert!(p.matches(&now(0, 0, 1, 1, 0)));
        assert!(!p.matches(&now(0, 0, 2, 1, 0)));
        assert!(!p.matches(&now(0, 0, 1, 1, 1)));
    }

    #[test]
    fn errors_match_csharp_text() {
        assert_eq!(
            CronPattern::parse("* * * *").unwrap_err(),
            "cron 表达式必须是 5 段（分 时 日 月 周）"
        );
        assert_eq!(
            CronPattern::parse("1,,2 * * * *").unwrap_err(),
            "cron 字段存在空项"
        );
        assert_eq!(
            CronPattern::parse("*/0 * * * *").unwrap_err(),
            "cron 步长非法: */0"
        );
        assert_eq!(
            CronPattern::parse("1-2-3 * * * *").unwrap_err(),
            "cron 范围非法: 1-2-3"
        );
        assert_eq!(
            CronPattern::parse("abc * * * *").unwrap_err(),
            "cron 项非法: abc"
        );
        assert_eq!(
            CronPattern::parse("60 * * * *").unwrap_err(),
            "cron 值超出 0-59: 60"
        );
        // 制表符不作分隔符：只剩 4 段。
        assert!(CronPattern::parse("0\t* * * *").is_err());
    }

    #[test]
    fn local_time_fields_are_in_range() {
        let now = CronNow::local();
        assert!((1..=12).contains(&now.month), "{now:?}");
        assert!((1..=31).contains(&now.day), "{now:?}");
        assert!(now.weekday <= 6, "{now:?}");
        assert!(now.hour <= 23 && now.minute <= 59 && now.second <= 59);
    }

    /// 轮询等待日志出现指定子串（最多 5 s）。
    fn wait_log(logs: &LogQueue, needle: &str) -> Vec<String> {
        let started = Instant::now();
        let mut lines = Vec::new();
        while started.elapsed() < Duration::from_secs(5) {
            lines.extend(logs.drain());
            if lines.iter().any(|line| line.contains(needle)) {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("日志未出现 {needle:?}: {lines:?}");
    }

    #[test]
    fn invalid_expression_leaves_server_stopped() {
        let logs = LogQueue::new();
        let mut server = CronServer::new(
            CronConfig {
                expression: "* * * *".into(),
                command: "echo x".into(),
            },
            logs.clone(),
        );
        server.start().unwrap();
        assert!(!server.is_running());
        let lines = logs.drain();
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("Cron 表达式无效：cron 表达式必须是 5 段")),
            "{lines:?}"
        );
    }

    #[test]
    fn empty_command_starts_and_stops() {
        let logs = LogQueue::new();
        let mut server = CronServer::new(
            CronConfig {
                expression: "* * * * *".into(),
                command: "  ".into(),
            },
            logs.clone(),
        );
        server.start().unwrap();
        assert!(server.is_running());
        let lines = logs.drain();
        assert!(
            lines
                .iter()
                .any(|line| line.contains("执行命令为空，Cron 服务器已就绪但不会执行任务")),
            "{lines:?}"
        );

        server.stop();
        assert!(!server.is_running());
        assert!(logs.drain().iter().any(|line| line == "Cron server stopped"));
    }

    #[test]
    fn runs_at_most_once_per_minute() {
        let logs = LogQueue::new();
        let mut ticker = CronTicker::new(
            CronPattern::parse("* * * * *").unwrap(),
            "echo wp8-cron-test".into(),
            logs.clone(),
        );
        let now = now(30, 12, 2, 12, 3);
        ticker.tick(&now);
        ticker.tick(&now);

        let lines = wait_log(&logs, "[cron] 结束 (exit 0)");
        let runs = lines
            .iter()
            .filter(|line| line.starts_with("[cron] 执行:"))
            .count();
        assert_eq!(runs, 1, "{lines:?}");
        assert!(
            lines.iter().any(|line| line == "[cron] wp8-cron-test"),
            "{lines:?}"
        );
    }

    #[test]
    fn skips_when_second_is_not_zero() {
        let logs = LogQueue::new();
        let mut ticker = CronTicker::new(
            CronPattern::parse("* * * * *").unwrap(),
            "echo should-not-run".into(),
            logs.clone(),
        );
        let mut now = now(30, 12, 2, 12, 3);
        now.second = 1;
        ticker.tick(&now);
        std::thread::sleep(Duration::from_millis(300));
        assert!(logs.drain().is_empty());
    }

    #[test]
    fn stop_kills_running_command() {
        let logs = LogQueue::new();
        let command = if cfg!(windows) {
            "ping -n 30 127.0.0.1 >nul"
        } else {
            "sleep 30"
        };
        let mut server = CronServer::new(
            CronConfig {
                // 只在 1 月 1 日 00:00 命中，避免后台轮询线程干扰本次强制触发。
                expression: "0 0 1 1 *".into(),
                command: command.into(),
            },
            logs.clone(),
        );
        server.start().unwrap();
        server.force_tick(&now(0, 0, 1, 1, 4));
        wait_log(&logs, "[cron] 执行:");

        let started = Instant::now();
        server.stop();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!server.is_running());
        assert!(logs.drain().iter().any(|line| line == "Cron server stopped"));
    }
}
