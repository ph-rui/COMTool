//! 左侧会话栏：已保存串口/SSH 会话一键连接 + 检测到的串口列表。
//!
//! 渲染只读（点击结果收集到局部变量，面板外再执行连接动作，
//! 避免 egui 闭包内对 self 的可变/不可变借用冲突）。

use comtool_conn::list_serial_ports;
use crate::app::ComtoolApp;

pub fn draw_sidebar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let mut open_serial_idx: Option<usize> = None;
    let mut open_ssh_idx: Option<usize> = None;
    let mut refresh = false;

    egui::Panel::left("comtool_sidebar")
        .default_size(220.0)
        .show(ui, |ui| {
            ui.heading("会话");
            ui.separator();
            ui.strong("串口会话");
            let serial_entries = app.serial_session_entries();
            if serial_entries.is_empty() {
                ui.label(egui::RichText::new("（无）").weak());
            }
            for (i, (name, port)) in serial_entries.iter().enumerate() {
                let label = if *name == *port {
                    port.clone()
                } else {
                    format!("{name}  ({port})")
                };
                if ui.button(label).clicked() {
                    open_serial_idx = Some(i);
                }
            }
            ui.add_space(6.0);
            ui.strong("SSH 会话");
            let ssh_entries = app.ssh_session_entries();
            if ssh_entries.is_empty() {
                ui.label(egui::RichText::new("（无）").weak());
            }
            for (i, (name, host)) in ssh_entries.iter().enumerate() {
                let label = if *name == *host {
                    name.clone()
                } else {
                    let s = &app.cfg.ssh_sessions[i];
                    format!("{name}  ({}@{})", s.user, s.host)
                };
                if ui.button(label).clicked() {
                    open_ssh_idx = Some(i);
                }
            }
            ui.separator();
            ui.strong("检测到的串口");
            if app.ports.is_empty() {
                ui.label(egui::RichText::new("（无）").weak());
            }
            for (name, desc) in &app.ports {
                ui.label(format!("{name}  [{desc}]"));
            }
            if ui.button("刷新").clicked() {
                refresh = true;
            }
        });

    if let Some(i) = open_serial_idx {
        let s = app.cfg.serial_sessions[i].clone();
        app.open_serial_session(s.serial.port.clone(), s.serial.baudrate);
    }
    if let Some(i) = open_ssh_idx {
        let s = app.cfg.ssh_sessions[i].clone();
        app.open_ssh_session(&s);
    }
    if refresh {
        app.ports = list_serial_ports();
    }
}
