//! 传输目标已存在时的冲突命名（对齐 C# `SftpConflict` 与
//! `SftpConflictNaming`）。

/// 用户对一次冲突的决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAction {
    /// 用源文件覆盖目标。
    Overwrite,
    /// 保留目标，继续下一个文件。
    Skip,
    /// 写到另一个名字。
    Rename,
    /// 中止整个传输。
    Cancel,
}

/// 一次冲突的决定；`new_name` 为空时使用引擎给出的建议名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictDecision {
    pub action: ConflictAction,
    pub new_name: Option<String>,
}

impl ConflictDecision {
    pub fn new(action: ConflictAction) -> Self {
        Self {
            action,
            new_name: None,
        }
    }

    pub fn rename(name: impl Into<String>) -> Self {
        Self {
            action: ConflictAction::Rename,
            new_name: Some(name.into()),
        }
    }
}

/// 交给用户的冲突信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictContext {
    /// 源路径。
    pub source_path: String,
    /// 已存在的目标路径。
    pub target_path: String,
    /// 目标字节数。
    pub target_size: u64,
    /// 目标最后修改时间（Unix 秒）；未知为 `None`。
    pub target_modified: Option<i64>,
    /// 建议的新名字（目标目录下尚未占用）。
    pub suggested_rename: String,
}

/// 在扩展名前插入序号：`a.txt` → `a (1).txt`，`a` → `a (1)`。
///
/// 与 C# 一致，点开头且位于第 0 位的名字（`.bashrc`）按无扩展名处理，
/// 结果为 `.bashrc (1)`。
pub fn suggest_rename(file_name: &str, index: usize) -> String {
    match file_name.rfind('.') {
        Some(dot) if dot > 0 => {
            let (stem, extension) = file_name.split_at(dot);
            format!("{stem} ({index}){extension}")
        }
        _ => format!("{file_name} ({index})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_index_before_extension() {
        assert_eq!(suggest_rename("a.txt", 1), "a (1).txt");
        assert_eq!(suggest_rename("a", 1), "a (1)");
        assert_eq!(suggest_rename("a.tar.gz", 7), "a.tar (7).gz");
    }

    #[test]
    fn leading_dot_is_not_an_extension() {
        assert_eq!(suggest_rename(".bashrc", 2), ".bashrc (2)");
        assert_eq!(suggest_rename("", 3), " (3)");
    }
}
