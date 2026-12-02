//! T8：配置接入 headless 测试（不开窗口）。
//!
//! 1) 加载 fixture 配置 → 侧栏会话条目模型含 fixture 中的串口/SSH 会话；
//! 2) 新增 SSH 会话写盘 → 文件顶层/会话内未知字段（extra）原样保留，
//!    已存会话不被破坏（C# config.json 双向兼容）；
//! 3) 新增串口会话按 port 去重更新。
//!
//! 密码存取的平台往返在 comtool-core cred.rs 单元测试覆盖。

use std::path::PathBuf;

use comtool_core::AppConfig;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/config.json");

fn test_fonts() -> comtool_term::FontSet {
    comtool_term::FontSet::load_system().expect("系统字体加载失败")
}

fn app_from_fixture(tag: &str) -> (comtool_app::app::ComtoolApp, PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-cfg-test-{}-{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::copy(FIXTURE, &path).unwrap();
    let cfg = AppConfig::load(&path).expect("fixture 解析失败");
    let app = comtool_app::app::ComtoolApp::new(cfg, test_fonts(), path.clone());
    (app, path)
}

#[test]
fn sidebar_entries_from_fixture() {
    let (app, _path) = app_from_fixture("sidebar");
    let serials = app.serial_session_entries();
    assert_eq!(serials.len(), 1, "侧栏应有 1 条串口会话: {serials:?}");
    assert_eq!(serials[0].0, "RK3588");
    assert_eq!(serials[0].1, "/dev/ttyUSB0");

    let sshes = app.ssh_session_entries();
    assert_eq!(sshes.len(), 1, "侧栏应有 1 条 SSH 会话: {sshes:?}");
    assert_eq!(sshes[0].0, "rk3588", "显示名应为 alias");
    assert_eq!(sshes[0].1, "10.0.0.5");
}

#[test]
fn save_ssh_session_preserves_extra() {
    let (mut app, path) = app_from_fixture("ssh_extra");

    // 新增一个 SSH 会话（密码：非 Windows 下明文存入 passwd_enc）
    let added = app
        .add_ssh_session("10.0.0.9", 22, "zhangrui", "", "", true, "s3cret")
        .expect("add_ssh_session 失败");
    assert!(!added.passwd_enc.is_empty(), "密码应已存入 passwd_enc");
    assert_eq!(
        added.key, "zhangrui@10.0.0.9:22",
        "key 规则 user@host:port（host 小写）"
    );

    let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap())
        .expect("写盘后 JSON 解析失败");
    assert_eq!(raw["legacyFlag"], 42, "顶层未知字段必须保留");
    assert_eq!(raw["someArray"][0], 1, "顶层未知数组必须保留");
    assert_eq!(
        raw["sshSessions"].as_array().unwrap().len(),
        2,
        "原有会话 + 新会话"
    );
    assert_eq!(raw["sshSessions"][0]["alias"], "rk3588", "原会话不被破坏");
    assert_eq!(
        raw["sshSessions"][0]["custom"]["a"], 1,
        "会话内未知字段必须保留"
    );
    assert_eq!(raw["sshSessions"][1]["host"], "10.0.0.9");
    assert_eq!(raw["sshSessions"][1]["user"], "zhangrui");
    assert!(
        !raw["sshSessions"][1]["passwd_enc"]
            .as_str()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn save_ssh_session_upsert_by_key() {
    let (mut app, path) = app_from_fixture("ssh_upsert");

    // 同 key 会话（root@10.0.0.5:22）更新而非重复添加。
    // alias 传原值 "rk3588"：对齐 C# 对话框行为（编辑时预填原 alias 再回写）。
    let updated = app
        .add_ssh_session("10.0.0.5", 22, "root", "rk3588", "", true, "newpass")
        .unwrap();
    assert_eq!(updated.key, "root@10.0.0.5:22");
    assert_eq!(app.cfg.ssh_sessions.len(), 1, "同 key 应更新而非新增");

    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["sshSessions"].as_array().unwrap().len(), 1);
    assert_eq!(raw["sshSessions"][0]["alias"], "rk3588", "alias 保持不变");
    #[cfg(not(windows))]
    assert_eq!(
        raw["sshSessions"][0]["passwd_enc"], "newpass",
        "密码已更新（非 Windows 明文）"
    );
}

#[test]
fn save_serial_session_dedup_by_port() {
    let (mut app, path) = app_from_fixture("serial_dedup");

    // 已存端口 → 更新波特率；新端口 → 追加
    app.add_serial_session(&comtool_core::SerialParams {
        port: "/dev/ttyUSB0".into(),
        baudrate: 921600,
        ..Default::default()
    })
    .unwrap();
    app.add_serial_session(&comtool_core::SerialParams {
        port: "/dev/ttyUSB1".into(),
        baudrate: 57600,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(app.cfg.serial_sessions.len(), 2);

    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let arr = raw["serialSessions"].as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["name"], "RK3588", "原会话名保持");
    assert_eq!(arr[0]["serial"]["baudrate"], 921600, "波特率已更新");
    assert_eq!(arr[0]["serial"]["customField"], 7, "串口参数内未知字段保留");
    assert_eq!(arr[1]["port"], "/dev/ttyUSB1");
}
