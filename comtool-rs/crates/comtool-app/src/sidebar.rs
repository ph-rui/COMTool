//! 左侧会话栏：单一「User sessions」列表，按类型分组（串口 / SSH）。
//!
//! 渲染只读（点击结果收集到局部变量，面板外再执行连接动作，
//! 避免 egui 闭包内对 self 的可变/不可变借用冲突）。
//! M2-WP1：模型构建器 `build_sections` 为纯函数（headless 可测）；
//! 右键菜单 / 状态点 / 移除确认由 T4 在本文件增强。

use comtool_core::{session, AppConfig, SerialSession, SshSession};

use crate::app::ComtoolApp;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionKind {
    Serial,
    Ssh,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ConnState {
    #[default]
    Idle,
    Connecting,
    Open,
}

pub struct SidebarRow {
    pub kind: SessionKind,
    /// 会话 id：串口 = 归一 port（小写），SSH = `user@host:port` key。
    pub id: String,
    /// 行首行标题（MobaXterm 式：`COM99 (USB-SERIAL CH340)` / `lab (root@…:22)`）。
    pub title: String,
    /// 行副标题（串口 = `115200 8N1`；SSH 无）。
    pub sub: Option<String>,
    pub state: ConnState,
}

pub struct SidebarSection {
    pub title: String,
    pub rows: Vec<SidebarRow>,
}

fn rank(s: &ConnState) -> u8 {
    match s {
        ConnState::Idle => 0,
        ConnState::Connecting => 1,
        ConnState::Open => 2,
    }
}

/// 同 id 多条 tab 状态取优先级最高（Open > Connecting > Idle）。
fn state_of(tab_states: &[(String, ConnState)], id: &str) -> ConnState {
    let mut best = ConnState::Idle;
    for (sid, st) in tab_states {
        if sid == id && rank(st) > rank(&best) {
            best = *st;
        }
    }
    best
}

/// 构建侧栏分组（C# `MainViewModel.LoadSessions` 对齐）：
/// - 串口组 `串口`：按 port 自然序、再按 name 自然序；空组省略；
/// - SSH 组 `SSH`：按显示名（小写）序、再按 key 序；空组省略。
pub fn build_sections(
    cfg: &AppConfig,
    live_ports: &[(String, String)],
    tab_states: &[(String, ConnState)],
) -> Vec<SidebarSection> {
    let mut out: Vec<SidebarSection> = Vec::new();

    // ── 串口组 ──
    let mut serials: Vec<&SerialSession> = cfg.serial_sessions.iter().collect();
    serials.sort_by(|a, b| {
        session::natural_cmp(&a.serial.port, &b.serial.port)
            .then_with(|| session::natural_cmp(&a.name, &b.name))
    });
    if !serials.is_empty() {
        let rows = serials
            .iter()
            .map(|s| {
                // 显示 port 用顶层 port（C# Name = session.Port），空则回落 serial.port
                let port = if s.port.trim().is_empty() {
                    s.serial.port.trim().to_string()
                } else {
                    s.port.trim().to_string()
                };
                let id = session::normalize_port_name(&port);
                let detail = session::serial_detail(&s.name, &port, live_ports);
                SidebarRow {
                    kind: SessionKind::Serial,
                    id: id.clone(),
                    title: session::serial_row_title(&port, detail.as_deref()),
                    sub: Some(session::serial_connection_summary(&s.serial)),
                    state: state_of(tab_states, &id),
                }
            })
            .collect();
        out.push(SidebarSection {
            title: "串口".into(),
            rows,
        });
    }

    // ── SSH 组 ──
    let mut sshs: Vec<&SshSession> = cfg.ssh_sessions.iter().collect();
    sshs.sort_by(|a, b| {
        session::ssh_display_name(a)
            .to_lowercase()
            .cmp(&session::ssh_display_name(b).to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    if !sshs.is_empty() {
        let rows = sshs
            .iter()
            .map(|s| SidebarRow {
                kind: SessionKind::Ssh,
                id: s.key.clone(),
                title: session::ssh_row_title(s),
                sub: None,
                state: state_of(tab_states, &s.key),
            })
            .collect();
        out.push(SidebarSection {
            title: "SSH".into(),
            rows,
        });
    }

    out
}

pub fn draw_sidebar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let sections = build_sections(&app.cfg, &app.ports, &[]);
    egui::Panel::left("comtool_sidebar")
        .default_size(220.0)
        .show(ui, |ui| {
            ui.heading("User sessions");
            ui.separator();
            for sec in &sections {
                ui.strong(&sec.title);
                for row in &sec.rows {
                    let (kind, id, title, sub) = (row.kind, row.id.clone(), row.title.clone(), row.sub.clone());
                    let resp = ui.horizontal(|ui| {
                        ui.label(&title);
                    }).response;
                    if let Some(sub) = &sub {
                        ui.add_enabled(false, egui::Label::new(egui::RichText::new(sub).small().weak()));
                    }
                    if resp.clicked() {
                        match kind {
                            SessionKind::Serial => {
                                if let Some(s) = app
                                    .cfg
                                    .serial_sessions
                                    .iter()
                                    .find(|s| session::normalize_port_name(&s.port) == id)
                                {
                                    let s = s.clone();
                                    app.open_serial_session(&s);
                                }
                            }
                            SessionKind::Ssh => {
                                if let Some(s) = app.cfg.ssh_sessions.iter().find(|s| s.key == id) {
                                    let s = s.clone();
                                    app.open_ssh_session(&s);
                                }
                            }
                        }
                    }
                }
                ui.add_space(6.0);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use comtool_core::{SerialParams, SerialSession, SshSession};

    fn sp(port: &str, baud: u32) -> SerialParams {
        SerialParams {
            port: port.into(),
            baudrate: baud,
            ..Default::default()
        }
    }

    fn ssp(port: &str, baud: u32, name: &str) -> SerialSession {
        SerialSession {
            port: port.into(),
            name: name.into(),
            serial: sp(port, baud),
            updated: 0,
            extra: Default::default(),
        }
    }

    fn ssh(host: &str, user: &str, alias: &str) -> SshSession {
        SshSession {
            key: comtool_core::ssh_key(user, host, 22),
            host: host.into(),
            port: 22,
            user: user.into(),
            alias: alias.into(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }
    }

    #[test]
    fn empty_cfg_no_sections() {
        let cfg = AppConfig::default();
        assert!(build_sections(&cfg, &[], &[]).is_empty());
    }

    #[test]
    fn serial_group_sorted_and_formatted() {
        let mut cfg = AppConfig::default();
        cfg.serial_sessions = vec![ssp("COM10", 9600, ""), ssp("COM2", 115200, "my-board")];
        let secs = build_sections(&cfg, &[], &[]);
        assert_eq!(secs.len(), 1, "只有串口组");
        assert_eq!(secs[0].title, "串口");
        assert_eq!(secs[0].rows.len(), 2);
        // 自然序：COM2 在 COM10 前
        assert_eq!(secs[0].rows[0].id, "com2");
        assert_eq!(secs[0].rows[0].title, "COM2 (my-board)", "name≠port → detail");
        assert_eq!(secs[0].rows[0].sub.as_deref(), Some("115200 8N1"));
        assert_eq!(secs[0].rows[1].id, "com10");
        assert_eq!(secs[0].rows[1].title, "COM10", "name 空且无实时描述 → 裸 port");
    }

    #[test]
    fn serial_detail_from_live_ports() {
        let mut cfg = AppConfig::default();
        cfg.serial_sessions = vec![ssp("COM2", 9600, "")];
        let live = vec![("COM2".into(), "USB-CH340".into())];
        let secs = build_sections(&cfg, &live, &[]);
        assert_eq!(secs[0].rows[0].title, "COM2 (USB-CH340)");
    }

    #[test]
    fn ssh_group_formatted() {
        let mut cfg = AppConfig::default();
        cfg.ssh_sessions = vec![ssh("10.0.0.1", "u", "b"), ssh("10.0.0.2", "u", "a")];
        let secs = build_sections(&cfg, &[], &[]);
        assert_eq!(secs.len(), 1, "只有 SSH 组");
        assert_eq!(secs[0].title, "SSH");
        assert_eq!(secs[0].rows[0].title, "a (u@10.0.0.2:22)", "按 alias 小写序");
        assert_eq!(secs[0].rows[0].sub, None, "SSH 无副标题");
        assert_eq!(secs[0].rows[1].title, "b (u@10.0.0.1:22)");
        assert_eq!(secs[0].rows[0].id, "u@10.0.0.2:22");
    }

    #[test]
    fn state_priority_and_hide_empty() {
        let mut cfg = AppConfig::default();
        cfg.ssh_sessions = vec![ssh("10.0.0.1", "root", "lab")];
        let secs = build_sections(&cfg, &[], &[]);
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].rows[0].state, ConnState::Idle, "无 tab → Idle");

        let states = vec![
            ("root@10.0.0.1:22".to_string(), ConnState::Connecting),
            ("root@10.0.0.1:22".to_string(), ConnState::Open),
        ];
        let secs = build_sections(&cfg, &[], &states);
        assert_eq!(secs[0].rows[0].state, ConnState::Open, "Open 优先于 Connecting");
    }

    #[test]
    fn section_order_and_ids() {
        let mut cfg = AppConfig::default();
        cfg.serial_sessions = vec![ssp("COM2", 9600, "")];
        cfg.ssh_sessions = vec![ssh("10.0.0.1", "root", "")];
        let secs = build_sections(&cfg, &[], &[]);
        assert_eq!(secs.len(), 2);
        assert_eq!(secs[0].title, "串口", "组序固定：串口在前");
        assert_eq!(secs[1].title, "SSH");
        assert_eq!(secs[0].rows[0].id, "com2", "串口 id = 归一 port");
        assert_eq!(secs[1].rows[0].id, "root@10.0.0.1:22", "SSH id = key");
        assert_eq!(secs[0].rows[0].kind, SessionKind::Serial);
        assert_eq!(secs[1].rows[0].kind, SessionKind::Ssh);
    }
}
