//! SFTP 真实主机端到端测试（M2-WP5 T4）。
//!
//! 仅在设置 `COMTOOL_SFTP_TEST_HOST`（及 `COMTOOL_SFTP_TEST_USER`、
//! `COMTOOL_SFTP_TEST_KEY`，可选 `_PORT` / `_PASS`）时运行，否则 skip，
//! 保证无凭据环境（CI）不红。
//!
//! 流程：连接 → home 非空 → 建测试目录 → 上传 3 文件（0 B / 中英混排 /
//! 64 KiB 随机）→ 列表核对名称/大小/权限/属主 → 读回比对 → rename →
//! chmod 0600 核对 → 新建文件 → 下载回本地比对 → 逐项删除 + 删目录。

use std::sync::mpsc;
use std::time::{Duration, Instant};

use comtool_conn::sftp::{conflict_pair, open_sftp};
use comtool_core::SshSession;

const TIMEOUT: Duration = Duration::from_secs(60);

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn wait<T>(rx: mpsc::Receiver<Result<T, String>>, what: &str) -> T {
    match rx.recv_timeout(TIMEOUT) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => panic!("{what} 失败: {e}"),
        Err(e) => panic!("{what} 等待超时: {e}"),
    }
}

#[test]
fn live_sftp_end_to_end() {
    let host = match std::env::var("COMTOOL_SFTP_TEST_HOST") {
        Ok(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => {
            eprintln!("live_sftp: SKIP（未设置 COMTOOL_SFTP_TEST_HOST）");
            return;
        }
    };
    let port: u16 = env_or("COMTOOL_SFTP_TEST_PORT", "22")
        .parse()
        .expect("端口非法");
    let user = env_or("COMTOOL_SFTP_TEST_USER", "");
    let key = env_or("COMTOOL_SFTP_TEST_KEY", "");
    if user.is_empty() {
        eprintln!("live_sftp: SKIP（未设置 COMTOOL_SFTP_TEST_USER）");
        return;
    }

    let session = SshSession {
        key: format!("{user}@{host}:{port}"),
        host,
        port,
        user,
        alias: String::new(),
        ssh_key: key,
        passwd_enc: env_or("COMTOOL_SFTP_TEST_PASS", ""),
        monitor: false,
        updated: 0,
        extra: Default::default(),
    };

    let t0 = Instant::now();
    let open = match open_sftp(&session) {
        Ok(o) => o,
        Err(e) => panic!("open_sftp 失败: {e:?}"),
    };
    let home = match open.status.recv_timeout(TIMEOUT) {
        Ok(Ok(h)) => {
            assert!(t0.elapsed() < TIMEOUT, "连接超时");
            h
        }
        Ok(Err(e)) => panic!("SFTP 连接失败: {e}"),
        Err(_) => panic!("60s 内无连接结果"),
    };
    assert!(
        !home.is_empty() && home.starts_with('/'),
        "home 非法: {home}"
    );
    eprintln!("live_sftp: 已连接, home={home}");

    let handle = open.handle;
    let test_dir = format!("{home}/.comtool-sftp-test-{}", std::process::id());
    wait(handle.create_dir(&test_dir), "建测试目录");

    // 本地源文件
    let up = std::env::temp_dir().join(format!("comtool-sftp-up-{}", std::process::id()));
    std::fs::create_dir_all(&up).unwrap();
    let empty = up.join("empty.txt");
    std::fs::write(&empty, b"").unwrap();
    let cjk = up.join("cjk.txt");
    let cjk_bytes: Vec<u8> = "COMTool Rust SFTP 测试\r\n第二行 second line\r\n"
        .bytes()
        .collect();
    std::fs::write(&cjk, &cjk_bytes).unwrap();
    let bin = up.join("bin.dat");
    let mut seed: u32 = 0x12345678;
    let mut data = vec![0u8; 64 * 1024];
    for b in data.iter_mut() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *b = (seed >> 16) as u8;
    }
    std::fs::write(&bin, &data).unwrap();
    let total_bytes: u64 = cjk_bytes.len() as u64 + data.len() as u64;

    // 上传
    let (worker, _ui) = conflict_pair();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (progress_tx, progress_rx) = mpsc::channel::<comtool_sftp::TransferProgress>();
    let request = comtool_sftp::TransferRequest::new(
        comtool_sftp::Direction::Upload,
        [
            empty.to_string_lossy().as_ref(),
            cjk.to_string_lossy().as_ref(),
            bin.to_string_lossy().as_ref(),
        ],
        test_dir.as_str(),
    );
    let out_rx = handle.transfer(
        request,
        comtool_sftp::TransferOptions::default(),
        progress_tx,
        worker,
        cancel,
    );
    let mut last_stage = None;
    while let Ok(p) = progress_rx.try_recv() {
        last_stage = Some(p.stage);
    }
    let outcome = wait(out_rx, "上传");
    assert_eq!(outcome.succeeded, 3, "上传成功数: {outcome:?}");
    assert_eq!(outcome.failed, 0, "上传失败: {:?}", outcome.failures);
    assert_eq!(outcome.bytes_transferred, total_bytes);
    assert!(!outcome.cancelled);
    // 收完剩余进度
    let mut finals = Vec::new();
    while let Ok(p) = progress_rx.recv_timeout(Duration::from_millis(200)) {
        finals.push(p);
    }
    let fin = finals.last().cloned().or_else(|| {
        while let Ok(p) = progress_rx.recv_timeout(Duration::from_millis(200)) {
            finals.push(p);
        }
        finals.last().cloned()
    });
    let fin = fin.expect("应有最终进度");
    assert_eq!(
        fin.stage,
        comtool_sftp::Stage::Completed,
        "最终阶段: {fin:?}"
    );
    assert_eq!(fin.total_files, 3);
    assert_eq!(fin.total_bytes, total_bytes);
    let _ = last_stage;

    // 列表核对
    let entries = wait(handle.list(&test_dir), "列表");
    assert_eq!(
        entries.len(),
        3,
        "列表数量: {:?}",
        entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>()
    );
    let cjk_e = entries
        .iter()
        .find(|e| e.name == "cjk.txt")
        .expect("cjk.txt 缺失");
    assert_eq!(cjk_e.size, cjk_bytes.len() as u64);
    assert!(cjk_e.modified.is_some(), "mtime 缺失");
    // 权限由服务端 umask 决定（通常为 0664），只断言基本可读。
    assert!(
        cjk_e.permission.owner_read && cjk_e.permission.owner_write,
        "权限: {:?}",
        cjk_e.permission
    );
    assert!(!cjk_e.owner.is_empty(), "属主为空");
    let empty_e = entries
        .iter()
        .find(|e| e.name == "empty.txt")
        .expect("empty.txt 缺失");
    assert_eq!(empty_e.size, 0);
    let bin_e = entries
        .iter()
        .find(|e| e.name == "bin.dat")
        .expect("bin.dat 缺失");
    assert_eq!(bin_e.size, data.len() as u64);

    // 读回比对（含 CJK）
    let got = wait(
        handle.read_file(&format!("{test_dir}/cjk.txt"), 1 << 20),
        "读回",
    );
    assert_eq!(got, cjk_bytes, "内容不一致");

    // rename
    wait(
        handle.rename(
            &format!("{test_dir}/empty.txt"),
            &format!("{test_dir}/empty2.txt"),
        ),
        "重命名",
    );
    let entries2 = wait(handle.list(&test_dir), "重命名后列表");
    assert!(
        entries2.iter().any(|e| e.name == "empty2.txt"),
        "empty2.txt 缺失"
    );

    // chmod 0600
    wait(handle.chmod(&format!("{test_dir}/bin.dat"), 0o600), "chmod");
    let entries3 = wait(handle.list(&test_dir), "chmod 后列表");
    let bin3 = entries3.iter().find(|e| e.name == "bin.dat").unwrap();
    assert_eq!(
        bin3.permission.to_octal_text(),
        "600",
        "chmod 后权限: {}",
        bin3.permission.to_octal_text()
    );

    // 新建文件
    wait(
        handle.create_file(&format!("{test_dir}/new.txt")),
        "新建文件",
    );
    assert!(wait(
        handle.exists(&format!("{test_dir}/new.txt")),
        "exists"
    ));

    // 下载到本地比对
    let dl = std::env::temp_dir().join(format!("comtool-sftp-dl-{}", std::process::id()));
    std::fs::create_dir_all(&dl).unwrap();
    let (worker2, _ui2) = conflict_pair();
    let cancel2 = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (_ptx2, _prx2) = mpsc::channel::<comtool_sftp::TransferProgress>();
    let out2 = handle.transfer(
        comtool_sftp::TransferRequest::new(
            comtool_sftp::Direction::Download,
            [format!("{test_dir}/bin.dat")],
            dl.to_string_lossy().as_ref(),
        ),
        comtool_sftp::TransferOptions::default(),
        _ptx2,
        worker2,
        cancel2,
    );
    let outcome2 = wait(out2, "下载");
    assert_eq!(outcome2.succeeded, 1, "下载: {outcome2:?}");
    let got2 = std::fs::read(dl.join("bin.dat")).expect("下载文件不存在");
    assert_eq!(got2, data, "下载内容不一致");

    // 2 MiB 覆盖上传（验收场景：远端已存在同名文件 → 自动覆盖 → 流式传输）
    let big = up.join("big.bin");
    let mut big_seed: u32 = 0x9e37_79b9;
    let mut big_data = vec![0u8; 2 * 1024 * 1024];
    for b in big_data.iter_mut() {
        big_seed = big_seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *b = (big_seed >> 16) as u8;
    }
    std::fs::write(&big, &big_data).unwrap();
    for round in 1..=2 {
        let (worker3, ui3) = conflict_pair();
        let answerer = std::thread::spawn(move || {
            // 远端已存在同名文件 → 一律覆盖，避免 resolve 一直等 UI。
            for _ctx in ui3.requests.iter() {
                ui3.answer(comtool_sftp::ConflictDecision::new(
                    comtool_sftp::ConflictAction::Overwrite,
                ));
            }
        });
        let cancel3 = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (ptx3, _prx3) = mpsc::channel::<comtool_sftp::TransferProgress>();
        let out3 = handle.transfer(
            comtool_sftp::TransferRequest::new(
                comtool_sftp::Direction::Upload,
                [big.to_string_lossy().as_ref()],
                test_dir.as_str(),
            ),
            comtool_sftp::TransferOptions::default(),
            ptx3,
            worker3,
            cancel3,
        );
        let outcome3 = wait(out3, &format!("2 MiB 上传（第 {round} 轮）"));
        assert_eq!(outcome3.succeeded, 1, "2 MiB 上传失败: {outcome3:?}");
        assert_eq!(
            outcome3.failed, 0,
            "2 MiB 上传失败明细: {:?}",
            outcome3.failures
        );
        assert_eq!(outcome3.bytes_transferred, big_data.len() as u64);
        drop(answerer);
        let listed = wait(handle.list(&test_dir), "2 MiB 上传后列表");
        let big_e = listed
            .iter()
            .find(|e| e.name == "big.bin")
            .expect("big.bin 缺失");
        assert_eq!(big_e.size, big_data.len() as u64, "第 {round} 轮后大小不对");
    }
    let got3 = wait(
        handle.read_file(&format!("{test_dir}/big.bin"), 4 << 20),
        "读回 2 MiB",
    );
    assert_eq!(got3, big_data, "2 MiB 内容不一致");

    // 清理
    let entries4 = wait(handle.list(&test_dir), "清理前列表");
    for e in &entries4 {
        wait(handle.delete(e), &format!("删除 {}", e.name));
    }
    let dummy = comtool_sftp::Entry {
        name: test_dir.rsplit('/').next().unwrap_or_default().to_string(),
        path: test_dir.clone(),
        is_dir: true,
        is_symlink: false,
        size: 0,
        modified: None,
        permission: Default::default(),
        owner: String::new(),
        group: String::new(),
    };
    wait(handle.delete(&dummy), "删除测试目录");
    assert!(!wait(handle.exists(&test_dir), "目录仍存在"), "目录未删除");

    let _ = std::fs::remove_dir_all(&up);
    let _ = std::fs::remove_dir_all(&dl);
    eprintln!("live_sftp: 全部断言通过");
}
