//! 目录列表中的一行（对齐 C# `SftpEntry`）。

use crate::permission::Permission;

/// 一条远端或本地条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// 不含路径的名称。
    pub name: String,
    /// 完整路径。
    pub path: String,
    /// 是否为目录。
    pub is_dir: bool,
    /// 是否为符号链接。
    pub is_symlink: bool,
    /// 字节数；目录为 0。
    pub size: u64,
    /// 最后修改时间（Unix 秒，UTC）；服务端未提供时为 `None`。
    pub modified: Option<i64>,
    /// 九个权限位。
    pub permission: Permission,
    /// 属主名称；无法解析时保留数字或空串。
    pub owner: String,
    /// 属组名称；无法解析时保留数字或空串。
    pub group: String,
}

impl Entry {
    /// 目录或符号链接在列表里都排在前一组（对齐 C# 排序分组）。
    pub fn is_dir_like(&self) -> bool {
        self.is_dir || self.is_symlink
    }
}
