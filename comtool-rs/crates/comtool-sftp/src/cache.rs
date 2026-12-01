//! 内建查看器与系统默认程序使用的本地缓存路径（对齐 C#
//! `SftpPathCache`）。
//!
//! 保留远端 home 下的相对结构，重复打开同一文件复用同一位置；
//! home 之外的路径退化为文件名。非法字符替换为 `_`，远端名字无法逃出
//! 缓存目录。

use std::path::{Path, PathBuf};

use crate::path::{file_name, normalize};

/// 把远端路径映射到本地缓存根下。
pub fn cache_path(cache_root: &Path, remote_home: &str, remote_path: &str) -> PathBuf {
    let normalized = normalize(remote_path);
    let trimmed_home = normalize(remote_home).trim_end_matches('/').to_string();
    let mut relative = String::new();

    let home_prefix = format!("{trimmed_home}/");
    if !trimmed_home.is_empty() && normalized.starts_with(&home_prefix) {
        relative = normalized[trimmed_home.len() + 1..].to_string();
    } else if trimmed_home.is_empty() && normalized.len() > 1 {
        // home 就是根：保留根下全部相对结构。
        relative = normalized[1..].to_string();
    }

    let mut path = cache_root.to_path_buf();
    if !relative.is_empty() {
        for segment in relative.split('/') {
            let safe = sanitize_segment(segment);
            if !safe.is_empty() {
                path.push(safe);
            }
        }
    }

    // home 之外（或没有可用相对段）：只保留文件名。
    if path == cache_root {
        let name = sanitize_segment(file_name(&normalized));
        if !name.is_empty() {
            path.push(name);
        }
    }

    path
}

/// 把本地文件名非法字符替换为 `_`。
pub fn sanitize_segment(segment: &str) -> String {
    segment
        .chars()
        .map(|ch| match ch {
            '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_home_relative_structure() {
        assert_eq!(
            cache_path(Path::new("/cache"), "/home/u", "/home/u/a/b c.txt"),
            PathBuf::from("/cache/a/b c.txt")
        );
        assert_eq!(
            cache_path(Path::new("/cache"), "/home/u", "/home/u/a/b.txt"),
            PathBuf::from("/cache/a/b.txt")
        );
    }

    #[test]
    fn outside_home_falls_back_to_name() {
        assert_eq!(
            cache_path(Path::new("/cache"), "/home/u", "/etc/x:y"),
            PathBuf::from("/cache/x_y")
        );
    }

    #[test]
    fn root_home_keeps_everything_below() {
        assert_eq!(
            cache_path(Path::new("/cache"), "/", "/var/tmp/a.txt"),
            PathBuf::from("/cache/var/tmp/a.txt")
        );
    }

    #[test]
    fn home_with_trailing_slash_is_normalized() {
        assert_eq!(
            cache_path(Path::new("/cache"), "/home/u/", "/home/u/x.txt"),
            PathBuf::from("/cache/x.txt")
        );
        assert_eq!(
            cache_path(Path::new("/cache"), "/home/u", "/home/ux/x.txt"),
            PathBuf::from("/cache/x.txt")
        );
    }

    #[test]
    fn sanitize_blocks_path_escapes() {
        assert_eq!(sanitize_segment("a\\b:c"), "a_b_c");
        // 远端 `..` 在 normalize 中已折叠，不会成为缓存目录的段。
        assert_eq!(
            cache_path(Path::new("/cache"), "/home/u", "/home/u/../../etc/passwd"),
            PathBuf::from("/cache/passwd")
        );
        assert_eq!(
            cache_path(Path::new("/cache"), "/home/u", "/home/u/x:*"),
            PathBuf::from("/cache/x__")
        );
    }
}
