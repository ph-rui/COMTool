//! 串口 pty loopback 测试（T5）。
//!
//! 仅 Unix：用 libc::posix_openpt 建 pty 对，`open_serial` 指向从端设备名，
//! 测试端持主端（serialport 开从端时自行 cfmakeraw，两端字节透明）。
//! 1) 主端写 "hello\r\n" → Conn.rx 3s 内收到；
//! 2) Conn.tx → 主端读回；
//! 3) 主端持续灌数据时，tx 的写延迟仍保持低位（读线程不得长期占锁饿死写线程）；
//! 4) drop 主端 → 3s 内 status 变 Closed（断开检测：读错误或快速 EOF）。
//!
//! Windows 上本文件无测试（CI 门由 VM 实机覆盖，与 plan 一致）。

#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::time::Duration;

/// 建一对 pty：返回 (主端, 从端设备名)。
///
/// `ptsname()` 用进程级静态缓冲区，多测试并行时会互相覆盖并返回同一个
/// 设备名（后一个 `open_serial` 撞上前一个的 flock）。这里改用可重入的
/// `ptsname_r`；没有该函数的平台退回加锁的 `ptsname`。
#[cfg(unix)]
fn pty_pair() -> (File, String) {
    use std::os::fd::FromRawFd;
    unsafe {
        let master_fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(
            master_fd >= 0,
            "posix_openpt failed: {}",
            std::io::Error::last_os_error()
        );
        assert_eq!(libc::grantpt(master_fd), 0, "grantpt");
        assert_eq!(libc::unlockpt(master_fd), 0, "unlockpt");
        let slave_name = pts_name(master_fd);
        (File::from_raw_fd(master_fd), slave_name)
    }
}

#[cfg(unix)]
fn pts_name(fd: i32) -> String {
    use std::ffi::CStr;
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
    {
        let mut buf = [0i8; 128];
        let rc = unsafe { libc::ptsname_r(fd, buf.as_mut_ptr(), buf.len()) };
        assert_eq!(rc, 0, "ptsname_r failed: {}", std::io::Error::last_os_error());
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "freebsd")))]
    {
        let _ = fd;
        let name_ptr = unsafe { libc::ptsname(fd) };
        assert!(!name_ptr.is_null(), "ptsname");
        unsafe { CStr::from_ptr(name_ptr) }
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(unix)]
fn params(slave_name: &str) -> comtool_core::SerialParams {
    comtool_core::SerialParams {
        port: slave_name.to_string(),
        baudrate: 115200,
        bytesize: 8,
        parity: "None".into(),
        stopbits: "1".into(),
        flowcontrol: "None".into(),
        rts: false,
        dtr: false,
        extra: Default::default(),
    }
}

#[cfg(unix)]
#[test]
fn serial_loopback() {
    use std::io::{Read, Write};
    use std::time::Instant;

    use comtool_conn::{ConnStatus, open_serial};

    let (master, slave_name) = pty_pair();
    let mut master = master;
    let mut conn =
        open_serial(&params(&slave_name)).unwrap_or_else(|e| panic!("open_serial 失败: {e:?}"));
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
    let closed_msg = loop {
        match conn.status() {
            ConnStatus::Closed(m) => break m,
            _ => {
                if t0.elapsed() > Duration::from_secs(3) {
                    panic!("3s 内 status 未变 Closed: {:?}", conn.status());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    println!("disconnected: {closed_msg}");
    // close() 幂等，不应 panic
    conn.close();
}

/// 主端持续灌入数据模拟内核日志刷屏；同时逐次 tx 一个字节，测量从入队到
/// 主端读回的时间。旧的共享端口锁下，读线程可在超时窗口内长期持有锁，
/// 写线程被饿死，延迟升到百毫秒级。
#[cfg(unix)]
#[test]
fn write_latency_stays_low_while_rx_floods() {
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use comtool_conn::open_serial;

    let (master, slave_name) = pty_pair();
    let mut conn = open_serial(&params(&slave_name)).expect("open_serial");
    let stop = AtomicBool::new(false);
    let mut latencies = Vec::new();

    std::thread::scope(|scope| {
        // 灌流线程：4 KiB/次，不睡，尽量占满读线程。
        scope.spawn(|| {
            let mut w = &master;
            let buf = [b'x'; 4096];
            while !stop.load(Ordering::Relaxed) {
                if w.write_all(&buf).is_err() {
                    break;
                }
            }
        });

        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(5));
            let t0 = Instant::now();
            conn.tx(b"K");
            let mut read = [0u8; 4096];
            loop {
                match (&master).read(&mut read) {
                    Ok(0) => std::thread::sleep(Duration::from_millis(1)),
                    Ok(n) => {
                        if read[..n].contains(&b'K') {
                            latencies.push(t0.elapsed());
                            break;
                        }
                    }
                    Err(e) => panic!("master 读取失败: {e}"),
                }
                if t0.elapsed() > Duration::from_secs(2) {
                    panic!("2s 内未读回 tx 字节（写线程被饿死？）");
                }
            }
        }
        stop.store(true, Ordering::Relaxed);
    });

    latencies.sort();
    let p = |q: f64| latencies[((latencies.len() as f64 - 1.0) * q) as usize];
    let (p50, p95, max) = (p(0.5), p(0.95), latencies[latencies.len() - 1]);
    println!(
        "serial tx latency: p50={:?} p95={:?} max={:?}",
        p50, p95, max
    );
    assert!(
        p95 < Duration::from_millis(100),
        "p95 写延迟 {:?} 超过 100ms（p50={:?} max={:?}）",
        p95,
        p50,
        max
    );
    conn.close();
}
