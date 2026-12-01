//! 远端 POSIX 路径工具（对齐 C# `SftpPath`）。
//!
//! 远端始终使用 `/`，不与本地 Windows 路径混用；`..` 不越过根。

/// 远端路径分隔符。
pub const SEPARATOR: char = '/';

/// 远端根。
pub const ROOT: &str = "/";

/// 拼接 base 与子名，保证中间恰好一个分隔符。
pub fn combine(base: &str, name: &str) -> String {
    let base = if base.is_empty() { ROOT } else { base };
    let mut out = String::with_capacity(base.len() + name.len() + 1);
    out.push_str(base);
    if !base.ends_with(SEPARATOR) {
        out.push(SEPARATOR);
    }
    out.push_str(name);
    out
}

/// 父目录；根的父目录是根。
pub fn parent(path: &str) -> String {
    let normalized = normalize(path);
    if normalized == ROOT {
        return ROOT.to_string();
    }
    match normalized.rfind(SEPARATOR) {
        Some(index) if index > 0 => normalized[..index].to_string(),
        _ => ROOT.to_string(),
    }
}

/// 路径最后一段；根返回空串。
pub fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(SEPARATOR);
    if trimmed.is_empty() {
        return "";
    }
    match trimmed.rfind(SEPARATOR) {
        Some(index) => &trimmed[index + 1..],
        None => trimmed,
    }
}

/// 是否为根（规范化后等于 `/`）。
pub fn is_root(path: &str) -> bool {
    normalize(path) == ROOT
}

/// 折叠重复分隔符，消去 `.` 与 `..`；`..` 不越过根。
pub fn normalize(path: &str) -> String {
    if path.is_empty() {
        return ROOT.to_string();
    }

    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split(SEPARATOR) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }

    if segments.is_empty() {
        ROOT.to_string()
    } else {
        let mut out = String::with_capacity(path.len() + 1);
        for segment in segments {
            out.push(SEPARATOR);
            out.push_str(segment);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_collapses_and_clamps() {
        assert_eq!(normalize("/a//b/../c/./d"), "/a/c/d");
        assert_eq!(normalize("/../../x"), "/x");
        assert_eq!(normalize(""), "/");
        assert_eq!(normalize("a/b"), "/a/b");
        assert_eq!(normalize("/"), "/");
    }

    #[test]
    fn combine_keeps_single_separator() {
        assert_eq!(combine("/home/u", "a"), "/home/u/a");
        assert_eq!(combine("/", "a"), "/a");
        assert_eq!(combine("", "a"), "/a");
        assert_eq!(combine("/home/u/", "a"), "/home/u/a");
    }

    #[test]
    fn parent_of_root_is_root() {
        assert_eq!(parent("/"), "/");
        assert_eq!(parent("/a"), "/");
        assert_eq!(parent("/a/b"), "/a");
        assert_eq!(parent("a/b/"), "/a");
    }

    #[test]
    fn file_name_of_root_is_empty() {
        assert_eq!(file_name("/a/b.txt"), "b.txt");
        assert_eq!(file_name("/a/b/"), "b");
        assert_eq!(file_name("/"), "");
        assert_eq!(file_name(""), "");
        assert_eq!(file_name("/a"), "a");
    }

    #[test]
    fn root_detection_follows_normalize() {
        assert!(is_root("/"));
        assert!(is_root("//"));
        assert!(is_root("/a/.."));
        assert!(!is_root("/a"));
    }
}
