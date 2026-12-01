//! 传输引擎与本地文件系统共用的文件系统抽象（对齐 C#
//! `IFileSystem` / `ISftpFileSystem` / `ILocalFileSystem`）。

use tokio::io::{AsyncRead, AsyncWrite};

use crate::entry::Entry;

/// 文件系统操作失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsError {
    /// 路径不存在。
    NotFound(String),
    /// 权限不足。
    PermissionDenied(String),
    /// 其他错误，保留原始描述。
    Other(String),
}

impl FsError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, FsError::NotFound(_))
    }

    pub fn message(&self) -> &str {
        match self {
            FsError::NotFound(message)
            | FsError::PermissionDenied(message)
            | FsError::Other(message) => message,
        }
    }
}

impl std::fmt::Display for FsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for FsError {}

pub type FsResult<T> = Result<T, FsError>;

/// 浏览器两侧共用的操作。
///
/// 远端与本地实现同一套接口，传输引擎才能用同一段代码遍历两侧。
#[async_trait::async_trait]
pub trait FileSystem: Send + Sync {
    /// 浏览器起始目录。
    fn home_directory(&self) -> String;

    async fn list(&self, path: &str) -> FsResult<Vec<Entry>>;

    async fn open_read(&self, path: &str) -> FsResult<Box<dyn AsyncRead + Unpin + Send>>;

    /// 打开用于写入；已存在时截断。
    async fn open_write(&self, path: &str) -> FsResult<Box<dyn AsyncWrite + Unpin + Send>>;

    async fn create_dir(&self, path: &str) -> FsResult<()>;

    async fn rename(&self, from: &str, to: &str) -> FsResult<()>;

    async fn delete_file(&self, path: &str) -> FsResult<()>;

    async fn delete_dir(&self, path: &str, recursive: bool) -> FsResult<()>;

    /// 应用 POSIX 模式，例如 0644 写作 420。
    async fn set_permissions(&self, path: &str, mode: u32) -> FsResult<()>;

    async fn exists(&self, path: &str) -> FsResult<bool>;
}
