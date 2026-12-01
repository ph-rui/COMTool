//! 上传/下载传输引擎（对齐 C# `SftpTransferEngine`）。
//!
//! 两阶段：扫描（收集文件、待建目录、跳过项）→ 复制（逐文件、冲突询问、
//! 进度、取消后删除半成品）。缓冲区 64 KiB。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::conflict::{
    ConflictAction, ConflictContext, ConflictDecision, suggest_rename,
};
use crate::fs::FileSystem;

const BUFFER_SIZE: usize = 64 * 1024;
const MAX_RENAME_SUGGESTIONS: usize = 1000;

/// 传输方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

/// 传输所处阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Scanning,
    Transferring,
    Completed,
    Cancelled,
    Failed,
}

/// 传输选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferOptions {
    /// 跟随符号链接；否则链接直接记为跳过。
    pub follow_symlinks: bool,
    /// 目录最大层数。
    pub max_depth: usize,
    /// 单个请求最多传输的文件数。
    pub max_files: usize,
    /// 限速（KB/s，仅测试与截图用）；`None` 表示不限速。
    pub throttle_kbps: Option<u32>,
}

impl Default for TransferOptions {
    fn default() -> Self {
        Self {
            follow_symlinks: true,
            max_depth: 16,
            max_files: 100_000,
            throttle_kbps: None,
        }
    }
}

/// 一次传输请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferRequest {
    pub direction: Direction,
    pub sources: Vec<String>,
    pub target_dir: String,
}

impl TransferRequest {
    pub fn new(
        direction: Direction,
        sources: impl IntoIterator<Item = impl Into<String>>,
        target_dir: impl Into<String>,
    ) -> Self {
        Self {
            direction,
            sources: sources.into_iter().map(Into::into).collect(),
            target_dir: target_dir.into(),
        }
    }
}

/// 一次进度报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProgress {
    pub stage: Stage,
    pub file_name: String,
    pub completed_files: usize,
    pub total_files: usize,
    pub completed_bytes: u64,
    pub total_bytes: u64,
}

/// 一个失败的文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferFailure {
    pub path: String,
    pub reason: String,
}

/// 一次传输的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferOutcome {
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub bytes_transferred: u64,
    pub failures: Vec<TransferFailure>,
    pub skipped_paths: Vec<String>,
}

/// 目标已存在时询问用户。
#[async_trait::async_trait]
pub trait ConflictResolver: Send + Sync {
    async fn resolve(&self, context: &ConflictContext) -> ConflictDecision;
}

/// 进度回调类型。
pub type ProgressSink<'a> = &'a (dyn Fn(TransferProgress) + Sync);

struct TransferItem {
    source_path: String,
    target_path: String,
    file_name: String,
    size: u64,
}

#[derive(Default)]
struct ScanResult {
    files: Vec<TransferItem>,
    directories: Vec<String>,
    skipped_paths: Vec<String>,
    directory_failures: Vec<TransferFailure>,
}

/// 扫描被取消。
struct Cancelled;

enum CopyError {
    Cancelled,
    Failed(String),
}

/// 上传/下载引擎；远端与本地各自实现 [`FileSystem`]。
pub struct TransferEngine<'a> {
    remote: &'a dyn FileSystem,
    local: &'a dyn FileSystem,
}

impl<'a> TransferEngine<'a> {
    pub fn new(remote: &'a dyn FileSystem, local: &'a dyn FileSystem) -> Self {
        Self { remote, local }
    }

    pub async fn run(
        &self,
        request: &TransferRequest,
        options: &TransferOptions,
        resolver: &dyn ConflictResolver,
        progress: ProgressSink<'_>,
        cancel: &AtomicBool,
    ) -> TransferOutcome {
        let (source, target): (&dyn FileSystem, &dyn FileSystem) = match request.direction {
            Direction::Upload => (self.local, self.remote),
            Direction::Download => (self.remote, self.local),
        };

        let mut scan = ScanResult::default();
        let mut failures = Vec::new();
        let mut succeeded = 0usize;
        let mut completed_bytes = 0u64;
        let mut total_files = 0usize;
        let mut total_bytes = 0u64;
        let mut cancelled = false;

        let mut scanned = false;
        if !is_cancelled(cancel) {
            match Self::scan(
                &request.sources,
                &request.target_dir,
                options,
                source,
                &mut scan,
                progress,
                cancel,
            )
            .await
            {
                Ok(()) => scanned = true,
                Err(Cancelled) => cancelled = true,
            }
        } else {
            cancelled = true;
        }

        if scanned {
            let files = std::mem::take(&mut scan.files);
            failures.append(&mut scan.directory_failures);
            total_files = files.len();
            total_bytes = files.iter().map(|file| file.size).sum();

            match Self::create_directories(target, &scan.directories, cancel).await {
                Err(Cancelled) => cancelled = true,
                Ok(()) => {
                    for file in &files {
                        if is_cancelled(cancel) {
                            cancelled = true;
                            break;
                        }

                        let mut target_path = file.target_path.clone();
                        match target.exists(&target_path).await {
                            Err(error) => {
                                failures.push(TransferFailure {
                                    path: file.source_path.clone(),
                                    reason: error.to_string(),
                                });
                                continue;
                            }
                            Ok(false) => {}
                            Ok(true) => {
                                let decision = Self::resolve_conflict(
                                    target,
                                    resolver,
                                    file,
                                    &mut scan.skipped_paths,
                                    cancel,
                                )
                                .await;

                                match decision.action {
                                    ConflictAction::Skip => continue,
                                    ConflictAction::Cancel => {
                                        cancelled = true;
                                        break;
                                    }
                                    ConflictAction::Rename => {
                                        let name = decision
                                            .new_name
                                            .as_deref()
                                            .unwrap_or(&file.file_name);
                                        target_path = combine_target(parent_of(&target_path), name);
                                    }
                                    ConflictAction::Overwrite => {}
                                }
                            }
                        }

                        match Self::copy_file(
                            source,
                            target,
                            file,
                            &target_path,
                            succeeded,
                            total_files,
                            total_bytes,
                            completed_bytes,
                            options.throttle_kbps,
                            progress,
                            cancel,
                        )
                        .await
                        {
                            Ok(copied) => {
                                completed_bytes += copied;
                                succeeded += 1;
                            }
                            Err(CopyError::Cancelled) => {
                                // 半成品删除，避免下次看到残缺目标。
                                try_delete(target, &target_path).await;
                                cancelled = true;
                                break;
                            }
                            Err(CopyError::Failed(reason)) => {
                                failures.push(TransferFailure {
                                    path: file.source_path.clone(),
                                    reason,
                                });
                            }
                        }
                    }
                }
            }
        }

        let stage = if cancelled {
            Stage::Cancelled
        } else if !failures.is_empty() {
            Stage::Failed
        } else {
            Stage::Completed
        };
        progress(TransferProgress {
            stage,
            file_name: String::new(),
            completed_files: succeeded,
            total_files,
            completed_bytes,
            total_bytes,
        });

        TransferOutcome {
            succeeded,
            skipped: scan.skipped_paths.len(),
            failed: failures.len(),
            cancelled,
            bytes_transferred: completed_bytes,
            failures,
            skipped_paths: scan.skipped_paths,
        }
    }

    async fn scan(
        sources: &[String],
        target_dir: &str,
        options: &TransferOptions,
        source: &dyn FileSystem,
        scan: &mut ScanResult,
        progress: ProgressSink<'_>,
        cancel: &AtomicBool,
    ) -> Result<(), Cancelled> {
        progress(TransferProgress {
            stage: Stage::Scanning,
            file_name: String::new(),
            completed_files: 0,
            total_files: 0,
            completed_bytes: 0,
            total_bytes: 0,
        });

        for source_path in sources {
            check_cancel(cancel)?;

            let name = file_name_of(source_path);
            if name.is_empty() {
                continue;
            }
            let target_path = combine_target(target_dir, name);

            if !options.follow_symlinks && is_symlink_of(source, source_path).await {
                scan.skipped_paths.push(source_path.clone());
                continue;
            }

            if is_directory_of(source, source_path).await {
                scan.directories.push(target_path.clone());
                Self::scan_directory(
                    options,
                    source,
                    source_path,
                    &target_path,
                    1,
                    scan,
                    cancel,
                )
                .await?;
                continue;
            }

            if scan.files.len() >= options.max_files {
                scan.skipped_paths.push(source_path.clone());
                continue;
            }

            let size = size_of(source, source_path).await;
            scan.files.push(TransferItem {
                source_path: source_path.clone(),
                target_path,
                file_name: name.to_string(),
                size,
            });
        }

        let total_bytes: u64 = scan.files.iter().map(|file| file.size).sum();
        progress(TransferProgress {
            stage: Stage::Scanning,
            file_name: String::new(),
            completed_files: scan.files.len(),
            total_files: scan.files.len(),
            completed_bytes: total_bytes,
            total_bytes,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn scan_directory(
        options: &TransferOptions,
        source: &dyn FileSystem,
        start_source: &str,
        start_target: &str,
        start_depth: usize,
        scan: &mut ScanResult,
        cancel: &AtomicBool,
    ) -> Result<(), Cancelled> {
        let mut stack = vec![(start_source.to_string(), start_target.to_string(), start_depth)];

        while let Some((source_dir, target_dir, depth)) = stack.pop() {
            check_cancel(cancel)?;

            let entries = match source.list(&source_dir).await {
                Ok(entries) => entries,
                Err(error) => {
                    // C# 在此处让异常中断整次传输；Rust 版记为目录失败，
                    // 其余分支照常继续。
                    scan.directory_failures.push(TransferFailure {
                        path: source_dir.clone(),
                        reason: error.to_string(),
                    });
                    continue;
                }
            };

            let mut pending = Vec::new();
            for entry in entries {
                check_cancel(cancel)?;

                if is_self_reference(&entry.name) {
                    continue;
                }
                if entry.is_symlink && !options.follow_symlinks {
                    scan.skipped_paths.push(entry.path.clone());
                    continue;
                }

                let child_target = combine_target(&target_dir, &entry.name);
                let is_dir = if entry.is_symlink {
                    // 跟随链接：能列出就是目录，否则按文件处理。
                    is_directory_of(source, &entry.path).await
                } else {
                    entry.is_dir
                };

                if is_dir {
                    if depth + 1 > options.max_depth {
                        Self::collect_skipped(source, &entry.path, options.max_files, scan, cancel)
                            .await?;
                        continue;
                    }
                    scan.directories.push(child_target.clone());
                    pending.push((entry.path, child_target, depth + 1));
                    continue;
                }

                if scan.files.len() >= options.max_files {
                    scan.skipped_paths.push(entry.path);
                    continue;
                }

                scan.files.push(TransferItem {
                    source_path: entry.path,
                    target_path: child_target,
                    file_name: entry.name,
                    size: entry.size,
                });
            }

            // 栈是后进先出，倒序压入以保持同层原顺序。
            for item in pending.into_iter().rev() {
                stack.push(item);
            }
        }
        Ok(())
    }

    /// 不传输的分支：其下所有文件记为跳过。
    async fn collect_skipped(
        source: &dyn FileSystem,
        start: &str,
        max_files: usize,
        scan: &mut ScanResult,
        cancel: &AtomicBool,
    ) -> Result<(), Cancelled> {
        let mut stack = vec![start.to_string()];
        while let Some(directory) = stack.pop() {
            check_cancel(cancel)?;

            let entries = match source.list(&directory).await {
                Ok(entries) => entries,
                Err(_) => continue,
            };

            for entry in entries {
                check_cancel(cancel)?;
                if is_self_reference(&entry.name) {
                    continue;
                }
                if scan.skipped_paths.len() >= max_files {
                    return Ok(());
                }

                let is_dir = if entry.is_symlink {
                    is_directory_of(source, &entry.path).await
                } else {
                    entry.is_dir
                };
                if is_dir {
                    stack.push(entry.path);
                } else {
                    scan.skipped_paths.push(entry.path);
                }
            }
        }
        Ok(())
    }

    async fn create_directories(
        target: &dyn FileSystem,
        directories: &[String],
        cancel: &AtomicBool,
    ) -> Result<(), Cancelled> {
        for directory in directories {
            check_cancel(cancel)?;
            // 已存在的目录直接复用；探测失败时仍尝试创建。
            if matches!(target.exists(directory).await, Ok(true)) {
                continue;
            }
            // 与 C# 不同：建目录失败不中断整次传输，复制阶段会逐文件报错。
            let _ = target.create_dir(directory).await;
        }
        Ok(())
    }

    async fn resolve_conflict(
        target: &dyn FileSystem,
        resolver: &dyn ConflictResolver,
        file: &TransferItem,
        skipped_paths: &mut Vec<String>,
        cancel: &AtomicBool,
    ) -> ConflictDecision {
        let target_entry = find_entry_of(target, &file.target_path).await;
        let suggested = suggest_available_name(target, &file.target_path, cancel).await;

        let context = ConflictContext {
            source_path: file.source_path.clone(),
            target_path: file.target_path.clone(),
            target_size: target_entry.as_ref().map(|entry| entry.size).unwrap_or(0),
            target_modified: target_entry.as_ref().and_then(|entry| entry.modified),
            suggested_rename: suggested.clone(),
        };

        let mut decision = resolver.resolve(&context).await;

        if decision.action == ConflictAction::Skip {
            skipped_paths.push(file.source_path.clone());
        }
        if decision.action == ConflictAction::Rename
            && decision
                .new_name
                .as_deref()
                .unwrap_or("")
                .trim()
                .is_empty()
        {
            decision.new_name = Some(suggested);
        }
        decision
    }

    #[allow(clippy::too_many_arguments)]
    async fn copy_file(
        source: &dyn FileSystem,
        target: &dyn FileSystem,
        file: &TransferItem,
        target_path: &str,
        completed_files: usize,
        total_files: usize,
        total_bytes: u64,
        completed_bytes_before: u64,
        throttle_kbps: Option<u32>,
        progress: ProgressSink<'_>,
        cancel: &AtomicBool,
    ) -> Result<u64, CopyError> {
        let mut input = source
            .open_read(&file.source_path)
            .await
            .map_err(|error| CopyError::Failed(error.to_string()))?;
        let mut output = target
            .open_write(target_path)
            .await
            .map_err(|error| CopyError::Failed(error.to_string()))?;

        let mut buffer = vec![0u8; BUFFER_SIZE];
        let mut copied = 0u64;
        loop {
            let read = input
                .read(&mut buffer)
                .await
                .map_err(|error| CopyError::Failed(error.to_string()))?;
            if read == 0 {
                break;
            }
            output
                .write_all(&buffer[..read])
                .await
                .map_err(|error| CopyError::Failed(error.to_string()))?;
            copied += read as u64;

            progress(TransferProgress {
                stage: Stage::Transferring,
                file_name: file.file_name.clone(),
                completed_files,
                total_files,
                completed_bytes: completed_bytes_before + copied,
                total_bytes,
            });

            if let Some(kbps) = throttle_kbps
                && kbps > 0
            {
                let seconds = read as f64 / (kbps as f64 * 1024.0);
                if seconds > 0.0 {
                    tokio::time::sleep(Duration::from_secs_f64(seconds)).await;
                }
            }

            check_cancel(cancel)?;
        }

        output
            .flush()
            .await
            .map_err(|error| CopyError::Failed(error.to_string()))?;
        Ok(copied)
    }
}

impl From<Cancelled> for CopyError {
    fn from(_: Cancelled) -> Self {
        CopyError::Cancelled
    }
}

fn is_cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed)
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), Cancelled> {
    if is_cancelled(cancel) {
        Err(Cancelled)
    } else {
        Ok(())
    }
}

fn is_self_reference(name: &str) -> bool {
    name == "." || name == ".."
}

/// 路径最后一段；同时接受 `/` 与 `\`。
fn file_name_of(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(index) => &path[index + 1..],
        None => path,
    }
}

fn parent_of(path: &str) -> &str {
    let Some(index) = path.rfind(['/', '\\']) else {
        return "";
    };
    if index == 0 {
        return &path[..1];
    }
    if path.as_bytes()[index - 1] == b':' {
        return &path[..index + 1];
    }
    &path[..index]
}

fn combine_target(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        return name.to_string();
    }
    let separator = if directory.contains('\\') && !directory.contains('/') {
        '\\'
    } else {
        '/'
    };
    let trimmed = directory.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        format!("{separator}{name}")
    } else {
        format!("{trimmed}{separator}{name}")
    }
}

async fn is_directory_of(file_system: &dyn FileSystem, path: &str) -> bool {
    // 与 C# 一致：能列出即目录；不存在或其他错误一律按文件处理。
    file_system.list(path).await.is_ok()
}

async fn is_symlink_of(file_system: &dyn FileSystem, path: &str) -> bool {
    find_entry_of(file_system, path)
        .await
        .map(|entry| entry.is_symlink)
        .unwrap_or(false)
}

async fn size_of(file_system: &dyn FileSystem, path: &str) -> u64 {
    match find_entry_of(file_system, path).await {
        Some(entry) if !entry.is_dir => entry.size,
        _ => 0,
    }
}

async fn find_entry_of(
    file_system: &dyn FileSystem,
    path: &str,
) -> Option<crate::entry::Entry> {
    let parent = parent_of(path);
    if parent.is_empty() {
        return None;
    }
    let entries = file_system.list(parent).await.ok()?;
    entries.into_iter().find(|entry| entry.path == path)
}

async fn suggest_available_name(
    target: &dyn FileSystem,
    target_path: &str,
    cancel: &AtomicBool,
) -> String {
    let name = file_name_of(target_path);
    let directory = parent_of(target_path);

    for index in 1..=MAX_RENAME_SUGGESTIONS {
        if is_cancelled(cancel) {
            break;
        }
        let candidate = suggest_rename(name, index);
        let candidate_path = combine_target(directory, &candidate);
        if !target.exists(&candidate_path).await.unwrap_or(false) {
            return candidate;
        }
    }

    suggest_rename(name, MAX_RENAME_SUGGESTIONS)
}

async fn try_delete(target: &dyn FileSystem, path: &str) {
    let _ = target.delete_file(path).await;
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use crate::conflict::ConflictDecision;
    use crate::memory::MemoryFileSystem;

    struct ScriptedResolver {
        decisions: Mutex<VecDeque<ConflictDecision>>,
        contexts: Mutex<Vec<ConflictContext>>,
    }

    impl ScriptedResolver {
        fn new(decisions: Vec<ConflictDecision>) -> Self {
            Self {
                decisions: Mutex::new(decisions.into()),
                contexts: Mutex::new(Vec::new()),
            }
        }

        fn one(decision: ConflictDecision) -> Self {
            Self::new(vec![decision])
        }

        fn last_context(&self) -> ConflictContext {
            self.contexts.lock().unwrap().last().cloned().unwrap()
        }
    }

    #[async_trait::async_trait]
    impl ConflictResolver for ScriptedResolver {
        async fn resolve(&self, context: &ConflictContext) -> ConflictDecision {
            self.contexts.lock().unwrap().push(context.clone());
            self.decisions
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(ConflictDecision::new(ConflictAction::Skip))
        }
    }

    type Log = Arc<Mutex<Vec<TransferProgress>>>;

    fn progress_log() -> Log {
        Arc::new(Mutex::new(Vec::new()))
    }

    async fn upload(
        local: &MemoryFileSystem,
        remote: &MemoryFileSystem,
        sources: &[&str],
        target: &str,
        options: &TransferOptions,
        resolver: &ScriptedResolver,
        cancel: &AtomicBool,
    ) -> TransferOutcome {
        // 目标目录由面板保证存在，引擎只创建扫描出的子目录（对齐 C#）。
        remote.add_dir(target);
        let logs = progress_log();
        let sink = {
            let logs = Arc::clone(&logs);
            move |progress: TransferProgress| logs.lock().unwrap().push(progress)
        };
        let request = TransferRequest::new(Direction::Upload, sources.to_vec(), target);
        let engine = TransferEngine::new(remote, local);
        engine.run(&request, options, resolver, &sink, cancel).await
    }

    #[tokio::test]
    async fn upload_single_file_reports_completion() {
        let local = MemoryFileSystem::with_files(&[("/local/a.txt", b"hello")]);
        let remote = MemoryFileSystem::new();
        let resolver = ScriptedResolver::new(Vec::new());

        let outcome = upload(
            &local,
            &remote,
            &["/local/a.txt"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(outcome.skipped, 0);
        assert_eq!(outcome.failed, 0);
        assert!(!outcome.cancelled);
        assert_eq!(outcome.bytes_transferred, 5);
        assert_eq!(remote.snapshot()["/home/u/a.txt"], b"hello");
    }

    #[tokio::test]
    async fn upload_directory_keeps_structure() {
        let local = MemoryFileSystem::with_files(&[
            ("/local/d/x.txt", b"x"),
            ("/local/d/s/y.txt", b"y"),
        ]);
        let remote = MemoryFileSystem::new();
        let resolver = ScriptedResolver::new(Vec::new());

        let outcome = upload(
            &local,
            &remote,
            &["/local/d"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 2);
        let snapshot = remote.snapshot();
        assert_eq!(snapshot["/home/u/d/x.txt"], b"x");
        assert_eq!(snapshot["/home/u/d/s/y.txt"], b"y");
    }

    #[tokio::test]
    async fn symlinks_are_skipped_without_following() {
        let local = MemoryFileSystem::with_files(&[("/local/real.txt", b"data")]);
        local.add_symlink("/local/link.txt", "/local/real.txt", false);
        let remote = MemoryFileSystem::new();
        let resolver = ScriptedResolver::new(Vec::new());
        let options = TransferOptions {
            follow_symlinks: false,
            ..TransferOptions::default()
        };

        let outcome = upload(
            &local,
            &remote,
            &["/local/real.txt", "/local/link.txt"],
            "/home/u",
            &options,
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(outcome.skipped, 1);
        assert_eq!(outcome.skipped_paths, vec!["/local/link.txt"]);
        assert!(!remote.snapshot().contains_key("/home/u/link.txt"));
    }

    #[tokio::test]
    async fn conflict_skip_keeps_existing_target() {
        let local = MemoryFileSystem::with_files(&[("/local/a.txt", b"new")]);
        let remote = MemoryFileSystem::with_files(&[("/home/u/a.txt", b"old")]);
        let resolver = ScriptedResolver::one(ConflictDecision::new(ConflictAction::Skip));

        let outcome = upload(
            &local,
            &remote,
            &["/local/a.txt"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 0);
        assert_eq!(outcome.skipped, 1);
        assert!(outcome.skipped_paths.contains(&"/local/a.txt".to_string()));
        assert_eq!(remote.snapshot()["/home/u/a.txt"], b"old");
    }

    #[tokio::test]
    async fn conflict_rename_uses_suggested_name() {
        let local = MemoryFileSystem::with_files(&[("/local/a.txt", b"new")]);
        let remote = MemoryFileSystem::with_files(&[("/home/u/a.txt", b"old")]);
        let resolver = ScriptedResolver::one(ConflictDecision::new(ConflictAction::Rename));

        let outcome = upload(
            &local,
            &remote,
            &["/local/a.txt"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(remote.snapshot()["/home/u/a.txt"], b"old");
        assert_eq!(remote.snapshot()["/home/u/a (1).txt"], b"new");
        assert_eq!(resolver.last_context().suggested_rename, "a (1).txt");
    }

    #[tokio::test]
    async fn conflict_rename_honours_explicit_name() {
        let local = MemoryFileSystem::with_files(&[("/local/a.txt", b"new")]);
        let remote = MemoryFileSystem::with_files(&[("/home/u/a.txt", b"old")]);
        let resolver =
            ScriptedResolver::one(ConflictDecision::rename("renamed.txt"));

        let outcome = upload(
            &local,
            &remote,
            &["/local/a.txt"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(remote.snapshot()["/home/u/renamed.txt"], b"new");
    }

    #[tokio::test]
    async fn conflict_overwrite_replaces_target() {
        let local = MemoryFileSystem::with_files(&[("/local/a.txt", b"new")]);
        let remote = MemoryFileSystem::with_files(&[("/home/u/a.txt", b"old")]);
        let resolver = ScriptedResolver::one(ConflictDecision::new(ConflictAction::Overwrite));

        let outcome = upload(
            &local,
            &remote,
            &["/local/a.txt"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(remote.snapshot()["/home/u/a.txt"], b"new");
    }

    #[tokio::test]
    async fn conflict_context_reports_target_size() {
        let local = MemoryFileSystem::with_files(&[("/local/a.txt", b"new")]);
        let remote = MemoryFileSystem::with_files(&[("/home/u/a.txt", b"0123456789")]);
        let resolver = ScriptedResolver::one(ConflictDecision::new(ConflictAction::Skip));

        let _ = upload(
            &local,
            &remote,
            &["/local/a.txt"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        let context = resolver.last_context();
        assert_eq!(context.target_size, 10);
        assert_eq!(context.target_path, "/home/u/a.txt");
        assert!(context.target_modified.is_some());
    }

    #[tokio::test]
    async fn conflict_cancel_stops_remaining_files() {
        let local = MemoryFileSystem::with_files(&[
            ("/local/a.txt", b"a"),
            ("/local/b.txt", b"b"),
        ]);
        let remote = MemoryFileSystem::with_files(&[("/home/u/a.txt", b"old")]);
        let resolver = ScriptedResolver::one(ConflictDecision::new(ConflictAction::Cancel));

        let outcome = upload(
            &local,
            &remote,
            &["/local/a.txt", "/local/b.txt"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert!(outcome.cancelled);
        assert_eq!(outcome.succeeded, 0);
        assert!(!remote.snapshot().contains_key("/home/u/b.txt"));
        assert_eq!(remote.snapshot()["/home/u/a.txt"], b"old");
    }

    #[tokio::test]
    async fn cancel_mid_copy_removes_partial_target() {
        let big = vec![7u8; 1024 * 1024];
        let local = MemoryFileSystem::with_files(&[("/local/big.bin", &big)]);
        let remote = MemoryFileSystem::new();
        remote.add_dir("/home/u");
        let resolver = ScriptedResolver::new(Vec::new());
        let cancel = AtomicBool::new(false);

        let logs = progress_log();
        let sink = {
            let logs = Arc::clone(&logs);
            let cancel = &cancel;
            move |progress: TransferProgress| {
                logs.lock().unwrap().push(progress.clone());
                if progress.stage == Stage::Transferring {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        };
        let request = TransferRequest::new(Direction::Upload, ["/local/big.bin"], "/home/u");
        let engine = TransferEngine::new(&remote, &local);
        let outcome = engine
            .run(&request, &TransferOptions::default(), &resolver, &sink, &cancel)
            .await;

        assert!(outcome.cancelled);
        assert_eq!(outcome.succeeded, 0);
        assert!(!remote.snapshot().contains_key("/home/u/big.bin"));
        assert_eq!(
            logs.lock().unwrap().last().unwrap().stage,
            Stage::Cancelled
        );
    }

    #[tokio::test]
    async fn empty_file_transfers_with_zero_bytes() {
        let local = MemoryFileSystem::with_files(&[("/local/empty.txt", b"")]);
        let remote = MemoryFileSystem::new();
        let resolver = ScriptedResolver::new(Vec::new());

        let outcome = upload(
            &local,
            &remote,
            &["/local/empty.txt"],
            "/home/u",
            &TransferOptions::default(),
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(outcome.bytes_transferred, 0);
        assert_eq!(remote.snapshot()["/home/u/empty.txt"], b"");
    }

    #[tokio::test]
    async fn max_files_moves_extra_sources_to_skipped() {
        let local = MemoryFileSystem::with_files(&[
            ("/local/a.txt", b"a"),
            ("/local/b.txt", b"b"),
        ]);
        let remote = MemoryFileSystem::new();
        let resolver = ScriptedResolver::new(Vec::new());
        let options = TransferOptions {
            max_files: 1,
            ..TransferOptions::default()
        };

        let outcome = upload(
            &local,
            &remote,
            &["/local/a.txt", "/local/b.txt"],
            "/home/u",
            &options,
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(outcome.skipped, 1);
        assert_eq!(outcome.skipped_paths, vec!["/local/b.txt"]);
    }

    #[tokio::test]
    async fn max_depth_skips_deep_files() {
        let local = MemoryFileSystem::with_files(&[
            ("/local/d/x.txt", b"x"),
            ("/local/d/s/y.txt", b"y"),
        ]);
        let remote = MemoryFileSystem::new();
        let resolver = ScriptedResolver::new(Vec::new());
        let options = TransferOptions {
            max_depth: 1,
            ..TransferOptions::default()
        };

        let outcome = upload(
            &local,
            &remote,
            &["/local/d"],
            "/home/u",
            &options,
            &resolver,
            &AtomicBool::new(false),
        )
        .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(outcome.skipped, 1);
        assert_eq!(outcome.skipped_paths, vec!["/local/d/s/y.txt"]);
    }

    #[tokio::test]
    async fn download_copies_remote_file_to_local() {
        let remote = MemoryFileSystem::with_files(&[("/home/u/a.txt", b"payload")]);
        let local = MemoryFileSystem::new();
        local.add_dir("/local/dl");
        let resolver = ScriptedResolver::new(Vec::new());
        let logs = progress_log();
        let sink = {
            let logs = Arc::clone(&logs);
            move |progress: TransferProgress| logs.lock().unwrap().push(progress)
        };
        let request = TransferRequest::new(Direction::Download, ["/home/u/a.txt"], "/local/dl");
        let engine = TransferEngine::new(&remote, &local);

        let outcome = engine
            .run(
                &request,
                &TransferOptions::default(),
                &resolver,
                &sink,
                &AtomicBool::new(false),
            )
            .await;

        assert_eq!(outcome.succeeded, 1);
        assert_eq!(local.snapshot()["/local/dl/a.txt"], b"payload");
        let final_progress = logs.lock().unwrap().last().cloned().unwrap();
        assert_eq!(final_progress.stage, Stage::Completed);
        assert_eq!(final_progress.total_files, 1);
        assert_eq!(final_progress.total_bytes, 7);
    }

    #[tokio::test]
    async fn throttling_slows_the_copy() {
        let data = vec![1u8; 8 * 1024];
        let local = MemoryFileSystem::with_files(&[("/local/a.bin", &data)]);
        let remote = MemoryFileSystem::new();
        let resolver = ScriptedResolver::new(Vec::new());
        let options = TransferOptions {
            throttle_kbps: Some(1024),
            ..TransferOptions::default()
        };

        let started = std::time::Instant::now();
        let outcome = upload(
            &local,
            &remote,
            &["/local/a.bin"],
            "/home/u",
            &options,
            &resolver,
            &AtomicBool::new(false),
        )
        .await;
        let elapsed = started.elapsed();

        assert_eq!(outcome.succeeded, 1);
        assert!(
            elapsed >= std::time::Duration::from_millis(5),
            "8 KiB at 1 MiB/s should take at least 5 ms, took {elapsed:?}"
        );
    }
}
