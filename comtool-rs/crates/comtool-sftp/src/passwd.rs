//! 读取 Unix `/etc/passwd`、`/etc/group` 的 uid/gid → 名字映射（对齐 C#
//! `PasswdUserMap`）。
//!
//! 列表只带数字 uid/gid；解析失败时浏览器保留数字。

use std::collections::HashMap;

/// 解析 passwd 文本。格式错误的行跳过；重复 uid 保留第一个名字。
pub fn parse_passwd(content: &str) -> HashMap<u32, String> {
    let mut names = HashMap::new();
    for raw_line in content.split('\n') {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() < 3 || fields[0].is_empty() {
            continue;
        }

        let uid = fields[2];
        if uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(uid) = uid.parse::<u32>() {
            names.entry(uid).or_insert_with(|| fields[0].to_string());
        }
    }
    names
}

/// 解析 group 文本。格式为 `名称:密码:gid:成员列表`；格式错误的行跳过，
/// 重复 gid 保留第一个名字。
pub fn parse_group(content: &str) -> HashMap<u32, String> {
    let mut names = HashMap::new();
    for raw_line in content.split('\n') {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() < 3 || fields[0].is_empty() {
            continue;
        }

        let gid = fields[2];
        if gid.is_empty() || !gid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(gid) = gid.parse::<u32>() {
            names.entry(gid).or_insert_with(|| fields[0].to_string());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_numeric_uid_to_name() {
        let names = parse_passwd(
            "root:x:0:0:root:/root:/bin/sh\n\
             zlgmcu:x:1000:1000::/home/zlgmcu:/bin/bash\n",
        );
        assert_eq!(names.get(&0).map(String::as_str), Some("root"));
        assert_eq!(names.get(&1000).map(String::as_str), Some("zlgmcu"));
        assert_eq!(names.get(&1), None);
    }

    #[test]
    fn skips_malformed_lines_and_keeps_first_uid() {
        let names = parse_passwd(
            "# comment\n\n\
             bad\n\
             :x:1:1::/:/bin/sh\n\
             short:x\n\
             first:x:7:7::/:/bin/sh\n\
             second:x:7:7::/:/bin/sh\n\
             text-uid:x:abc:1::/:/bin/sh\n",
        );
        assert_eq!(names.len(), 1);
        assert_eq!(names.get(&7).map(String::as_str), Some("first"));
    }

    #[test]
    fn handles_crlf() {
        let names = parse_passwd("u:x:42:42::/home/u:/bin/sh\r\n");
        assert_eq!(names.get(&42).map(String::as_str), Some("u"));
    }

    #[test]
    fn maps_numeric_gid_to_group_name() {
        let groups = parse_group(
            "root:x:0:\n\
             zlgmcu:x:1000:zlgmcu\n\
             docker:x:999:zlgmcu\n",
        );
        assert_eq!(groups.get(&0).map(String::as_str), Some("root"));
        assert_eq!(groups.get(&1000).map(String::as_str), Some("zlgmcu"));
        assert_eq!(groups.get(&999).map(String::as_str), Some("docker"));
        assert_eq!(groups.get(&1), None);
    }

    #[test]
    fn parse_group_skips_malformed_lines_and_keeps_first_gid() {
        let groups = parse_group(
            "# comment\n\n\
             bad\n\
             :x:1:\n\
             short:x\n\
             first:x:7:\n\
             second:x:7:\n\
             text-gid:x:abc:\n",
        );
        assert_eq!(groups.len(), 1);
        assert_eq!(groups.get(&7).map(String::as_str), Some("first"));
    }
}
