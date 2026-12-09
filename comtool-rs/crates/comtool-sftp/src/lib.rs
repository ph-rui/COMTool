//! SFTP 文件浏览器的领域逻辑：路径、权限位、条目、冲突命名、文件分类、
//! 本地缓存路径、`/etc/passwd` 解析、文件系统抽象、本地/内存实现与
//! 上传下载引擎。
//!
//! 本 crate 不依赖 UI；对应 C# 的 `COMTool.Sftp` 程序集。协议访问
//! （russh-sftp）在 `comtool-conn` 中实现。

pub mod cache;
pub mod classifier;
pub mod conflict;
pub mod engine;
pub mod entry;
pub mod fs;
pub mod local;
pub mod memory;
pub mod passwd;
pub mod path;
pub mod permission;

pub use classifier::{FileKind, classify};
pub use conflict::{ConflictAction, ConflictContext, ConflictDecision, suggest_rename};
pub use engine::{
    ConflictResolver, Direction, ProgressSink, Stage, TransferEngine, TransferFailure,
    TransferOptions, TransferOutcome, TransferProgress, TransferRequest,
};
pub use entry::Entry;
pub use fs::{FileSystem, FsError, FsResult};
pub use local::LocalFileSystem;
pub use memory::MemoryFileSystem;
pub use passwd::{parse_group, parse_passwd};
pub use path::{combine, file_name, is_root, normalize, parent};
pub use permission::Permission;
