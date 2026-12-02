//! 远程监控界面状态：事件消费、按活动标签启停轮询、SFTP 面板开关同步。

use std::collections::VecDeque;

use comtool_conn::ConnStatus;
use comtool_conn::remote_monitor::{
    DEFAULT_INTERVAL, MonitorEvent, MonitorHandle, MonitorOptions, MonitorSnapshot, spawn_monitor,
};
use comtool_core::RemoteMonitorConfig;

use crate::app::ComtoolApp;
use crate::sidebar::SidebarTab;
use crate::tabs::Tab;

/// 状态栏采样条列数（C# `CpuBarColumnCount`）。
pub const CPU_BAR_COLUMNS: usize = 28;

/// 监控界面状态；`handle` 存在即表示当前有后台轮询。
pub struct MonitorUiState {
    pub handle: Option<MonitorHandle>,
    pub tab_id: Option<u64>,
    pub snapshot: Option<MonitorSnapshot>,
    pub cpu_history: VecDeque<f64>,
    /// 因连续失败停止的标签，用户重新开关前不再自动重启。
    pub suppressed_tab: Option<u64>,
    pub last_error: Option<&'static str>,
    /// 非 Windows 保存路径输入框的默认文件名。
    pub save_prompt: Option<String>,
}

impl MonitorUiState {
    pub fn new() -> Self {
        Self {
            handle: None,
            tab_id: None,
            snapshot: None,
            cpu_history: VecDeque::with_capacity(CPU_BAR_COLUMNS),
            suppressed_tab: None,
            last_error: None,
            save_prompt: None,
        }
    }

    /// 停止轮询并清空本次会话的展示数据（保留 `suppressed_tab`）。
    pub fn stop(&mut self) {
        self.handle.take();
        self.tab_id = None;
        self.snapshot = None;
        self.cpu_history.clear();
    }

    /// 追加一个 CPU 采样，只保留最近 28 个。
    pub fn push_cpu(&mut self, pct: Option<f64>) {
        let Some(pct) = pct else { return };
        if self.cpu_history.len() >= CPU_BAR_COLUMNS {
            self.cpu_history.pop_front();
        }
        self.cpu_history.push_back(pct);
    }

    /// 当前快照按配置渲染的整行文本；无快照为空串。
    pub fn formatted(&self, cfg: &RemoteMonitorConfig) -> String {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.format(MonitorOptions::from(cfg)))
            .unwrap_or_default()
    }

    /// 有数据时状态栏才显示监控分段。
    pub fn is_active(&self) -> bool {
        self.snapshot.is_some()
    }
}

impl Default for MonitorUiState {
    fn default() -> Self {
        Self::new()
    }
}

/// 句柄目标仍是活动标签时才继续轮询。
pub fn monitor_target_matches(handle_tab_id: u64, active_tab_id: Option<u64>) -> bool {
    Some(handle_tab_id) == active_tab_id
}

/// 可轮询的标签：SSH 会话（有 SFTP 面板）、连接已建立、该会话开启监控。
fn is_monitor_tab(tab: &Tab) -> bool {
    tab.sftp.is_some() && tab.monitor_enabled && matches!(tab.status, ConnStatus::Open)
}

/// 每帧调用一次：消费事件并按活动标签启停轮询；只推进状态，不绘制。
pub fn reconcile(app: &mut ComtoolApp) {
    consume_events(app);

    let active_id = app.tabs.get(app.active).map(|tab| tab.id);
    let eligible = app.tabs.get(app.active).is_some_and(is_monitor_tab);

    let matches_active = app
        .monitor
        .tab_id
        .is_some_and(|id| monitor_target_matches(id, active_id));
    if app.monitor.handle.is_some() && (!matches_active || !eligible) {
        app.monitor.stop();
    }

    // SSH 首次连上后自动切到 SSH 浏览器页，使「远程监控」开关可见。
    if let Some(tab) = app.tabs.get_mut(app.active) {
        if tab.sftp.is_some()
            && matches!(tab.status, ConnStatus::Open)
            && !tab.ssh_browser_auto_opened
        {
            tab.ssh_browser_auto_opened = true;
            app.sidebar_tab = SidebarTab::SshBrowser;
        }
        if let Some(pane) = tab.sftp.as_mut() {
            pane.monitor_enabled = tab.monitor_enabled;
        }
    }

    if eligible && app.monitor.handle.is_none() {
        let Some(tab_id) = active_id else { return };
        if app.monitor.suppressed_tab == Some(tab_id) {
            return;
        }
        let source = app
            .tabs
            .get(app.active)
            .and_then(|tab| tab.conn.as_ref())
            .and_then(|conn| conn.exec_source());
        if let Some(source) = source {
            app.monitor.handle = Some(spawn_monitor(source, DEFAULT_INTERVAL));
            app.monitor.tab_id = Some(tab_id);
            app.monitor.snapshot = None;
            app.monitor.cpu_history.clear();
            app.monitor.last_error = None;
        }
    }
}

fn consume_events(app: &mut ComtoolApp) {
    loop {
        let event = app.monitor.handle.as_ref().and_then(|handle| handle.try_recv());
        let Some(event) = event else { break };
        match event {
            MonitorEvent::Snapshot(snapshot) => {
                let cpu = snapshot.cpu_percent;
                app.monitor.snapshot = Some(snapshot);
                app.monitor.push_cpu(cpu);
                app.monitor.last_error = None;
            }
            MonitorEvent::Failed(reason) => {
                let tab_id = app.monitor.tab_id;
                app.monitor.stop();
                app.monitor.suppressed_tab = tab_id;
                app.monitor.last_error = Some(reason);
            }
        }
    }
}
