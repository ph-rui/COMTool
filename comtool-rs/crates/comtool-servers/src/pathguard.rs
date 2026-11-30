//! 客户端路径 → 根目录内路径的词法解析（对齐 C# `ResolvePath` / `ResolveSubPath`）。
//!
//! 不做符号链接解析（C# `Path.GetFullPath` 同样不解析链接），只做词法归约：
//! - `\` 视为 `/`；
//! - `..` 可以归约，但不能越过根目录；
//! - 含 NUL、盘符、`:` 的段一律拒绝；FTP 额外拒绝绝对路径。

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinMode {
    /// HTTP/TFTP：去掉前导 `/` 后按相对路径解析。
    StripLeadingSlash,
    /// FTP：前导 `/`、`\` 或盘符视为绝对路径，直接拒绝。
    RejectAbsolute,
}

/// `true` 表示相对路径中存在 `..` 段（TFTP 语义：任何 `..` 都拒绝）。
pub fn has_parent_segment(rel: &str) -> bool {
    rel.replace('\\', "/").split('/').any(|seg| seg == "..")
}

fn has_drive_prefix(seg: &str) -> bool {
    let b = seg.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// 把客户端给的 `rel` 解析到 `root` 内；越界或非法返回 `None`。
///
/// 结果等于 `root` 本身时返回 `Some(root)`，由调用方决定是否允许
/// （HTTP 允许，TFTP/FTP 的目录操作另有判断）。
pub fn join_under_root(root: &Path, rel: &str, mode: JoinMode) -> Option<PathBuf> {
    if rel.contains('\0') {
        return None;
    }

    let normalized = rel.replace('\\', "/");
    let body = match mode {
        JoinMode::StripLeadingSlash => normalized.trim_start_matches('/'),
        JoinMode::RejectAbsolute => {
            if normalized.starts_with('/') {
                return None;
            }
            normalized.as_str()
        }
    };

    let mut stack: Vec<&str> = Vec::new();
    for seg in body.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg.contains(':') || has_drive_prefix(seg) {
            return None;
        }
        if seg == ".." {
            if stack.pop().is_none() {
                return None;
            }
            continue;
        }
        stack.push(seg);
    }

    Some(
        stack
            .iter()
            .fold(root.to_path_buf(), |path, seg| path.join(seg)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_parent_escape() {
        let root = Path::new("/srv/root");
        assert_eq!(
            join_under_root(root, "../etc/passwd", JoinMode::StripLeadingSlash),
            None
        );
        assert_eq!(
            join_under_root(root, "a/../../etc", JoinMode::StripLeadingSlash),
            None
        );
        assert_eq!(
            join_under_root(root, "a/../../etc", JoinMode::RejectAbsolute),
            None
        );
    }

    #[test]
    fn normalizes_inner_parent() {
        let root = Path::new("/srv/root");
        assert_eq!(
            join_under_root(root, "a/../b.txt", JoinMode::StripLeadingSlash),
            Some(PathBuf::from("/srv/root/b.txt"))
        );
        assert_eq!(
            join_under_root(root, "/sub/./x.txt", JoinMode::StripLeadingSlash),
            Some(PathBuf::from("/srv/root/sub/x.txt"))
        );
    }

    #[test]
    fn ftp_rejects_absolute_and_backslash_absolute() {
        let root = Path::new("/srv/root");
        assert_eq!(
            join_under_root(root, "/etc/passwd", JoinMode::RejectAbsolute),
            None
        );
        assert_eq!(
            join_under_root(root, "\\windows\\x", JoinMode::RejectAbsolute),
            None
        );
        assert_eq!(
            join_under_root(root, "C:/windows/x", JoinMode::RejectAbsolute),
            None
        );
    }

    #[test]
    fn root_itself_is_returned_for_empty_relative() {
        let root = Path::new("/srv/root");
        assert_eq!(
            join_under_root(root, "", JoinMode::StripLeadingSlash),
            Some(root.to_path_buf())
        );
        assert_eq!(
            join_under_root(root, ".", JoinMode::RejectAbsolute),
            Some(root.to_path_buf())
        );
    }

    #[test]
    fn parent_segment_detection() {
        assert!(has_parent_segment("../x"));
        assert!(has_parent_segment("a\\..\\b"));
        assert!(has_parent_segment("a/../b"));
        assert!(!has_parent_segment("..."));
    }

    #[test]
    fn nul_and_colon_rejected() {
        let root = Path::new("/srv/root");
        assert_eq!(
            join_under_root(root, "a\0b", JoinMode::StripLeadingSlash),
            None
        );
        assert_eq!(
            join_under_root(root, "a/b:c", JoinMode::StripLeadingSlash),
            None
        );
    }
}
