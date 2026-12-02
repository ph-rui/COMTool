//! `Servers management` 窗口（独立顶层 viewport）与五个服务器设置面板。
//!
//! 窗口只在 `app.servers_open` 时显示；标题栏关闭仅隐藏窗口并保存配置，
//! 不停止已启动的服务器（C# `ServersSession` 同语义）。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::app::ComtoolApp;
use crate::servers_ui::{ServerKind, ftp_default_username, local_ip};

const ROW_HEIGHT: f32 = 26.0;
const LABEL_W: f32 = 92.0;
const FIELD_W: f32 = 300.0;

pub fn draw_servers_window(app: &mut ComtoolApp, ctx: &egui::Context) {
    if !app.servers_open {
        return;
    }

    // 调试钩子：窗口打开后启动指定服务器（每项只执行一次）。
    let pending = std::mem::take(&mut app.servers_demo_start);
    for kind in pending {
        app.servers.start(kind, &app.cfg);
        app.save_servers_config();
        if app.servers_selected.is_none() && kind.is_implemented() {
            app.servers_selected = Some(kind);
        }
    }

    let id = egui::ViewportId::from_hash_of("comtool_servers");
    let builder = egui::ViewportBuilder::default()
        .with_title("Servers management")
        .with_inner_size([740.0, 472.0])
        .with_min_inner_size([740.0, 472.0])
        .with_resizable(true);

    let mut close_requested = false;
    ctx.show_viewport_immediate(id, builder, |ctx, _class| {
        if ctx.input(|i| i.viewport().close_requested()) {
            close_requested = true;
            return;
        }
        if app.servers.any_running() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            draw_body(app, ui);
        });
    });

    if close_requested {
        app.servers_open = false;
        app.save_servers_config();
    }
}

fn draw_body(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(200.0, ui.available_height()),
            egui::Layout::top_down(egui::Align::Min),
            |ui| draw_rows(app, ui),
        );
        ui.separator();
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ui.available_height()),
            egui::Layout::top_down(egui::Align::Min),
            |ui| draw_panel(app, ui),
        );
    });
}

fn draw_rows(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let now = Instant::now();
    ui.add_space(2.0);
    for kind in ServerKind::ALL {
        let running = app.servers.row(kind).running;
        let countdown = app.servers.countdown(kind, now);
        let selected = app.servers_selected == Some(kind);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let start = ui
                .add_enabled(
                    !running,
                    egui::Button::new("▶").min_size(egui::vec2(22.0, 20.0)),
                )
                .on_hover_text("启动");
            if start.clicked() {
                app.servers.start(kind, &app.cfg);
                app.save_servers_config();
            }
            let stop = ui
                .add_enabled(
                    running,
                    egui::Button::new("■").min_size(egui::vec2(22.0, 20.0)),
                )
                .on_hover_text("停止");
            if stop.clicked() {
                app.servers.stop(kind);
            }
            if ui
                .add(egui::Button::new("⚙").min_size(egui::vec2(22.0, 20.0)))
                .on_hover_text("设置")
                .clicked()
            {
                app.servers_selected = Some(kind);
            }
            if ui
                .add_sized(
                    [108.0, ROW_HEIGHT - 6.0],
                    egui::Button::new(kind.label()).selected(selected),
                )
                .clicked()
            {
                app.servers_selected = Some(kind);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(seconds) = countdown {
                    ui.label(egui::RichText::new(format!("({seconds})")).size(11.0));
                }
            });
        });
    }
}

fn draw_panel(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let Some(kind) = app.servers_selected else {
        draw_welcome(ui);
        draw_confirm_bar(app, ui);
        return;
    };

    ui.add_space(4.0);
    ui.heading(kind.panel_title());
    ui.separator();

    match kind {
        ServerKind::Tftp => draw_tftp_settings(app, ui),
        ServerKind::Ftp => draw_ftp_settings(app, ui),
        ServerKind::Http => draw_http_settings(app, ui),
        ServerKind::Ssh => draw_ssh_settings(app, ui),
        ServerKind::Telnet => draw_telnet_settings(app, ui),
        ServerKind::Nfs => draw_nfs_settings(app, ui),
        ServerKind::Vnc => draw_vnc_settings(app, ui),
        ServerKind::Cron => draw_cron_settings(app, ui),
        ServerKind::Iperf => draw_iperf_settings(app, ui),
    }

    ui.add_space(6.0);
    ui.label("服务器输出");
    draw_log(app, ui, kind);
    draw_confirm_bar(app, ui);
}

fn draw_welcome(ui: &mut egui::Ui) {
    let height = (ui.available_height() - 44.0).max(120.0);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.add_space(120.0);
            ui.label(egui::RichText::new("欢迎使用").size(13.0));
            ui.label(egui::RichText::new("COMTool 网络服务器").size(13.0));
        },
    );
}

fn draw_confirm_bar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::BOTTOM), |ui| {
        if ui
            .add_sized([88.0, 26.0], egui::Button::new("确定"))
            .clicked()
        {
            app.servers_open = false;
            app.save_servers_config();
        }
    });
}

fn draw_root_row(ui: &mut egui::Ui, root: &mut String, browse_title: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("根目录").halign(egui::Align::RIGHT),
        );
        ui.add_sized(
            [FIELD_W, 20.0],
            egui::TextEdit::singleline(root).hint_text("服务器根目录"),
        );
        let button = ui.add_enabled(cfg!(windows), egui::Button::new("浏览…"));
        if button.clicked()
            && let Some(dir) = pick_folder(browse_title, root)
        {
            *root = dir.to_string_lossy().into_owned();
        }
    });
}

fn draw_port_row(ui: &mut egui::Ui, label: &str, port: &mut u16) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new(label).halign(egui::Align::RIGHT),
        );
        ui.add(egui::DragValue::new(port).range(1..=65535).speed(1.0));
    });
}

fn draw_runtime_row(ui: &mut egui::Ui, enabled: &mut bool, seconds: &mut u32) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("服务器运行时间").halign(egui::Align::RIGHT),
        );
        ui.checkbox(enabled, "");
        ui.add_enabled(
            *enabled,
            egui::DragValue::new(seconds).range(1..=86400).speed(1.0),
        );
        ui.label("秒");
    });
}

fn draw_tftp_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.tftp;
    draw_root_row(ui, &mut settings.root_directory, "选择 TFTP 服务器根目录");
    ui.checkbox(&mut settings.show_download_info, "下载成功后显示信息");
    ui.checkbox(&mut settings.show_upload_info, "上传成功后显示信息");
    draw_port_row(ui, "监听端口", &mut settings.port);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_ftp_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    if !app.ftp_username_prefilled {
        app.ftp_username_prefilled = true;
        if app.cfg.servers.ftp.username.trim().is_empty() {
            app.cfg.servers.ftp.username = ftp_default_username();
        }
    }
    let settings = &mut app.cfg.servers.ftp;
    draw_root_row(ui, &mut settings.root_directory, "选择 FTP 服务器根目录");
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("用户").halign(egui::Align::RIGHT),
        );
        ui.add_sized(
            [110.0, 20.0],
            egui::TextEdit::singleline(&mut settings.username),
        );
        ui.label("密码");
        ui.add_sized(
            [90.0, 20.0],
            egui::TextEdit::singleline(&mut settings.password),
        );
        ui.label("端口");
        ui.add(
            egui::DragValue::new(&mut settings.port)
                .range(1..=65535)
                .speed(1.0),
        );
    });
    ui.checkbox(&mut settings.allow_anonymous, "允许匿名连接");
    ui.checkbox(&mut settings.use_utf8, "使用 UTF-8 字节集");
    ui.checkbox(
        &mut settings.prompt_on_connect,
        "在接受任何传入的连接前提示我",
    );
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_http_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.http;
    draw_root_row(ui, &mut settings.root_directory, "选择 HTTP 服务器根目录");
    ui.checkbox(
        &mut settings.allow_directory_listing,
        "允许用户列出文件夹内容",
    );
    draw_port_row(ui, "监听端口", &mut settings.port);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_ssh_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let user = crate::servers_ui::current_username();
    let settings = &mut app.cfg.servers.ssh;
    ui.label(format!(
        "This is a simple SSH/SFTP server: you can only log on using your current Windows login (\"{user}\") and the associated password.\n如需完整的 Windows SSH 服务器，请下载 MobaSSH。"
    ));
    ui.hyperlink_to("https://mobash.mobatek.net", "https://mobash.mobatek.net");
    ui.add_space(4.0);
    draw_port_row(ui, "监听端口", &mut settings.port);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_telnet_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.telnet;
    ui.label("这是一个简单的 Telnet 服务器。");
    ui.label("- 远程用户只能登录当前的 COMTool 会话");
    ui.label("- 没有可用的高级选项");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("监听端口").halign(egui::Align::RIGHT),
        );
        ui.add(egui::DragValue::new(&mut settings.port).range(1..=65535).speed(1.0));
        ui.add_space(16.0);
        ui.label("密码");
        ui.add_sized(
            [120.0, 20.0],
            egui::TextEdit::singleline(&mut settings.password),
        );
    });
    ui.checkbox(&mut settings.prompt_on_connect, "在接受任何传入的连接前提示我");
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_nfs_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.nfs;
    ui.label("这是一个基础的 NFS 服务器。");
    ui.label("- 整个 \" 目录将被共享和导出");
    ui.label("- 登录时无需提供用户或密码信息");
    ui.label("- 远程用户将拥有与当前本地用户相同的权限");
    ui.label("- 没有可用的高级选项");
    ui.add_space(4.0);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_vnc_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.vnc;
    ui.label("这是一个基于 TightVNC 服务器的简单 VNC 服务器。");
    ui.label(format!(
        "- VNC 请求可被发送到 {} 端口",
        settings.port
    ));
    let url = format!("http://{}:{}", local_ip(), settings.http_port);
    ui.horizontal(|ui| {
        ui.label("- 您可以使用浏览器打开地址浏览: ");
        ui.hyperlink_to(url.clone(), url);
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("密码");
        ui.add_sized(
            [90.0, 20.0],
            egui::TextEdit::singleline(&mut settings.password),
        );
        ui.add_space(8.0);
        ui.label("端口");
        ui.add(
            egui::DragValue::new(&mut settings.port)
                .range(1..=65535)
                .speed(1.0),
        );
        ui.add_space(8.0);
        ui.label("HTTP 端口");
        ui.add(
            egui::DragValue::new(&mut settings.http_port)
                .range(1..=65535)
                .speed(1.0),
        );
    });
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_cron_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.cron;
    ui.label("这是一个用于 COMTool 的简单 Cron 服务器。");
    ui.label("- COMTool 停止时，该服务器无法运行");
    ui.label("- 定时表达式与执行命令在下方编辑");
    ui.checkbox(
        &mut settings.start_with_app,
        "COMTool 启动时启动 Cron 服务器",
    );
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("定时表达式").halign(egui::Align::RIGHT),
        );
        ui.add_sized(
            [FIELD_W, 20.0],
            egui::TextEdit::singleline(&mut settings.cron_expression)
                .hint_text("*/5 * * * *"),
        );
    });
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("执行命令").halign(egui::Align::RIGHT),
        );
        ui.add_sized(
            [FIELD_W, 20.0],
            egui::TextEdit::singleline(&mut settings.command),
        );
    });
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_iperf_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.iperf;
    ui.label("这是一个用于 COMTool 的简单 Iperf 服务器。");
    ui.label("您可通过运行以下命令来测试另一台电脑和此电脑之间的带宽:");
    ui.label("iperf -c <MyComputerIpAddress>");
    ui.add_space(4.0);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_log(app: &mut ComtoolApp, ui: &mut egui::Ui, kind: ServerKind) {
    let lines: Vec<String> = app.servers.row(kind).lines.iter().cloned().collect();
    let height = (ui.available_height() - 40.0).max(120.0);
    egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .max_height(height)
        .show(ui, |ui| {
            ui.set_min_height(height);
            for line in &lines {
                ui.add(egui::Label::new(
                    egui::RichText::new(line).monospace().size(11.0),
                ));
            }
        });
}

#[cfg(windows)]
fn pick_folder(title: &str, current: &str) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if !current.trim().is_empty() {
        dialog = dialog.set_directory(current);
    }
    dialog.pick_folder()
}

#[cfg(not(windows))]
fn pick_folder(_title: &str, _current: &str) -> Option<PathBuf> {
    None
}
