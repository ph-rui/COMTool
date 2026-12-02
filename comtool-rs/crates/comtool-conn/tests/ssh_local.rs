//! T7：本地 SSH 连接测试（本机有 sshd + ssh-keygen 时才执行，否则 skip）。
//!
//! 流程：
//! 1. ssh-keygen 生成 ed25519 密钥对（临时目录，测试后删除）；
//! 2. 公钥追加到 ~/.ssh/authorized_keys（带标记，测试结束恢复原文件）；
//! 3. `open_ssh` 连接 127.0.0.1:22（当前用户，key 认证）；
//! 4. 断言 `echo hello_cjk 你好` 输出到达（数据面含 CJK）；
//! 5. `resize(120, 30)` 后断言 `tput cols` 报 120（window-change）；
//! 6. `close()` 后 5s 内 status → Closed。
//!
//! 说明：plan 原写「--selftest-ssh 子进程」，此处改为进程内直调 open_ssh，
//! 断言更直接，覆盖面相同；无 sshd 环境（如 CI 无 sshd 或 VM Windows）整组 skip。

use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use comtool_conn::{Conn, ConnStatus, open_ssh};
use comtool_core::SshSession;

fn sshd_available() -> bool {
    // 测试依赖 sshd + ssh-keygen + authorized_keys 权限，只在 Unix 跑；
    // Windows 工作区测试直接 skip。
    if cfg!(not(unix)) {
        return false;
    }
    [
        "/usr/sbin/sshd",
        "/usr/libexec/openssh/sshd",
        "/usr/lib/ssh/sshd",
        "/usr/sbin/sshd-session",
    ]
    .iter()
    .any(|p| Path::new(p).exists())
}

fn current_user() -> Option<String> {
    std::env::var("USER")
        .ok()
        .or_else(|| std::env::var("LOGNAME").ok())
}

/// 临时公钥安装/恢复（Drop 时还原 authorized_keys 原内容）
struct KeyGuard {
    ak_path: std::path::PathBuf,
    had_file: bool,
    backup: Vec<u8>,
    keydir: std::path::PathBuf,
}

impl KeyGuard {
    fn install(pub_line: &str, keydir: &Path) -> Option<Self> {
        let home = std::env::var("HOME").ok()?;
        let ssh_dir = Path::new(&home).join(".ssh");
        let ak_path = ssh_dir.join("authorized_keys");
        let had_file = ak_path.exists();
        let backup = std::fs::read(&ak_path).unwrap_or_default();
        std::fs::create_dir_all(&ssh_dir).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&ssh_dir, std::fs::Permissions::from_mode(0o700));
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&ak_path)
            .ok()?;
        let _ = writeln!(f, "{pub_line} # comtool-rust-ssh-test");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&ak_path, std::fs::Permissions::from_mode(0o600));
        }
        Some(KeyGuard {
            ak_path,
            had_file,
            backup,
            keydir: keydir.to_path_buf(),
        })
    }
}

impl Drop for KeyGuard {
    fn drop(&mut self) {
        if self.had_file {
            let _ = std::fs::write(&self.ak_path, &self.backup);
        } else {
            let _ = std::fs::remove_file(&self.ak_path);
        }
        let _ = std::fs::remove_dir_all(&self.keydir);
    }
}

/// 从 rx 持续收数据直到文本包含 target 或超时；返回累计收到的全部字节。
fn read_until(conn: &dyn Conn, target: &str, timeout: Duration) -> Vec<u8> {
    let mut got = Vec::new();
    while let Ok(c) = conn.rx().try_recv() {
        got.extend_from_slice(&c);
    }
    let t0 = Instant::now();
    while t0.elapsed() < timeout {
        match conn.rx().try_recv() {
            Ok(c) => {
                got.extend_from_slice(&c);
                if String::from_utf8_lossy(&got).contains(target) {
                    return got;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    got
}

#[test]
fn ssh_local_loopback() {
    if !sshd_available() {
        eprintln!("SKIP: sshd 不可用");
        return;
    }
    let user = match current_user() {
        Some(u) => u,
        None => {
            eprintln!("SKIP: 无法确定当前用户");
            return;
        }
    };
    if user == "root" {
        eprintln!("SKIP: root 登录通常被 sshd 禁用，跳过");
        return;
    }

    // 1) 生成 ed25519 密钥对
    let keydir = std::env::temp_dir().join(format!("comtool-ssh-test-{}", std::process::id()));
    std::fs::create_dir_all(&keydir).unwrap();
    let keyfile = keydir.join("id_ed25519");
    let out = Command::new("ssh-keygen")
        .arg("-t")
        .arg("ed25519")
        .arg("-f")
        .arg(&keyfile)
        .arg("-N")
        .arg("")
        .arg("-C")
        .arg("comtool-rust-test")
        .arg("-q")
        .output();
    match &out {
        Ok(o) if o.status.success() => {}
        _ => {
            eprintln!("SKIP: ssh-keygen 不可用: {out:?}");
            return;
        }
    }
    let pub_line = std::fs::read_to_string(keyfile.with_extension("pub")).expect("读取公钥失败");
    let _guard = KeyGuard::install(pub_line.trim(), &keydir).expect("安装公钥失败");

    // 2) 连接
    let s = SshSession {
        key: String::new(),
        host: "127.0.0.1".into(),
        port: 22,
        user: user.clone(),
        alias: "comtool-test".into(),
        ssh_key: keyfile.to_str().unwrap().to_string(),
        passwd_enc: String::new(),
        monitor: false,
        updated: 0,
        extra: Default::default(),
    };
    let mut conn = open_ssh(&s).expect("open_ssh 失败");
    assert_eq!(conn.kind(), "ssh");

    let t0 = Instant::now();
    loop {
        match conn.status() {
            ConnStatus::Open => break,
            ConnStatus::Closed(m) => panic!("连接提前关闭: {m}"),
            ConnStatus::Connecting => {
                assert!(t0.elapsed() < Duration::from_secs(10), "10s 内未连上");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    // 3) echo（含 CJK）
    conn.tx(b"echo hello_cjk \xe4\xbd\xa0\xe5\xa5\xbd\r");
    let got = read_until(conn.as_ref(), "hello_cjk", Duration::from_secs(8));
    let text = String::from_utf8_lossy(&got).into_owned();
    assert!(text.contains("hello_cjk"), "echo 输出缺失, 实际: {text}");
    assert!(text.contains("你好"), "CJK 回显缺失, 实际: {text}");

    // 4) resize → window-change → tput cols
    conn.resize(120, 30);
    std::thread::sleep(Duration::from_millis(300));
    conn.tx(b"tput cols\r");
    let got2 = read_until(conn.as_ref(), "120", Duration::from_secs(8));
    let text2 = String::from_utf8_lossy(&got2).into_owned();
    assert!(
        text2.lines().any(|l| l.trim() == "120"),
        "tput cols 未报告 120, 实际: {text2}"
    );

    // 5) close → Closed
    conn.close();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) {
        if matches!(conn.status(), ConnStatus::Closed(_)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        matches!(conn.status(), ConnStatus::Closed(_)),
        "close() 后 status 未变 Closed: {:?}",
        conn.status()
    );
}
