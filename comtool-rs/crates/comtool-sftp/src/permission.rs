//! 远端条目的九个权限位（对齐 C# `SftpPermission`）。
//!
//! 执行位与读位独立：`0111` 表示只可执行。

use std::fmt;

/// 九个权限位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Permission {
    pub owner_read: bool,
    pub owner_write: bool,
    pub owner_execute: bool,
    pub group_read: bool,
    pub group_write: bool,
    pub group_execute: bool,
    pub others_read: bool,
    pub others_write: bool,
    pub others_execute: bool,
}

impl Permission {
    /// 取八进制模式低 9 位。
    pub fn from_octal(mode: u32) -> Self {
        let bits = mode & 0o777;
        let owner = (bits >> 6) & 0b111;
        let group = (bits >> 3) & 0b111;
        let others = bits & 0b111;
        Self {
            owner_read: owner & 0b100 != 0,
            owner_write: owner & 0b010 != 0,
            owner_execute: owner & 0b001 != 0,
            group_read: group & 0b100 != 0,
            group_write: group & 0b010 != 0,
            group_execute: group & 0b001 != 0,
            others_read: others & 0b100 != 0,
            others_write: others & 0b010 != 0,
            others_execute: others & 0b001 != 0,
        }
    }

    /// 合并为八进制模式（0–0o777）。
    pub fn to_octal(&self) -> u32 {
        let owner = (self.owner_read as u32) << 2
            | (self.owner_write as u32) << 1
            | self.owner_execute as u32;
        let group = (self.group_read as u32) << 2
            | (self.group_write as u32) << 1
            | self.group_execute as u32;
        let others = (self.others_read as u32) << 2
            | (self.others_write as u32) << 1
            | self.others_execute as u32;
        (owner << 6) | (group << 3) | others
    }

    /// 三位八进制文本，例如 `644`。
    pub fn to_octal_text(&self) -> String {
        format!("{:03o}", self.to_octal())
    }

    /// 解析 1–4 位八进制文本；非法输入返回 `None`。
    pub fn from_octal_text(text: &str) -> Option<Self> {
        let digits = text.trim();
        if digits.is_empty()
            || digits.len() > 4
            || !digits.bytes().all(|b| b.is_ascii_digit() && b < b'8')
        {
            return None;
        }
        u32::from_str_radix(digits, 8).ok().map(Self::from_octal)
    }

    /// `rwxr-xr-x` 形式。
    pub fn to_rwx(&self) -> String {
        fn group(read: bool, write: bool, execute: bool) -> String {
            [
                if read { 'r' } else { '-' },
                if write { 'w' } else { '-' },
                if execute { 'x' } else { '-' },
            ]
            .iter()
            .collect()
        }
        group(self.owner_read, self.owner_write, self.owner_execute)
            + &group(self.group_read, self.group_write, self.group_execute)
            + &group(self.others_read, self.others_write, self.others_execute)
    }

    /// 解析 9 字符 `rwx` 文本；长度不符或字符非法返回 `None`。
    pub fn from_rwx(text: &str) -> Option<Self> {
        let chars: Vec<char> = text.chars().collect();
        if chars.len() != 9 {
            return None;
        }
        let slots = "rwxrwxrwx".chars().collect::<Vec<_>>();
        for (index, ch) in chars.iter().enumerate() {
            if *ch != '-' && *ch != slots[index] {
                return None;
            }
        }
        let has = |base: usize, expected: char| chars[base] == expected;
        Some(Self {
            owner_read: has(0, 'r'),
            owner_write: has(1, 'w'),
            owner_execute: has(2, 'x'),
            group_read: has(3, 'r'),
            group_write: has(4, 'w'),
            group_execute: has(5, 'x'),
            others_read: has(6, 'r'),
            others_write: has(7, 'w'),
            others_execute: has(8, 'x'),
        })
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rwx())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octal_round_trip() {
        let permission = Permission::from_octal(0o640);
        assert!(permission.owner_read && permission.owner_write && !permission.owner_execute);
        assert_eq!(permission.to_octal(), 0o640);
        assert_eq!(permission.to_octal_text(), "640");
        assert_eq!(permission.to_rwx(), "rw-r-----");
    }

    #[test]
    fn execute_only_bits_are_preserved() {
        let permission = Permission::from_octal(0o111);
        assert_eq!(permission.to_rwx(), "--x--x--x");
        assert_eq!(permission.to_octal(), 0o111);
    }

    #[test]
    fn octal_text_accepts_leading_zero_and_digits() {
        assert_eq!(
            Permission::from_octal_text("0755").unwrap().to_octal(),
            0o755
        );
        assert_eq!(
            Permission::from_octal_text(" 644 ").unwrap().to_octal(),
            0o644
        );
        assert_eq!(Permission::from_octal_text("0").unwrap().to_octal(), 0);
        assert!(Permission::from_octal_text("").is_none());
        assert!(Permission::from_octal_text("8").is_none());
        assert!(Permission::from_octal_text("rwx").is_none());
    }

    #[test]
    fn rwx_parse_requires_nine_valid_slots() {
        assert_eq!(Permission::from_rwx("rwx--x---").unwrap().to_octal(), 0o710);
        assert_eq!(Permission::from_rwx("---------").unwrap().to_octal(), 0);
        assert!(Permission::from_rwx("rw-r--r-").is_none());
        assert!(Permission::from_rwx("xxxxxxxxx").is_none());
        assert!(Permission::from_rwx("wrxr-xr-x").is_none());
    }

    #[test]
    fn high_bits_are_dropped_like_csharp() {
        assert_eq!(Permission::from_octal(0o4755).to_octal_text(), "755");
    }
}
