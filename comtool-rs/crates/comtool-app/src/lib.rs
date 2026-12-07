//! comtool-app 库目标：供集成测试（tests/）引用 app/tabs/smoke 等模块。
//! 可执行入口见 main.rs（bin 目标复用本库）。

pub mod about;
pub mod app;
pub mod confirm;
pub mod devshot;
pub mod event_log;
pub mod find_ui;
pub mod field_style;
pub mod fonts;
pub mod iperf_binary;
pub mod macro_hotkey;
pub mod macro_ui;
pub mod monitor_ui;
pub mod theme;
pub mod net_ui;
pub mod net_view;
pub mod selftest_raw4;
pub mod selftest_rtf;
pub mod servers_ui;
pub mod servers_view;
pub mod sftp_pane;
pub mod sftp_ui;
pub mod sftp_windows;
pub mod sidebar;
pub mod smoke;
pub mod ssh_password;
pub mod tabs;
pub mod term_clipboard;
pub mod term_dialogs;
pub mod term_menu;
pub mod term_print;
pub mod term_rtf;
pub mod term_view;
pub mod titlebar;
pub mod zmodem_dialog;
pub mod zmodem_tab;
