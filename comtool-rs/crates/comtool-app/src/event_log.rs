//! 运行日志：连接/断开、保存、录制、特殊命令等事件写入配置目录的
//! `run.log`，供「事件日志」对话框读取尾部 200 行（C# `AppLog` +
//! `ReadEventLogTail`）。不新增依赖：时间戳在 Windows 走 `GetLocalTime`，
//! 其他平台按 UTC 拆分民用日期。
//!
//! 另有保存/录制共用的文件名清洗 [`safe_file_name`]（C# `SafeFileName`）。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// 日志单文件上限（C# `AppLog.MaxBytes`：2 MiB，超出后改名为 `run.log.1`）。
const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// 指定日志文件路径（进程内只生效一次；由 `ComtoolApp::new` 调用）。
/// 超过 2 MiB 的旧日志改名保留一份，与 C# `AppLog.Initialize` 一致。
pub fn init(path: PathBuf) {
    if let Ok(meta) = std::fs::metadata(&path)
        && meta.len() > MAX_BYTES
    {
        let backup = path.with_extension("log.1");
        let _ = std::fs::remove_file(&backup);
        let _ = std::fs::rename(&path, &backup);
    }
    let _ = LOG_PATH.set(path);
}

/// 追加一行带时间戳的日志；未初始化时只写 stderr。
pub fn log(message: &str) {
    let line = format!("[{}] {message}", stamp());
    eprintln!("{line}");
    let Some(path) = LOG_PATH.get() else {
        return;
    };
    let result = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| writeln!(file, "{line}"));
    if let Err(e) = result {
        eprintln!("event log write failed: {e}");
    }
}

/// 读取日志尾部 `max_lines` 行，空行跳过；失败时返回可直接显示的提示。
pub fn tail(max_lines: usize) -> String {
    match LOG_PATH.get() {
        Some(path) => tail_of(path, max_lines),
        None => "（日志文件尚不存在）".to_string(),
    }
}

fn tail_of(path: &Path, max_lines: usize) -> String {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
            if lines.is_empty() {
                return "（日志为空）".to_string();
            }
            let start = lines.len().saturating_sub(max_lines);
            lines[start..].join("\n")
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            format!("（日志文件尚不存在）{}", path.display())
        }
        Err(e) => format!("（读取日志失败：{e}）"),
    }
}

/// `YYYY-MM-DD HH:MM:SS`，用于日志行。
pub fn stamp() -> String {
    let (year, month, day, hour, minute, second) = local_parts();
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// `YYYYMMDD-HHMMSS`，用于「保存到文件」「录制终端输出」的默认文件名。
pub fn file_stamp() -> String {
    let (year, month, day, hour, minute, second) = local_parts();
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

/// 把标签标题清洗成文件名（C# `SafeFileName`：Windows 非法字符替换为 `_`，
/// 去首尾空白，空结果回落 `terminal-output`）。
pub fn safe_file_name(name: &str) -> String {
    let sanitized: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    let trimmed = sanitized.trim();
    if trimmed.is_empty() {
        "terminal-output".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(windows)]
fn local_parts() -> (i32, u32, u32, u32, u32, u32) {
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
    (
        i32::from(time.year),
        u32::from(time.month),
        u32::from(time.day),
        u32::from(time.hour),
        u32::from(time.minute),
        u32::from(time.second),
    )
}

#[cfg(not(windows))]
fn local_parts() -> (i32, u32, u32, u32, u32, u32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    (
        year as i32,
        month,
        day,
        (rem / 3600) as u32,
        (rem % 3600 / 60) as u32,
        (rem % 60) as u32,
    )
}

/// 公历日期拆分（Howard Hinnant 算法），`days` 自 1970-01-01 起。
#[cfg_attr(windows, allow(dead_code))]
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_match_known_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(1), (1970, 1, 2));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(11_017), (2000, 3, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
    }

    #[test]
    fn tail_keeps_last_lines_and_skips_blanks() {
        let path = std::env::temp_dir().join(format!(
            "comtool-event-log-{}-{}.log",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&path, "a\n\nb\nc\n").unwrap();
        assert_eq!(tail_of(&path, 2), "b\nc");
        assert_eq!(tail_of(&path, 10), "a\nb\nc");
        std::fs::write(&path, "").unwrap();
        assert_eq!(tail_of(&path, 10), "（日志为空）");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_log_reports_path() {
        let path = std::env::temp_dir().join("comtool-event-log-missing.log");
        let _ = std::fs::remove_file(&path);
        let text = tail_of(&path, 5);
        assert!(text.starts_with("（日志文件尚不存在）"));
        assert!(text.contains("comtool-event-log-missing.log"));
    }

    #[test]
    fn safe_file_name_replaces_invalid_chars() {
        assert_eq!(safe_file_name("COM3"), "COM3");
        assert_eq!(safe_file_name("a/b:c*d?e\"f<g>h|i\\j"), "a_b_c_d_e_f_g_h_i_j");
        assert_eq!(safe_file_name("  COM3  "), "COM3");
        assert_eq!(safe_file_name("   "), "terminal-output");
        assert_eq!(safe_file_name(""), "terminal-output");
        assert_eq!(safe_file_name("线\u{7}程"), "线_程");
    }
}
