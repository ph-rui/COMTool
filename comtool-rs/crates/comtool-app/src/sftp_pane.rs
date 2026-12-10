//! SFTP 面板状态机（M2-WP5 T5，对应 C# `SftpPaneViewModel`）。
//!
//! 面板挂在 SSH tab 上：连接经 `comtool-conn::sftp::open_sftp` 独立线程，
//! 本模块只做状态、命令下发与回复轮询（`poll()` 每帧调用），不阻塞 UI。
//! 状态句逐字对齐 C#。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use comtool_conn::sftp::{ConflictUi, SftpHandle, conflict_pair, format_local, open_sftp};
use comtool_core::SshSession;
use comtool_sftp::conflict::{ConflictAction, ConflictContext, ConflictDecision};
use comtool_sftp::engine::{
    Direction, Stage, TransferOptions, TransferOutcome, TransferProgress, TransferRequest,
};
use comtool_sftp::path::{combine, normalize, parent};
use comtool_sftp::{Entry, Permission};

/// 排序列。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortColumn {
    #[default]
    Name,
    Size,
    Modified,
    Permissions,
}

/// 行内输入框模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PromptMode {
    #[default]
    NewFolder,
    NewFile,
    Rename,
    UploadPath,
    DownloadPath,
    OpenWith,
}

#[derive(Debug, Clone, Default)]
pub struct Prompt {
    pub mode: PromptMode,
    pub title: String,
    pub ok_label: String,
    pub cancel_label: String,
    pub text: String,
}

/// 读取文件的用途：内建查看器，或缓存到本地后交给系统程序。
#[derive(Debug, Clone, PartialEq, Default)]
pub enum ReadTarget {
    #[default]
    /// 内建查看器（按扩展名判断图片/文本）。
    Viewer,
    /// 缓存到本地路径；`program` 为要启动的程序（None = 系统默认）。
    Cache(PathBuf, Option<String>),
}

/// 读取完成（供查看器/缓存动作消费）。
#[derive(Debug, Clone)]
pub struct CompletedRead {
    pub name: String,
    pub path: String,
    pub bytes: Vec<u8>,
    pub err: Option<String>,
    pub target: ReadTarget,
}

/// 操作类型（回复时拼状态句用）。
#[derive(Debug, Clone, Default, PartialEq)]
pub enum OpKind {
    #[default]
    None,
    NewFolder(String),
    NewFile(String),
    Rename(String),
    Delete(String),
    Chmod(String),
}

pub struct SftpPane {
    pub session: SshSession,
    /// 该会话是否启用远程监控（SFTP 面板底部通栏开关）。
    pub monitor_enabled: bool,
    pub handle: Option<SftpHandle>,
    status_rx: Option<mpsc::Receiver<Result<String, String>>>,
    /// 远端主目录（连接就绪后确定）。
    pub home: String,
    /// 连接建立中。
    pub connecting: bool,
    /// 最近一次连接/列表失败（显示 Retry）。
    pub has_error: bool,
    /// 状态行文案（逐字对齐 C#）。
    pub status_text: String,
    /// 当前目录（同时是路径输入框内容）。
    pub path_input: String,
    list_rx: Option<mpsc::Receiver<Result<Vec<Entry>, String>>>,
    /// 列表原始结果（未过滤未排序）。
    pub all_entries: Vec<Entry>,
    /// 过滤 + 排序后的可见列表。
    pub entries: Vec<Entry>,
    pub selected: Option<String>,
    pub sort_col: SortColumn,
    pub sort_desc: bool,
    pub show_hidden: bool,
    pub follow_links: bool,
    op_rx: Option<mpsc::Receiver<Result<(), String>>>,
    op_what: OpKind,
    exists_rx: Option<mpsc::Receiver<Result<bool, String>>>,
    exists_for: Option<String>,
    // 传输
    pub transferring: bool,
    pub transfer_dir: Option<Direction>,
    pub transfer_progress: Option<TransferProgress>,
    transfer_rx: Option<mpsc::Receiver<Result<TransferOutcome, String>>>,
    progress_rx: Option<mpsc::Receiver<TransferProgress>>,
    pub conflict_ui: Option<ConflictUi>,
    pub conflict_ctx: Option<ConflictContext>,
    pub conflict_rename: String,
    pub apply_to_all: bool,
    pub never_ask_again: bool,
    session_decision: Option<ConflictDecision>,
    transfer_decision: Option<ConflictDecision>,
    pub cancel_flag: Arc<AtomicBool>,
    // 查看器读取
    read_rx: Option<mpsc::Receiver<Result<Vec<u8>, String>>>,
    read_meta: Option<(String, String, ReadTarget, Option<PathBuf>)>,
    pub completed_reads: Vec<CompletedRead>,
    // 行内输入
    pub prompt: Option<Prompt>,
    /// 最近一次 chmod 操作结果（权限窗口消费后关窗；C# 写回期间标题变化同）。
    pub last_op: Option<(OpKind, bool)>,
    /// 截图钩子：传输开始 N ms 后自动取消（COMTOOL_RS_SFTP_CANCEL_AFTER_MS）。
    cancel_deadline: Option<Instant>,
}

impl SftpPane {
    pub fn new(session: SshSession) -> Self {
        let monitor_enabled = session.monitor;
        Self {
            session,
            monitor_enabled,
            handle: None,
            status_rx: None,
            home: String::new(),
            connecting: false,
            has_error: false,
            status_text: String::new(),
            path_input: String::new(),
            list_rx: None,
            all_entries: Vec::new(),
            entries: Vec::new(),
            selected: None,
            sort_col: SortColumn::Name,
            sort_desc: false,
            show_hidden: false,
            follow_links: true,
            op_rx: None,
            op_what: OpKind::None,
            exists_rx: None,
            exists_for: None,
            transferring: false,
            transfer_dir: None,
            transfer_progress: None,
            transfer_rx: None,
            progress_rx: None,
            conflict_ui: None,
            conflict_ctx: None,
            conflict_rename: String::new(),
            apply_to_all: false,
            never_ask_again: false,
            session_decision: None,
            transfer_decision: None,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            read_rx: None,
            read_meta: None,
            completed_reads: Vec::new(),
            prompt: None,
            last_op: None,
            cancel_deadline: None,
        }
    }

    /// 首次显示时发起连接（幂等；失败后不自动重试，Retry 显式触发）。
    pub fn ensure_loaded(&mut self) {
        if self.handle.is_some() || self.connecting || self.has_error {
            return;
        }
        self.start_connect();
    }

    /// 失败后重试（对应 C# RetryAsync）。
    pub fn retry(&mut self) {
        if self.connecting || self.handle.is_some() {
            return;
        }
        self.has_error = false;
        self.status_text.clear();
        self.start_connect();
    }

    /// SSH 会话重启后重连：只在面板此前已发起过连接时重建句柄，
    /// 保留当前目录、排序与过滤状态（C# 重启后替换 `RemoteFactory`）。
    pub fn reconnect_after_ssh_restart(&mut self) {
        if self.handle.is_none() && !self.connecting && !self.has_error {
            return;
        }
        self.handle = None;
        self.status_rx = None;
        self.connecting = false;
        self.has_error = false;
        self.status_text.clear();
        self.start_connect();
    }

    fn start_connect(&mut self) {
        match open_sftp(&self.session) {
            Ok(open) => {
                self.handle = Some(open.handle);
                self.status_rx = Some(open.status);
                self.connecting = true;
                self.status_text = "SFTP connecting…".to_string();
            }
            Err(e) => {
                self.has_error = true;
                self.status_text = format!("SFTP unavailable: {e}");
            }
        }
    }

    /// 是否还有未返回的请求（连接/列目录/操作/存在性预检/读文件）。
    ///
    /// 在途期间界面排短周期重绘：结果到达的那一帧就能显示，不必等
    /// 空闲心跳（1 s）。传输进度另由 `transferring` 驱动。
    pub fn busy(&self) -> bool {
        self.status_rx.is_some()
            || self.list_rx.is_some()
            || self.op_rx.is_some()
            || self.exists_rx.is_some()
            || self.read_rx.is_some()
    }

    /// 每帧轮询全部回复通道。返回是否需要重绘。
    pub fn poll(&mut self) -> bool {
        let mut dirty = false;

        // 截图钩子：传输 N ms 后自动取消
        if self.transferring
            && let Some(deadline) = self.cancel_deadline
            && Instant::now() >= deadline
        {
            self.cancel_deadline = None;
            self.cancel_transfer();
        }

        // 连接结果
        if self.status_rx.is_some()
            && let Ok(r) = self.status_rx.as_ref().unwrap().try_recv()
        {
            self.status_rx = None;
            match r {
                Ok(home) => {
                    self.home = home.clone();
                    self.connecting = false;
                    self.has_error = false;
                    self.status_text.clear();
                    self.path_input = home.clone();
                    self.request_list(&home);
                }
                Err(e) => {
                    self.connecting = false;
                    self.has_error = true;
                    self.status_text = format!("SFTP unavailable: {e}");
                }
            }
            dirty = true;
        }

        // 列表结果
        if self.list_rx.is_some()
            && let Ok(r) = self.list_rx.as_ref().unwrap().try_recv()
        {
            self.list_rx = None;
            match r {
                Ok(entries) => {
                    self.all_entries = entries;
                    self.apply_entries();
                }
                Err(e) => {
                    self.all_entries.clear();
                    self.apply_entries();
                    self.has_error = true;
                    self.status_text = format!("Listing failed: {e}");
                }
            }
            dirty = true;
        }

        // 新建文件存在性预检（结果未到就保留接收端，下一帧再试）
        let exists = match self.exists_rx.as_ref() {
            Some(rx) => rx.try_recv().ok(),
            None => None,
        };
        if let Some(r) = exists {
            self.exists_rx = None;
            if let Some(name) = self.exists_for.take() {
                match r {
                    Ok(true) => {
                        self.status_text = "The name already exists".to_string();
                    }
                    Ok(false) => {
                        if let Some(h) = self.handle.as_ref() {
                            let target = combine(&self.path_input, &name);
                            self.op_what = OpKind::NewFile(name);
                            self.op_rx = Some(h.create_file(&target));
                        }
                    }
                    Err(e) => {
                        self.status_text = format!("Create file failed: {e}");
                    }
                }
            }
            dirty = true;
        }

        // 操作回复（新建/重命名/删除/chmod；结果未到就保留接收端）
        let op = match self.op_rx.as_ref() {
            Some(rx) => rx.try_recv().ok(),
            None => None,
        };
        if let Some(r) = op {
            self.op_rx = None;
            let what = std::mem::replace(&mut self.op_what, OpKind::None);
            let ok = r.is_ok();
            match r {
                Ok(()) => {
                    self.status_text = match &what {
                        OpKind::NewFolder(n) => format!("Created {n}"),
                        OpKind::NewFile(n) => format!("Created file {n}"),
                        OpKind::Rename(n) => format!("Renamed to {n}"),
                        OpKind::Delete(n) => format!("Deleted {n}"),
                        OpKind::Chmod(m) => format!("Permissions set to {m}"),
                        _ => String::new(),
                    };
                    let cur = self.path_input.clone();
                    self.request_list(&cur);
                }
                Err(e) => {
                    self.status_text = match &what {
                        OpKind::NewFolder(_) => format!("Create failed: {e}"),
                        OpKind::NewFile(_) => format!("Create file failed: {e}"),
                        OpKind::Rename(_) => format!("Rename failed: {e}"),
                        OpKind::Delete(_) => format!("Delete failed: {e}"),
                        OpKind::Chmod(_) => format!("chmod failed: {e}"),
                        _ => e,
                    };
                }
            }
            if matches!(what, OpKind::Chmod(_)) {
                self.last_op = Some((what, ok));
            }
            dirty = true;
        }

        // 传输进度（结束后迟到的报告忽略，C# 同）
        if self.transferring
            && let Some(rx) = self.progress_rx.as_ref()
        {
            let mut last = None;
            while let Ok(p) = rx.try_recv() {
                last = Some(p);
            }
            if let Some(p) = last {
                if matches!(p.stage, Stage::Transferring) {
                    self.status_text = format!("Transferring {}", p.file_name);
                }
                self.transfer_progress = Some(p);
                dirty = true;
            }
        }

        // 传输结果（结果未到就保留接收端：大文件下一帧未必已结束，
        // 提前 take 会让完成事件永久丢失，界面停在「传输中」）
        let outcome = match self.transfer_rx.as_ref() {
            Some(rx) => rx.try_recv().ok(),
            None => None,
        };
        if let Some(r) = outcome {
            self.transfer_rx = None;
            self.transferring = false;
            self.transfer_decision = None;
            self.conflict_ctx = None;
            self.apply_to_all = false;
            self.never_ask_again = false;
            self.cancel_deadline = None;
            let dir = self.transfer_dir.take();
            match r {
                Ok(outcome) => {
                    self.status_text = dir.map(|d| summary(d, &outcome)).unwrap_or_default();
                    if !outcome.cancelled {
                        self.transfer_progress = None;
                    }
                }
                Err(e) => {
                    self.status_text = format!("Transfer failed: {e}");
                }
            }
            let cur = self.path_input.clone();
            self.request_list(&cur);
            dirty = true;
        }

        // 冲突请求：有自动决定则直接应答，否则挂起等 UI
        let mut incoming = Vec::new();
        if let Some(ui) = self.conflict_ui.as_ref() {
            while let Ok(ctx) = ui.requests.try_recv() {
                incoming.push(ctx);
            }
        }
        for ctx in incoming {
            let auto = self
                .session_decision
                .clone()
                .or_else(|| self.transfer_decision.clone());
            if let Some(d) = auto {
                if let Some(ui) = self.conflict_ui.as_ref() {
                    ui.answer(d);
                }
            } else {
                self.conflict_rename = ctx.suggested_rename.clone();
                // C# 只在冲突面板里显示这条消息，状态行继续显示传输状态
                // （Progress 的 Transferring 报告），不重复。
                self.conflict_ctx = Some(ctx);
            }
            dirty = true;
        }

        // 查看器读取结果（结果未到就保留接收端，读取大图可能要跨帧）
        let read = match self.read_rx.as_ref() {
            Some(rx) => rx.try_recv().ok(),
            None => None,
        };
        if let Some(r) = read {
            self.read_rx = None;
            let (name, path, target, _cache) = self.read_meta.take().unwrap_or_default();
            match r {
                Ok(bytes) => {
                    self.completed_reads.push(CompletedRead {
                        name,
                        path,
                        bytes,
                        err: None,
                        target,
                    });
                }
                Err(e) => {
                    self.status_text = format!("Read failed: {e}");
                    self.completed_reads.push(CompletedRead {
                        name,
                        path,
                        bytes: Vec::new(),
                        err: Some(e),
                        target,
                    });
                }
            }
            dirty = true;
        }

        dirty
    }

    // ── 导航 ────────────────────────────────────────────────

    pub fn is_ready(&self) -> bool {
        self.handle.is_some() && !self.connecting
    }

    fn request_list(&mut self, path: &str) {
        if let Some(h) = self.handle.as_ref() {
            self.list_rx = Some(h.list(path));
        }
    }

    pub fn navigate(&mut self, path: &str) {
        self.path_input = normalize(path);
        let cur = self.path_input.clone();
        self.request_list(&cur);
    }

    /// 进入条目（目录/链接）；链接指向文件时列表会失败并显示 Listing failed（C# 同）。
    pub fn enter(&mut self, path: &str) {
        self.navigate(path);
    }

    pub fn up(&mut self) {
        let p = parent(&self.path_input);
        if p != self.path_input {
            self.navigate(&p);
        } else {
            let cur = self.path_input.clone();
            self.request_list(&cur);
        }
    }

    pub fn go_home(&mut self) {
        if !self.home.is_empty() {
            let h = self.home.clone();
            self.navigate(&h);
        }
    }

    pub fn refresh(&mut self) {
        let cur = self.path_input.clone();
        self.request_list(&cur);
    }

    // ── 过滤与排序（对齐 C# ApplyEntries / CompareEntries）────────

    pub fn set_sort(&mut self, col: SortColumn) {
        if self.sort_col == col {
            self.sort_desc = !self.sort_desc;
        } else {
            self.sort_col = col;
            self.sort_desc = false;
        }
        self.apply_entries();
    }

    pub fn apply_entries(&mut self) {
        let col = self.sort_col;
        let desc = self.sort_desc;
        let mut v: Vec<&Entry> = self
            .all_entries
            .iter()
            .filter(|e| self.show_hidden || !e.name.starts_with('.'))
            .collect();
        v.sort_by(|a, b| {
            // 目录与符号链接一组在前，文件在后；组序不随升降序反转（C# 同）。
            let ga = if a.is_dir || a.is_symlink { 0 } else { 1 };
            let gb = if b.is_dir || b.is_symlink { 0 } else { 1 };
            if ga != gb {
                return ga.cmp(&gb);
            }
            let ord = match col {
                SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortColumn::Size => a.size.cmp(&b.size),
                SortColumn::Modified => a.modified.unwrap_or(0).cmp(&b.modified.unwrap_or(0)),
                SortColumn::Permissions => a
                    .permission
                    .to_octal_text()
                    .cmp(&b.permission.to_octal_text()),
            };
            if desc { ord.reverse() } else { ord }
        });
        let sel = self.selected.clone();
        self.entries = v.into_iter().cloned().collect();
        if let Some(s) = sel {
            self.selected = if self.entries.iter().any(|e| e.path == s) {
                Some(s)
            } else {
                None
            };
        }
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        self.selected
            .as_ref()
            .and_then(|s| self.entries.iter().find(|e| &e.path == s))
    }

    pub fn set_selected(&mut self, path: Option<String>) {
        self.selected = path.and_then(|p| {
            self.entries
                .iter()
                .find(|e| e.path == p)
                .map(|e| e.path.clone())
        });
    }

    // ── 条目操作 ────────────────────────────────────────────────

    pub fn new_folder(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let Some(h) = self.handle.as_ref() else {
            self.status_text = "SFTP not connected".into();
            return;
        };
        let target = combine(&self.path_input, name);
        self.op_what = OpKind::NewFolder(name.to_string());
        self.op_rx = Some(h.create_dir(&target));
    }

    pub fn new_file(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if self.transferring {
            self.status_text = "A transfer is running, please wait".into();
            return;
        }
        let Some(h) = self.handle.as_ref() else {
            self.status_text = "SFTP not connected".into();
            return;
        };
        let target = combine(&self.path_input, name);
        self.exists_for = Some(name.to_string());
        self.exists_rx = Some(h.exists(&target));
    }

    pub fn rename_selected(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        let Some(h) = self.handle.as_ref() else {
            self.status_text = "SFTP not connected".into();
            return;
        };
        let target = combine(&self.path_input, name);
        if target == entry.path {
            return;
        }
        self.selected = None;
        self.op_what = OpKind::Rename(name.to_string());
        self.op_rx = Some(h.rename(&entry.path, &target));
    }

    pub fn delete_selected(&mut self) {
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        let Some(h) = self.handle.as_ref() else {
            self.status_text = "SFTP not connected".into();
            return;
        };
        self.selected = None;
        self.op_what = OpKind::Delete(entry.name.clone());
        self.op_rx = Some(h.delete(&entry));
    }

    pub fn chmod_selected(&mut self, mode: u32) {
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        let Some(h) = self.handle.as_ref() else {
            self.status_text = "SFTP not connected".into();
            return;
        };
        self.op_what = OpKind::Chmod(Permission::from_octal(mode).to_octal_text());
        self.op_rx = Some(h.chmod(&entry.path, mode));
    }

    // ── 传输 ────────────────────────────────────────────────

    pub fn start_transfer(
        &mut self,
        direction: Direction,
        sources: Vec<String>,
        target: String,
    ) -> bool {
        if sources.is_empty() {
            return false;
        }
        if self.transferring {
            self.status_text = "A transfer is running, please wait".into();
            return false;
        }
        let Some(h) = self.handle.as_ref() else {
            self.status_text = "SFTP not connected".into();
            return false;
        };
        let (worker, ui) = conflict_pair();
        self.conflict_ui = Some(ui);
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.transfer_decision = None;
        let (ptx, prx) = mpsc::channel();
        self.progress_rx = Some(prx);
        let mut options = TransferOptions {
            follow_symlinks: self.follow_links,
            ..Default::default()
        };
        // 截图/验收钩子：限速与定时取消（生产环境不设，行为不变）。
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_THROTTLE_KBPS")
            && let Ok(n) = v.trim().parse::<u32>()
        {
            options.throttle_kbps = Some(n);
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_CANCEL_AFTER_MS")
            && let Ok(ms) = v.trim().parse::<u64>()
        {
            self.cancel_deadline = Some(Instant::now() + Duration::from_millis(ms));
        }
        let request = TransferRequest::new(direction, sources, target);
        self.transfer_rx =
            Some(h.transfer(request, options, ptx, worker, Arc::clone(&self.cancel_flag)));
        self.transferring = true;
        self.transfer_dir = Some(direction);
        self.transfer_progress = Some(TransferProgress {
            stage: Stage::Scanning,
            file_name: String::new(),
            completed_files: 0,
            total_files: 0,
            completed_bytes: 0,
            total_bytes: 0,
        });
        true
    }

    pub fn cancel_transfer(&mut self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    /// UI 冲突面板作答（Rename 用 `conflict_rename` 文本；空文本由引擎回退建议名）。
    pub fn answer_conflict(&mut self, action: ConflictAction) {
        let Some(ctx) = self.conflict_ctx.take() else {
            return;
        };
        let new_name = (action == ConflictAction::Rename).then(|| self.conflict_rename.clone());
        let decision = ConflictDecision {
            action,
            new_name: if new_name.as_deref().is_some_and(|s| s.trim().is_empty()) {
                Some(ctx.suggested_rename.clone())
            } else {
                new_name
            },
        };
        if action != ConflictAction::Cancel {
            if self.never_ask_again {
                self.session_decision = Some(decision.clone());
            } else if self.apply_to_all {
                self.transfer_decision = Some(decision.clone());
            }
        }
        if let Some(ui) = self.conflict_ui.as_ref() {
            ui.answer(decision);
        }
    }

    // ── 查看器读取 ────────────────────────────────────────────────

    /// 异步读取远端文件字节（查看器或缓存动作）。
    pub fn read_file_async(
        &mut self,
        entry: &Entry,
        max_bytes: u64,
        target: ReadTarget,
        cache: Option<PathBuf>,
    ) {
        let Some(h) = self.handle.as_ref() else {
            self.status_text = "SFTP not connected".into();
            return;
        };
        self.read_meta = Some((entry.name.clone(), entry.path.clone(), target, cache));
        self.read_rx = Some(h.read_file(&entry.path, max_bytes));
    }

    pub fn set_status(&mut self, text: impl Into<String>) {
        self.status_text = text.into();
    }
}

// 供 UI 渲染的纯函数（状态句/列文本逐字对齐 C#）

/// 传输结果摘要（C# `Summarize`）。
pub fn summary(direction: Direction, o: &TransferOutcome) -> String {
    let verb = match direction {
        Direction::Upload => "uploaded",
        Direction::Download => "downloaded",
    };
    let mut s = format!("{} {verb}", o.succeeded);
    if o.failed > 0 {
        s.push_str(&format!(", {} failed", o.failed));
    }
    if o.skipped > 0 {
        s.push_str(&format!(", {} skipped", o.skipped));
    }
    if o.cancelled {
        s.push_str(", cancelled");
    }
    s
}

/// 冲突面板消息（C# `ConflictMessage`）。
pub fn conflict_message(ctx: &ConflictContext) -> String {
    format!("{} already exists as {}", ctx.source_path, ctx.target_path)
}

/// 大小列：目录空串；文件 KB 向上取整（C# `Math.Ceiling(size/1024.0)`）。
pub fn size_kb_text(e: &Entry) -> String {
    if e.is_dir {
        String::new()
    } else {
        e.size.div_ceil(1024).to_string()
    }
}

/// 修改时间列：`yyyy-MM-dd HH:mm` 本地时区；未知显示空串。
pub fn modified_text(e: &Entry) -> String {
    e.modified.map(format_local).unwrap_or_default()
}

/// 权限列：`rwxr-xr-x`。
pub fn permission_text(e: &Entry) -> String {
    e.permission.to_rwx()
}

/// 名称列显示：符号链接追加 `@`（C# `SftpEntryNameConverter` 同；
/// 目录类型由列表首列图标表示，名称本身不加 `/`）。
pub fn display_name(e: &Entry) -> String {
    if e.is_symlink {
        format!("{}@", e.name)
    } else {
        e.name.clone()
    }
}

/// 进度百分比（0–100，total_bytes=0 → 0；C# OnProgress 同）。
pub fn progress_percent(p: &TransferProgress) -> f32 {
    if p.total_bytes == 0 {
        0.0
    } else {
        (p.completed_bytes as f32 / p.total_bytes as f32 * 100.0).min(100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comtool_sftp::conflict::ConflictDecision;
    use comtool_sftp::engine::{TransferFailure, TransferOutcome};
    use comtool_sftp::permission::Permission;

    fn sess() -> SshSession {
        SshSession {
            key: "u@h:22".into(),
            host: "h".into(),
            port: 22,
            user: "u".into(),
            alias: String::new(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }
    }

    fn entry(
        name: &str,
        dir: bool,
        link: bool,
        size: u64,
        perm: u32,
        modified: Option<i64>,
    ) -> Entry {
        Entry {
            name: name.into(),
            path: format!("/h/{name}"),
            is_dir: dir,
            is_symlink: link,
            size,
            modified,
            permission: Permission::from_octal(perm),
            owner: "u".into(),
            group: "g".into(),
        }
    }

    #[test]
    fn transfer_outcome_survives_frames_before_it_arrives() {
        // 大文件传输要跨多帧：结果未到的帧不能丢接收端，否则界面永久停在传输中。
        let mut pane = SftpPane::new(sess());
        let (tx, rx) = mpsc::channel();
        pane.transfer_rx = Some(rx);
        pane.transferring = true;
        pane.transfer_dir = Some(Direction::Upload);
        pane.poll();
        assert!(pane.transferring, "结果未到时应保持传输中");
        tx.send(Ok(outcome(1, 0, 0, false))).unwrap();
        pane.poll();
        assert!(!pane.transferring, "结果到达后应结束");
        assert_eq!(
            pane.status_text,
            summary(Direction::Upload, &outcome(1, 0, 0, false))
        );
    }

    #[test]
    fn read_result_survives_frames_before_it_arrives() {
        let mut pane = SftpPane::new(sess());
        let (tx, rx) = mpsc::channel();
        pane.read_rx = Some(rx);
        pane.read_meta = Some(("a.png".into(), "/a.png".into(), ReadTarget::Viewer, None));
        pane.poll();
        assert!(pane.completed_reads.is_empty(), "结果未到不应产生完成项");
        tx.send(Ok(vec![1, 2, 3])).unwrap();
        pane.poll();
        assert_eq!(pane.completed_reads.len(), 1, "结果到达后应入队");
        assert_eq!(pane.completed_reads[0].path, "/a.png");
        assert_eq!(pane.completed_reads[0].bytes, vec![1, 2, 3]);
    }

    fn outcome(
        succeeded: usize,
        failed: usize,
        skipped: usize,
        cancelled: bool,
    ) -> TransferOutcome {
        TransferOutcome {
            succeeded,
            skipped,
            failed,
            cancelled,
            bytes_transferred: 0,
            failures: vec![TransferFailure {
                path: String::new(),
                reason: String::new(),
            }],
            skipped_paths: Vec::new(),
        }
    }

    #[test]
    fn filter_hidden_and_sort_dirs_first() {
        let mut pane = SftpPane::new(sess());
        pane.all_entries = vec![
            entry("b.txt", false, false, 10, 0o644, Some(1)),
            entry(".hidden", false, false, 5, 0o644, Some(2)),
            entry("Zdir", true, false, 0, 0o755, Some(3)),
            entry("alink", false, true, 0, 0o777, Some(4)),
            entry("a.txt", false, false, 10, 0o644, Some(5)),
        ];
        pane.apply_entries();
        let names: Vec<String> = pane.entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, vec!["alink", "Zdir", "a.txt", "b.txt"]);
        pane.show_hidden = true;
        pane.apply_entries();
        assert_eq!(pane.entries.len(), 5);
    }

    #[test]
    fn sort_toggles_direction_on_same_column() {
        let mut pane = SftpPane::new(sess());
        pane.all_entries = vec![
            entry("a.txt", false, false, 100, 0o644, Some(1)),
            entry("b.txt", false, false, 300, 0o644, Some(2)),
        ];
        pane.set_sort(SortColumn::Size);
        assert!(!pane.sort_desc);
        assert_eq!(pane.entries[0].name, "a.txt");
        pane.set_sort(SortColumn::Size);
        assert!(pane.sort_desc);
        assert_eq!(pane.entries[0].name, "b.txt");
        // 换列后重置为升序
        pane.set_sort(SortColumn::Modified);
        assert!(!pane.sort_desc);
    }

    #[test]
    fn name_appends_at_for_symlinks_only() {
        // C# SftpEntryNameConverter：符号链接加 "@"，目录不加后缀。
        let e = entry("link", false, true, 0, 0o777, None);
        assert_eq!(display_name(&e), "link@");
        let d = entry("dir", true, false, 0, 0o755, None);
        assert_eq!(display_name(&d), "dir");
        let dl = entry("dlink", true, true, 0, 0o777, None);
        assert_eq!(display_name(&dl), "dlink@");
    }

    #[test]
    fn selected_stays_after_refresh() {
        let mut pane = SftpPane::new(sess());
        pane.all_entries = vec![entry("a.txt", false, false, 1, 0o644, None)];
        pane.apply_entries();
        pane.set_selected(Some("/h/a.txt".into()));
        assert!(pane.selected_entry().is_some());
        // 刷新后条目仍在 → 选中保持
        pane.all_entries = vec![entry("a.txt", false, false, 2, 0o644, None)];
        pane.apply_entries();
        assert_eq!(pane.selected.as_deref(), Some("/h/a.txt"));
        // 条目消失 → 选中清空
        pane.all_entries = vec![entry("b.txt", false, false, 2, 0o644, None)];
        pane.apply_entries();
        assert!(pane.selected.is_none());
    }

    #[test]
    fn summary_matches_csharp_strings() {
        assert_eq!(
            summary(Direction::Upload, &outcome(2, 0, 0, false)),
            "2 uploaded"
        );
        assert_eq!(
            summary(Direction::Download, &outcome(1, 1, 0, false)),
            "1 downloaded, 1 failed"
        );
        assert_eq!(
            summary(Direction::Upload, &outcome(1, 0, 2, false)),
            "1 uploaded, 2 skipped"
        );
        assert_eq!(
            summary(Direction::Download, &outcome(1, 1, 2, true)),
            "1 downloaded, 1 failed, 2 skipped, cancelled"
        );
        assert_eq!(
            summary(Direction::Upload, &outcome(0, 0, 0, true)),
            "0 uploaded, cancelled"
        );
    }

    #[test]
    fn size_column_rounds_up_kb_and_dirs_blank() {
        assert_eq!(size_kb_text(&entry("d", true, false, 0, 0o755, None)), "");
        assert_eq!(size_kb_text(&entry("a", false, false, 0, 0o644, None)), "0");
        assert_eq!(size_kb_text(&entry("b", false, false, 1, 0o644, None)), "1");
        assert_eq!(
            size_kb_text(&entry("c", false, false, 1024, 0o644, None)),
            "1"
        );
        assert_eq!(
            size_kb_text(&entry("e", false, false, 1025, 0o644, None)),
            "2"
        );
        assert_eq!(
            size_kb_text(&entry("f", false, false, 2048, 0o644, None)),
            "2"
        );
    }

    #[test]
    fn modified_formats_local_minute() {
        let e = entry("a", false, false, 1, 0o644, Some(1_700_000_000));
        let text = modified_text(&e);
        assert_eq!(text.len(), 16);
        assert_eq!(&text[4..5], "-");
        assert_eq!(&text[10..11], " ");
        let none = entry("b", false, false, 1, 0o644, None);
        assert_eq!(modified_text(&none), "");
    }

    #[test]
    fn rename_conflict_message() {
        let ctx = ConflictContext {
            source_path: "C:\\x\\a.txt".into(),
            target_path: "/home/u/a.txt".into(),
            target_size: 10,
            target_modified: None,
            suggested_rename: "a (1).txt".into(),
        };
        assert_eq!(
            conflict_message(&ctx),
            "C:\\x\\a.txt already exists as /home/u/a.txt"
        );
    }

    #[test]
    fn progress_percent_capped_and_zero_safe() {
        let zero = TransferProgress {
            stage: Stage::Transferring,
            file_name: "a".into(),
            completed_files: 0,
            total_files: 1,
            completed_bytes: 0,
            total_bytes: 0,
        };
        assert_eq!(progress_percent(&zero), 0.0);
        let half = TransferProgress {
            stage: Stage::Transferring,
            file_name: "a".into(),
            completed_files: 0,
            total_files: 1,
            completed_bytes: 5,
            total_bytes: 10,
        };
        assert_eq!(progress_percent(&half), 50.0);
        let over = TransferProgress {
            stage: Stage::Transferring,
            file_name: "a".into(),
            completed_files: 0,
            total_files: 1,
            completed_bytes: 20,
            total_bytes: 10,
        };
        assert_eq!(progress_percent(&over), 100.0);
    }

    #[test]
    fn no_handle_actions_set_status_not_panic() {
        let mut pane = SftpPane::new(sess());
        pane.navigate("/tmp/x");
        assert_eq!(pane.path_input, "/tmp/x");
        pane.new_folder("d");
        assert_eq!(pane.status_text, "SFTP not connected");
        pane.up();
        assert_eq!(pane.path_input, "/tmp");
        assert!(pane.entries.is_empty());
        assert!(!pane.transferring);
        assert!(!pane.start_transfer(Direction::Upload, vec!["/l/a".into()], "/h".into()));
    }

    #[test]
    fn conflict_auto_decision_flow() {
        // 无连接时 answer_conflict 不 panic（无 ctx → 直接返回）
        let mut pane = SftpPane::new(sess());
        pane.answer_conflict(ConflictAction::Skip);
        let _ = ConflictDecision::new(ConflictAction::Skip);
        assert!(pane.conflict_ctx.is_none());
    }
}
