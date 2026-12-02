//! Cron 表达式与调度（对齐 C# `CronServer`）。
//!
//! 表达式是 5 段（分 时 日 月 周），支持 `*`、`N`、`A-B`、`*/N`、`A-B/N`、
//! `N/N`（= N..max）与逗号列表；周 0 = 周日。日与周同时受限时取 AND，
//! 与 C# 一致（非 POSIX 的 OR）。

use std::time::{SystemTime, UNIX_EPOCH};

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

#[cfg(test)]
mod tests {
    use super::{CronNow, CronPattern};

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
}
