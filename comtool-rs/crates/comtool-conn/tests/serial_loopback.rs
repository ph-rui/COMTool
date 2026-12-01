//! 串口 pty loopback 测试（T5）。
//!
//! 仅 Unix：用 libc::posix_openpt 建 pty 对，`open_serial` 指向从端设备名，
//! 测试端持主端（serialport 开从端时自行 cfmakeraw，两端字节透明）。
//! 1) 主端写 "hello\r\n" → Conn.rx 3s 内收到；
//! 2) Conn.tx → 主端读回；
//! 3) drop 主端 → 3s 内 status 变 Closed（断开检测：读错误或快速 EOF）。
//! Windows 上本文件无测试（CI 门由 VM 实机覆盖，与 plan 一致）。

#[cfg(unix)]
#[test]
fn serial_loopback() {
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;
    use std::time::{Duration, Instant};

    use comtool_conn::{Conn, ConnStatus, open_serial};
    use comtool_core::SerialParams;

    // 建 pty 对：返回 (主端 File, 从端设备名)
    let (master, slave_name) = {
        use std::ffi::CStr;
        unsafe {
            let master_fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            assert!(
                master_fd >= 0,
                "posix_openpt failed: {}",
                std::io::Error::last_os_error()
            );
            assert_eq!(libc::grantpt(master_fd), 0, "grantpt");
            assert_eq!(libc::unlockpt(master_fd), 0, "unlockpt");
            let name_ptr = libc::ptsname(master_fd);
            assert!(!name_ptr.is_null(), "ptsname");
            let slave_name = CStr::from_ptr(name_ptr).to_string_lossy().into_owned();
            (std::fs::File::from_raw_fd(master_fd), slave_name)
        }
    };

    let mut master = master;
    let p = SerialParams {
        port: slave_name.clone(),
        baudrate: 115200,
        bytesize: 8,
        parity: "None".into(),
        stopbits: "1".into(),
        flowcontrol: "None".into(),
        rts: false,
        dtr: false,
        extra: Default::default(),
    };
    let mut conn =
        open_serial(&p).unwrap_or_else(|e| panic!("open_serial({slave_name}) 失败: {e:?}"));
    assert_eq!(conn.kind(), "serial");
    assert_eq!(conn.status(), ConnStatus::Open, "打开后应为 Open");

    // 1) 主端 → 从端 → rx
    master.write_all(b"hello\r\n").unwrap();
    let t0 = Instant::now();
    let mut got = Vec::new();
    while t0.elapsed() < Duration::from_secs(3) && got.len() < 7 {
        match conn.rx().try_recv() {
            Ok(chunk) => got.extend_from_slice(&chunk),
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    assert_eq!(
        &got[..7],
        b"hello\r\n",
        "主端写入应经 rx 收到，实际 {got:?}"
    );

    // 2) tx → 主端读回
    conn.tx(b"ping-115200");
    let t0 = Instant::now();
    let mut back = Vec::new();
    while t0.elapsed() < Duration::from_secs(3) && back.len() < 11 {
        let mut tmp = [0u8; 64];
        match master.read(&mut tmp) {
            Ok(0) => std::thread::sleep(Duration::from_millis(5)),
            Ok(n) => back.extend_from_slice(&tmp[..n]),
            Err(_) => break,
        }
    }
    assert!(
        back.starts_with(b"ping-115200"),
        "tx 应被主端读回，实际 {back:?}"
    );

    // 3) drop 主端 → EOF → Closed
    drop(master);
    let t0 = Instant::now();
    let mut closed_msg = String::new();
    loop {
        match conn.status() {
            ConnStatus::Closed(m) => {
                closed_msg = m;
                break;
            }
            _ => {
                if t0.elapsed() > Duration::from_secs(3) {
                    panic!("3s 内 status 未变 Closed: {:?}", conn.status());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    println!("disconnected: {closed_msg}");
    // close() 幂等，不应 panic
    conn.close();
}
